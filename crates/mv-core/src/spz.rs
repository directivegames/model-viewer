//! Niantic's `.spz`: compressed Gaussian splats. Versions 2 and 3 are one
//! gzip stream (header and data); version 4 has a plain header and a zstd
//! stream per attribute.
//!
//! The SPZ specification stores splats Y up, but the files in circulation
//! (World Labs' Marble exports, Spark's samples) are Y down like
//! Gaussian splatting's PLY, so they are turned the same way.

use std::io::Read;

use glam::{Quat, Vec3};

use crate::splat::{SH_C0, Splats, parse};
use crate::{Result, Scene, Warning};

const MAGIC: u32 = 0x5053_474e; // "NGSP"
const ANTIALIASED: u8 = 0x1;

/// Whether `bytes` start like an `.spz` file (gzip, or version 4's header).
pub(crate) fn sniff(bytes: &[u8]) -> bool {
    bytes.starts_with(&[0x1f, 0x8b]) || bytes.starts_with(b"NGSP")
}

pub(crate) fn load_slice(bytes: &[u8]) -> Result<Scene> {
    let (header, sections) = if bytes.starts_with(b"NGSP") {
        read_v4(bytes)?
    } else {
        read_gzip(bytes)?
    };
    let mut splats = decode(&header, &sections)?;
    splats.flip_y_down();
    splats.into_scene(
        format!("SPZ version {}", header.version),
        Vec::<Warning>::new(),
    )
}

struct Header {
    version: u32,
    points: usize,
    sh_degree: u32,
    fractional_bits: u32,
    flags: u8,
}

/// The attribute data, in file order: positions, alphas, colours, scales,
/// rotations, spherical harmonics.
type Sections = [Vec<u8>; 6];

fn u32_at(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]])
}

fn header(b: &[u8]) -> Result<Header> {
    if b.len() < 16 || u32_at(b, 0) != MAGIC {
        return Err(parse("not an SPZ file"));
    }
    let h = Header {
        version: u32_at(b, 4),
        points: u32_at(b, 8) as usize,
        sh_degree: b[12] as u32,
        fractional_bits: b[13] as u32,
        flags: b[14],
    };
    if !(2..=4).contains(&h.version) {
        return Err(parse(format!("SPZ version {} is not supported", h.version)));
    }
    if h.sh_degree > 4 || h.fractional_bits > 24 {
        return Err(parse("bad SPZ header"));
    }
    Ok(h)
}

/// Bytes per point of each section.
fn sizes(h: &Header) -> [usize; 6] {
    let rotation = if h.version >= 3 { 4 } else { 3 };
    let sh = [0, 3, 8, 15, 24][h.sh_degree as usize] * 3;
    [9, 1, 3, 3, rotation, sh]
}

fn read_gzip(bytes: &[u8]) -> Result<(Header, Sections)> {
    let mut data = Vec::new();
    flate2::read::GzDecoder::new(bytes)
        .read_to_end(&mut data)
        .map_err(|e| parse(format!("cannot decompress: {e}")))?;
    let h = header(&data)?;
    let mut sections: Sections = Default::default();
    let mut at: usize = 16;
    for (section, size) in sections.iter_mut().zip(sizes(&h)) {
        let len = size
            .checked_mul(h.points)
            .ok_or_else(|| parse("too many splats"))?;
        let part = data
            .get(at..at.saturating_add(len))
            .ok_or_else(|| parse("the file is truncated"))?;
        *section = part.to_vec();
        at += len;
    }
    Ok((h, sections))
}

fn read_v4(bytes: &[u8]) -> Result<(Header, Sections)> {
    if bytes.len() < 32 {
        return Err(parse("the file is truncated"));
    }
    let h = header(bytes)?;
    let streams = bytes[15] as usize;
    let toc = u32_at(bytes, 16) as usize;
    let mut sections: Sections = Default::default();
    let wanted = sizes(&h);
    // Empty sections have no stream.
    let present: Vec<usize> = (0..6).filter(|&i| wanted[i] > 0 && h.points > 0).collect();
    if streams < present.len() {
        return Err(parse("the file has too few data streams"));
    }
    let entry = |i: usize| -> Result<(usize, usize)> {
        let at = toc + i * 16;
        let b = bytes
            .get(at..at + 16)
            .ok_or_else(|| parse("the file is truncated"))?;
        let n = |o: usize| u64::from_le_bytes(b[o..o + 8].try_into().unwrap()) as usize;
        Ok((n(0), n(8)))
    };
    let mut at = toc + streams * 16;
    for (i, &section) in present.iter().enumerate() {
        let (compressed, size) = entry(i)?;
        let stream = bytes
            .get(at..at.saturating_add(compressed))
            .ok_or_else(|| parse("the file is truncated"))?;
        // The table's sizes are not trusted for allocating.
        let _ = size;
        let mut data = Vec::new();
        ruzstd::StreamingDecoder::new(stream)
            .map_err(|e| parse(format!("cannot decompress: {e}")))?
            .read_to_end(&mut data)
            .map_err(|e| parse(format!("cannot decompress: {e}")))?;
        if wanted[section]
            .checked_mul(h.points)
            .is_none_or(|need| data.len() < need)
        {
            return Err(parse("a data stream is too short"));
        }
        sections[section] = data;
        at += compressed;
    }
    Ok((h, sections))
}

fn decode(h: &Header, s: &Sections) -> Result<Splats> {
    let n = h.points;
    let [positions, alphas, colors, scales, rotations, sh] = s;
    let unit = 1.0 / (1u32 << h.fractional_bits) as f32;
    let fixed = |b: &[u8]| {
        let v = (b[0] as i32) | ((b[1] as i32) << 8) | ((b[2] as i32) << 16);
        // Sign-extend from 24 bits.
        ((v << 8) >> 8) as f32 * unit
    };
    let mut out = Splats {
        positions: Vec::with_capacity(n),
        rotations: Vec::with_capacity(n),
        scales: Vec::with_capacity(n),
        colors: Vec::with_capacity(n),
        antialiased: h.flags & ANTIALIASED != 0,
        ..Default::default()
    };
    for i in 0..n {
        let p = &positions[i * 9..i * 9 + 9];
        out.positions
            .push(Vec3::new(fixed(&p[0..3]), fixed(&p[3..6]), fixed(&p[6..9])));
        let c = &colors[i * 3..i * 3 + 3];
        let dc = |b: u8| (b as f32 / 255.0 - 0.5) / 0.15;
        let rgb = Vec3::new(dc(c[0]), dc(c[1]), dc(c[2])) * SH_C0 + Vec3::splat(0.5);
        out.colors.push(rgb.extend(alphas[i] as f32 / 255.0));
        let sc = &scales[i * 3..i * 3 + 3];
        let log = |b: u8| b as f32 / 16.0 - 10.0;
        out.scales
            .push(Vec3::new(log(sc[0]), log(sc[1]), log(sc[2])).exp());
        out.rotations.push(if h.version >= 3 {
            smallest_three(u32_at(rotations, i * 4))
        } else {
            let r = &rotations[i * 3..i * 3 + 3];
            let v = Vec3::new(r[0] as f32, r[1] as f32, r[2] as f32) / 127.5 - Vec3::ONE;
            let w = (1.0 - v.length_squared()).max(0.0).sqrt();
            Quat::from_xyzw(v.x, v.y, v.z, w)
        });
    }
    let k = [0, 3, 8, 15, 24][h.sh_degree as usize];
    if k > 0 {
        let degree = h.sh_degree.min(crate::splat::MAX_SH_DEGREE);
        out.set_sh(degree, n, |i, j, c| {
            (sh[(i * k + j) * 3 + c] as f32 - 128.0) / 128.0
        });
    }
    Ok(out)
}

/// A unit quaternion from its three smallest components (10 bits each:
/// sign and magnitude) and the index of the largest (top two bits).
fn smallest_three(v: u32) -> Quat {
    let largest = (v >> 30) as usize;
    let mut q = [0f32; 4];
    let mut bits = v;
    let mut sum = 0.0;
    for i in (0..4).rev() {
        if i == largest {
            continue;
        }
        let magnitude = (bits & 0x1ff) as f32 / 511.0 * std::f32::consts::FRAC_1_SQRT_2;
        let negative = (bits >> 9) & 1 == 1;
        bits >>= 10;
        q[i] = if negative { -magnitude } else { magnitude };
        sum += q[i] * q[i];
    }
    q[largest] = (1.0 - sum).max(0.0).sqrt();
    Quat::from_array(q)
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::Vec4;
    use std::io::Write;

    /// A two-splat version 3 file.
    fn file() -> Vec<u8> {
        let mut raw = Vec::new();
        raw.extend(MAGIC.to_le_bytes());
        raw.extend(3u32.to_le_bytes());
        raw.extend(2u32.to_le_bytes());
        raw.extend([1, 12, 0, 0]);
        // Positions: (1, 2, -0.5) once turned Y up, and the origin.
        for v in [4096i32, -8192, 2048, 0, 0, 0] {
            raw.extend(&v.to_le_bytes()[..3]);
        }
        raw.extend([255, 128]);
        raw.extend([128, 128, 128, 255, 0, 128]);
        // Scales: e^0 = 1.
        raw.extend([160; 6]);
        // Rotations: identity (w, index 3, largest), then a quarter turn
        // about x (x and w the largest).
        raw.extend((3u32 << 30).to_le_bytes());
        raw.extend(511u32.to_le_bytes());
        raw.extend([128; 18]);
        let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        gz.write_all(&raw).unwrap();
        gz.finish().unwrap()
    }

    #[test]
    fn reads_version_3() {
        let bytes = file();
        assert!(sniff(&bytes));
        let scene = load_slice(&bytes).unwrap();
        let s = scene.splats.unwrap();
        assert_eq!(s.positions[0], Vec3::new(1.0, 2.0, -0.5));
        assert_eq!(s.scales[0], Vec3::ONE);
        assert!(
            (s.colors[0] - Vec4::new(0.5, 0.5, 0.5, 1.0))
                .abs()
                .max_element()
                < 0.01
        );
        assert!(s.rotations[0].abs_diff_eq(Quat::IDENTITY, 1e-6));
        let q = s.rotations[1];
        assert!(
            q.abs_diff_eq(Quat::from_rotation_x(std::f32::consts::FRAC_PI_2), 1e-3),
            "{q}"
        );
        assert_eq!(s.sh_degree, 1);
    }
}
