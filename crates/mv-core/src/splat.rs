//! 3D Gaussian splats ("Gaussian splatting"), and the antimatter15 `.splat`
//! format.
//!
//! A splat is a fuzzy coloured ellipsoid: a centre, a rotation, a size along
//! each of its axes (one standard deviation), an opacity and a colour that
//! may change with the viewing direction (spherical harmonics). Drawn sorted
//! back to front and blended, millions of them make up a captured scene.
//!
//! Files from Gaussian splatting training (`.ply`, `.splat`) use the
//! convention of computer vision cameras: Y down and Z forward, and so do
//! the `.spz` files in circulation. They are turned to the viewer's Y up (a
//! half turn about X) as they load.

use glam::{Quat, Vec3, Vec4};

use crate::scene::Aabb;
use crate::{Error, Result};

/// The zeroth spherical harmonics basis function (a constant).
pub const SH_C0: f32 = 0.282_094_8;

/// Highest spherical harmonics degree kept (three bands: 15 coefficients
/// per colour channel beyond the base colour).
pub const MAX_SH_DEGREE: u32 = 3;

/// Gaussian splats in world space.
#[derive(Debug, Default, Clone)]
pub struct Splats {
    pub positions: Vec<Vec3>,
    /// Unit quaternions turning each splat's axes into world space.
    pub rotations: Vec<Quat>,
    /// Standard deviation along each of the splat's axes, in world units.
    pub scales: Vec<Vec3>,
    /// RGB: the colour seen from every side (display values, sRGB encoded,
    /// not clamped: the view-dependent part is added before clamping).
    /// A: opacity, 0..1.
    pub colors: Vec<Vec4>,
    /// Spherical harmonics degree of the view-dependent colour: 0 (none)
    /// to [`MAX_SH_DEGREE`].
    pub sh_degree: u32,
    /// The view-dependent colour: [`Splats::sh_coefficients`] coefficients
    /// per splat, red, green and blue each, in that order (coefficient by
    /// coefficient), as `byte as i8 as f32 / 127 * sh_scale`.
    pub sh: Vec<i8>,
    pub sh_scale: f32,
    /// Trained with an anti-aliasing filter (Mip-Splatting): drawing must
    /// apply the same filter to opacity.
    pub antialiased: bool,
}

impl Splats {
    pub fn len(&self) -> usize {
        self.positions.len()
    }

    pub fn is_empty(&self) -> bool {
        self.positions.is_empty()
    }

    /// Coefficients per colour channel beyond the base colour: 0, 3, 8 or 15.
    pub fn sh_coefficients(&self) -> usize {
        sh_coefficients(self.sh_degree)
    }

    /// The colour of splat `i` seen along `dir` (unit vector from the eye
    /// towards the splat), as display (sRGB) values clamped to 0..1, and its
    /// opacity.
    pub fn color(&self, i: usize, dir: Vec3) -> Vec4 {
        let base = self.colors[i];
        let k = self.sh_coefficients();
        if k == 0 {
            return base.truncate().clamp(Vec3::ZERO, Vec3::ONE).extend(base.w);
        }
        let basis = sh_basis(dir);
        let scale = self.sh_scale / 127.0;
        let coefficients = &self.sh[i * k * 3..(i + 1) * k * 3];
        let mut rgb = base.truncate();
        for (j, c) in coefficients.as_chunks::<3>().0.iter().enumerate() {
            rgb += Vec3::new(c[0] as f32, c[1] as f32, c[2] as f32) * (basis[j] * scale);
        }
        rgb.clamp(Vec3::ZERO, Vec3::ONE).extend(base.w)
    }

    /// The box around most splats, leaving out the few farthest along each
    /// axis: captured scenes have stray splats far out ("floaters") that
    /// would otherwise shrink the model to a dot when framed.
    pub fn core_bounds(&self) -> Aabb {
        const MAX_SAMPLES: usize = 100_000;
        let n = self.positions.len();
        if n == 0 {
            return Aabb::EMPTY;
        }
        let step = n.div_ceil(MAX_SAMPLES);
        let sample: Vec<Vec3> = self.positions.iter().step_by(step).copied().collect();
        let axis = |f: fn(&Vec3) -> f32| {
            let mut v: Vec<f32> = sample.iter().map(f).filter(|x| x.is_finite()).collect();
            v.sort_by(f32::total_cmp);
            if v.is_empty() {
                return (0.0, 0.0);
            }
            let at = |q: f32| v[((v.len() - 1) as f32 * q).round() as usize];
            // Few splats: keep them all.
            if v.len() < 50 {
                (v[0], v[v.len() - 1])
            } else {
                (at(0.02), at(0.98))
            }
        };
        let (x0, x1) = axis(|p| p.x);
        let (y0, y1) = axis(|p| p.y);
        let (z0, z1) = axis(|p| p.z);
        Aabb {
            min: Vec3::new(x0, y0, z0),
            max: Vec3::new(x1, y1, z1),
        }
    }

    /// Turns splats stored in the convention of Gaussian splatting training
    /// (`.ply`, `.splat`: Y down, Z forward) to Y up: a half turn about X.
    pub(crate) fn flip_y_down(&mut self) {
        for p in &mut self.positions {
            *p = Vec3::new(p.x, -p.y, -p.z);
        }
        // R q R⁻¹ for R the half turn: the same rotation about the
        // mirrored axis (the scales stay on the same axes).
        for q in &mut self.rotations {
            *q = Quat::from_xyzw(q.x, -q.y, -q.z, q.w);
        }
        // The view-dependent colour of a direction d becomes that of R d:
        // each basis function is even or odd in y and z.
        const SIGNS: [i8; 15] = [-1, -1, 1, -1, 1, 1, -1, 1, -1, 1, -1, -1, 1, -1, 1];
        let k = self.sh_coefficients();
        if k > 0 {
            for splat in self.sh.chunks_exact_mut(k * 3) {
                for (j, c) in splat.as_chunks_mut::<3>().0.iter_mut().enumerate() {
                    if SIGNS[j] < 0 {
                        for v in c {
                            *v = v.saturating_neg();
                        }
                    }
                }
            }
        }
    }

    /// Stores the view-dependent colour of degree `degree` for `n` splats,
    /// quantised to bytes: `get(splat, coefficient, channel)` gives each
    /// value (called twice per value).
    pub(crate) fn set_sh(
        &mut self,
        degree: u32,
        n: usize,
        get: impl Fn(usize, usize, usize) -> f32,
    ) {
        let degree = degree.min(MAX_SH_DEGREE);
        let k = sh_coefficients(degree);
        self.sh_degree = degree;
        let mut max = 0f32;
        for i in 0..n {
            for j in 0..k {
                for c in 0..3 {
                    let v = get(i, j, c);
                    if v.is_finite() {
                        max = max.max(v.abs());
                    }
                }
            }
        }
        self.sh_scale = max.clamp(1e-6, 8.0);
        let q = 127.0 / self.sh_scale;
        self.sh = Vec::with_capacity(n * k * 3);
        for i in 0..n {
            for j in 0..k {
                for c in 0..3 {
                    let v = get(i, j, c);
                    let v = if v.is_finite() { v } else { 0.0 };
                    self.sh.push((v * q).round().clamp(-127.0, 127.0) as i8);
                }
            }
        }
    }

    /// A scene of these splats alone.
    pub(crate) fn into_scene(
        mut self,
        generator: String,
        mut warnings: Vec<crate::Warning>,
    ) -> Result<crate::Scene> {
        let dropped = self.clean();
        if dropped > 0 {
            warnings.push(crate::Warning(format!(
                "{dropped} splat(s) with invalid numbers are not shown"
            )));
        }
        if self.is_empty() {
            return Err(Error::Empty);
        }
        crate::load::finish(crate::Scene {
            splats: Some(self),
            info: crate::ModelInfo {
                generator: Some(generator),
                ..Default::default()
            },
            warnings,
            ..Default::default()
        })
    }

    /// Drops splats that cannot be drawn (not finite) and normalises the
    /// rotations. Returns how many were dropped.
    pub(crate) fn clean(&mut self) -> usize {
        let k3 = self.sh_coefficients() * 3;
        let keep: Vec<bool> = (0..self.len())
            .map(|i| {
                self.positions[i].is_finite()
                    && self.scales[i].is_finite()
                    && self.rotations[i].is_finite()
                    && self.rotations[i].length_squared() > 1e-12
                    && self.colors[i].is_finite()
            })
            .collect();
        let dropped = keep.iter().filter(|k| !**k).count();
        if dropped > 0 {
            fn retain<T>(v: &mut Vec<T>, keep: &[bool]) {
                let mut k = keep.iter();
                v.retain(|_| k.next().copied().unwrap_or(false));
            }
            retain(&mut self.positions, &keep);
            retain(&mut self.rotations, &keep);
            retain(&mut self.scales, &keep);
            retain(&mut self.colors, &keep);
            if k3 > 0 {
                let mut sh = Vec::with_capacity(self.len() * k3);
                for (c, k) in self.sh.chunks_exact(k3).zip(&keep) {
                    if *k {
                        sh.extend_from_slice(c);
                    }
                }
                self.sh = sh;
            }
        }
        for q in &mut self.rotations {
            *q = q.normalize();
        }
        for s in &mut self.scales {
            *s = s.abs();
        }
        dropped
    }
}

/// Coefficients per colour channel beyond the base colour for a degree.
pub fn sh_coefficients(degree: u32) -> usize {
    ((degree.min(MAX_SH_DEGREE) + 1).pow(2) - 1) as usize
}

/// The 15 spherical harmonics basis functions of degrees 1 to 3 for a unit
/// direction, in the order and with the signs of Gaussian splatting.
pub fn sh_basis(d: Vec3) -> [f32; 15] {
    const C1: f32 = 0.488_602_52;
    const C2: [f32; 5] = [
        1.092_548_4,
        -1.092_548_4,
        0.315_391_57,
        -1.092_548_4,
        0.546_274_2,
    ];
    const C3: [f32; 7] = [
        -0.590_043_6,
        2.890_611_4,
        -0.457_045_8,
        0.373_176_34,
        -0.457_045_8,
        1.445_305_7,
        -0.590_043_6,
    ];
    let (x, y, z) = (d.x, d.y, d.z);
    let (xx, yy, zz) = (x * x, y * y, z * z);
    [
        -C1 * y,
        C1 * z,
        -C1 * x,
        C2[0] * x * y,
        C2[1] * y * z,
        C2[2] * (2.0 * zz - xx - yy),
        C2[3] * x * z,
        C2[4] * (xx - yy),
        C3[0] * y * (3.0 * xx - yy),
        C3[1] * x * y * z,
        C3[2] * y * (4.0 * zz - xx - yy),
        C3[3] * z * (2.0 * zz - 3.0 * xx - 3.0 * yy),
        C3[4] * x * (4.0 * zz - xx - yy),
        C3[5] * z * (xx - yy),
        C3[6] * x * (xx - 3.0 * yy),
    ]
}

/// The logistic function: a trained opacity to 0..1.
pub(crate) fn sigmoid(x: f32) -> f32 {
    1.0 / (1.0 + (-x).exp())
}

/// Orders splats back to front for blending: `depth` gives each position's
/// distance in front of the eye (any affine function of it, larger is
/// farther). Writes the splat indices, farthest first, into `order`.
///
/// A counting sort on 16-bit depths: linear time, a few milliseconds for a
/// million splats.
pub fn sort_back_to_front(positions: &[Vec3], depth: Vec4, order: &mut Vec<u32>) {
    const BUCKETS: usize = 1 << 16;
    let n = positions.len();
    order.clear();
    if n == 0 {
        return;
    }
    let keys: Vec<f32> = positions
        .iter()
        .map(|p| depth.truncate().dot(*p) + depth.w)
        .collect();
    let (mut lo, mut hi) = (f32::INFINITY, f32::NEG_INFINITY);
    for &k in &keys {
        if k.is_finite() {
            lo = lo.min(k);
            hi = hi.max(k);
        }
    }
    if lo >= hi {
        order.extend(0..n as u32);
        return;
    }
    let scale = (BUCKETS - 1) as f32 / (hi - lo);
    // Farthest first: bucket 0 holds the largest depth.
    let bucket: Vec<u16> = keys
        .iter()
        .map(|&k| {
            let k = if k.is_finite() { k } else { hi };
            ((hi - k) * scale) as u16
        })
        .collect();
    let mut start = vec![0u32; BUCKETS + 1];
    for &b in &bucket {
        start[b as usize + 1] += 1;
    }
    for i in 0..BUCKETS {
        start[i + 1] += start[i];
    }
    order.resize(n, 0);
    for (i, &b) in bucket.iter().enumerate() {
        let slot = &mut start[b as usize];
        order[*slot as usize] = i as u32;
        *slot += 1;
    }
}

/// Reads an antimatter15 `.splat` file: 32 bytes per splat (position and
/// scale as three floats each, RGBA bytes, rotation as four bytes w x y z),
/// no view-dependent colour.
pub(crate) fn load_dot_splat(bytes: &[u8]) -> Result<Splats> {
    if bytes.is_empty() || !bytes.len().is_multiple_of(32) {
        return Err(parse("the file size is not a whole number of splats"));
    }
    let n = bytes.len() / 32;
    let mut s = Splats {
        positions: Vec::with_capacity(n),
        rotations: Vec::with_capacity(n),
        scales: Vec::with_capacity(n),
        colors: Vec::with_capacity(n),
        ..Default::default()
    };
    let f = |b: &[u8], i: usize| f32::from_le_bytes([b[i], b[i + 1], b[i + 2], b[i + 3]]);
    for b in bytes.as_chunks::<32>().0 {
        s.positions.push(Vec3::new(f(b, 0), f(b, 4), f(b, 8)));
        s.scales.push(Vec3::new(f(b, 12), f(b, 16), f(b, 20)));
        s.colors.push(Vec4::new(
            b[24] as f32 / 255.0,
            b[25] as f32 / 255.0,
            b[26] as f32 / 255.0,
            b[27] as f32 / 255.0,
        ));
        let r = |i: usize| (b[28 + i] as f32 - 128.0) / 128.0;
        s.rotations.push(Quat::from_xyzw(r(1), r(2), r(3), r(0)));
    }
    s.flip_y_down();
    Ok(s)
}

/// Whether `bytes` look like a `.splat` file (which has no signature): a
/// whole number of 32-byte records whose first ones hold sensible
/// positions, sizes and rotations.
pub(crate) fn looks_like_dot_splat(bytes: &[u8]) -> bool {
    if bytes.is_empty() || !bytes.len().is_multiple_of(32) {
        return false;
    }
    let f = |b: &[u8], i: usize| f32::from_le_bytes([b[i], b[i + 1], b[i + 2], b[i + 3]]);
    bytes.as_chunks::<32>().0.iter().take(256).all(|b| {
        let p = [f(b, 0), f(b, 4), f(b, 8)];
        let s = [f(b, 12), f(b, 16), f(b, 20)];
        let q: f32 = b[28..32]
            .iter()
            .map(|&v| ((v as f32 - 128.0) / 128.0).powi(2))
            .sum();
        p.iter().all(|v| v.is_finite() && v.abs() < 1e7)
            && s.iter().all(|v| v.is_finite() && *v >= 0.0 && *v < 1e5)
            && q > 0.5
            && q < 1.5
    })
}

pub(crate) fn parse(message: impl Into<String>) -> Error {
    Error::Parse {
        format: "Gaussian splat file",
        message: message.into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sorts_far_to_near() {
        let positions = [
            Vec3::new(0.0, 0.0, -1.0),
            Vec3::new(0.0, 0.0, -5.0),
            Vec3::ZERO,
        ];
        let mut order = Vec::new();
        // Distance along -Z.
        sort_back_to_front(&positions, Vec4::new(0.0, 0.0, -1.0, 0.0), &mut order);
        assert_eq!(order, [1, 0, 2]);
    }

    #[test]
    fn flipping_keeps_the_colour_seen_from_the_mirrored_side() {
        let mut s = Splats {
            positions: vec![Vec3::new(1.0, 2.0, 3.0)],
            rotations: vec![Quat::from_rotation_y(0.3)],
            scales: vec![Vec3::ONE],
            colors: vec![Vec4::splat(0.5)],
            ..Default::default()
        };
        s.set_sh(3, 1, |_, j, c| ((j * 3 + c) * 7 % 11) as f32 * 0.05 - 0.25);
        let d = Vec3::new(0.3, -0.5, 0.8).normalize();
        let before = s.color(0, d);
        s.flip_y_down();
        let after = s.color(0, Vec3::new(d.x, -d.y, -d.z));
        assert!(
            (before - after).abs().max_element() < 1e-5,
            "{before} {after}"
        );
        assert_eq!(s.positions[0], Vec3::new(1.0, -2.0, -3.0));
    }
}
