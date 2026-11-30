//! Image-based lighting: an environment around the model (the built-in
//! studio, or a Radiance `.hdr` image) as an equirectangular (latitude /
//! longitude) image, prepared on the CPU for the shader:
//!
//! - its diffuse light, as nine spherical harmonics coefficients;
//! - its reflections, as mip levels blurred for rising roughness (GGX);
//! - the split-sum BRDF table that scales the reflections.
//!
//! Directions: +Y up; u runs around from −Z through +X (atan2(x, −z)),
//! v from the top (+Y) down.

use std::f32::consts::PI;
use std::path::Path;

use glam::{Vec2, Vec3};

/// Width of the studio environment (height is half).
const STUDIO_WIDTH: usize = 512;
/// Roughness levels of the reflection map (level 0 is the sharp image).
pub const LEVELS: usize = 6;
/// GGX samples per texel when blurring.
const SAMPLES: u32 = 96;
/// Side of the BRDF table.
pub const LUT_SIZE: usize = 32;

/// An environment image: linear RGB texels, rows from the top.
#[derive(Clone)]
pub struct Equirect {
    pub width: usize,
    pub height: usize,
    pub texels: Vec<Vec3>,
}

/// An environment ready for the GPU.
pub struct Prepared {
    /// Reflection levels, each half the size of the one before, rising in
    /// roughness from 0 to 1.
    pub levels: Vec<Equirect>,
    /// Diffuse light: spherical harmonics up to band 2 (irradiance / π
    /// already folded in, so `sh_eval(n)` is the light a white diffuse
    /// surface facing `n` reflects).
    pub sh: [Vec3; 9],
}

impl Equirect {
    /// The direction through the centre of texel (x, y).
    fn direction(&self, x: usize, y: usize) -> Vec3 {
        let u = (x as f32 + 0.5) / self.width as f32;
        let v = (y as f32 + 0.5) / self.height as f32;
        direction(Vec2::new(u, v))
    }

    /// Bilinear sample at `uv` (u wraps, v clamps).
    fn sample(&self, uv: Vec2) -> Vec3 {
        let (w, h) = (self.width as f32, self.height as f32);
        let x = uv.x * w - 0.5;
        let y = (uv.y * h - 0.5).clamp(0.0, h - 1.0);
        let (x0, y0) = (x.floor(), y.floor());
        let (fx, fy) = (x - x0, y - y0);
        let at = |xi: f32, yi: f32| {
            let xi = (xi as i64).rem_euclid(self.width as i64) as usize;
            let yi = (yi as usize).min(self.height - 1);
            self.texels[yi * self.width + xi]
        };
        let top = at(x0, y0).lerp(at(x0 + 1.0, y0), fx);
        let bottom = at(x0, y0 + 1.0).lerp(at(x0 + 1.0, y0 + 1.0), fx);
        top.lerp(bottom, fy)
    }

    /// Half the size, each texel the average of four.
    fn half(&self) -> Equirect {
        let (w, h) = ((self.width / 2).max(1), (self.height / 2).max(1));
        let mut texels = Vec::with_capacity(w * h);
        for y in 0..h {
            for x in 0..w {
                let mut sum = Vec3::ZERO;
                for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                    let sx = (x * 2 + dx).min(self.width - 1);
                    let sy = (y * 2 + dy).min(self.height - 1);
                    sum += self.texels[sy * self.width + sx];
                }
                texels.push(sum / 4.0);
            }
        }
        Equirect {
            width: w,
            height: h,
            texels,
        }
    }
}

/// The unit direction for equirectangular coordinates.
pub fn direction(uv: Vec2) -> Vec3 {
    let phi = uv.x * 2.0 * PI;
    let theta = uv.y * PI;
    let (st, ct) = theta.sin_cos();
    Vec3::new(st * phi.sin(), ct, -st * phi.cos())
}

/// The equirectangular coordinates of a direction.
pub fn uv_of(d: Vec3) -> Vec2 {
    let phi = d.x.atan2(-d.z);
    let u = (phi / (2.0 * PI)).rem_euclid(1.0);
    let v = d.y.clamp(-1.0, 1.0).acos() / PI;
    Vec2::new(u, v)
}

/// The built-in studio: a soft grey dome, darker below the horizon, with a
/// large soft box towards `key` (the key light's direction), a dimmer fill
/// opposite and a strip light behind. Its average brightness is close to
/// the hemisphere ambient it replaces.
pub fn studio(key: Vec3) -> Equirect {
    let (w, h) = (STUDIO_WIDTH, STUDIO_WIDTH / 2);
    let key = key.normalize();
    let fill = Vec3::new(-key.x, 0.25, -key.z).normalize();
    let rim = Vec3::new(-key.x * 0.3, 0.55, -key.z).normalize();
    // A soft disc of light around `axis`, `size` its angular radius.
    let soft_box = |d: Vec3, axis: Vec3, size: f32, power: f32| {
        let angle = d.dot(axis).clamp(-1.0, 1.0).acos();
        let edge = ((size - angle) / (size * 0.35)).clamp(0.0, 1.0);
        power * edge * edge * (3.0 - 2.0 * edge)
    };
    let mut texels = Vec::with_capacity(w * h);
    for y in 0..h {
        for x in 0..w {
            let u = (x as f32 + 0.5) / w as f32;
            let v = (y as f32 + 0.5) / h as f32;
            let d = direction(Vec2::new(u, v));
            let up = d.y;
            let sky = Vec3::new(0.50, 0.53, 0.58);
            let horizon = Vec3::new(0.36, 0.36, 0.37);
            let ground = Vec3::new(0.16, 0.15, 0.14);
            let mut c = if up >= 0.0 {
                horizon.lerp(sky, up.powf(0.6))
            } else {
                horizon.lerp(ground, (-up).powf(0.4))
            };
            c += Vec3::new(1.0, 0.98, 0.95) * soft_box(d, key, 0.42, 6.0);
            c += Vec3::new(0.85, 0.9, 1.0) * soft_box(d, fill, 0.5, 1.6);
            c += Vec3::splat(soft_box(d, rim, 0.25, 4.0));
            texels.push(c);
        }
    }
    Equirect {
        width: w,
        height: h,
        texels,
    }
}

/// Reads a Radiance `.hdr` environment, shrunk to at most 1024 wide.
#[cfg_attr(target_arch = "wasm32", allow(dead_code))]
pub fn load_hdr(path: &Path) -> Result<Equirect, String> {
    from_image(image::open(path).map_err(|e| e.to_string())?)
}

/// [`load_hdr`] from the file's bytes (the web version).
#[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
pub fn load_hdr_bytes(bytes: &[u8]) -> Result<Equirect, String> {
    from_image(
        image::load_from_memory_with_format(bytes, image::ImageFormat::Hdr)
            .map_err(|e| e.to_string())?,
    )
}

fn from_image(img: image::DynamicImage) -> Result<Equirect, String> {
    let img = img.into_rgb32f();
    let (w, h) = (img.width() as usize, img.height() as usize);
    if w < 4 || h < 2 {
        return Err("the image is too small".into());
    }
    let mut env = Equirect {
        width: w,
        height: h,
        texels: img
            .pixels()
            .map(|p| Vec3::from(p.0).max(Vec3::ZERO).min(Vec3::splat(65000.0)))
            .collect(),
    };
    while env.width > 1024 {
        env = env.half();
    }
    Ok(env)
}

/// A tiny grey stand-in, used until the real environment is ready.
pub fn placeholder() -> Prepared {
    let flat = Equirect {
        width: 8,
        height: 4,
        texels: vec![Vec3::splat(0.4); 32],
    };
    Prepared {
        levels: vec![flat],
        sh: [Vec3::ZERO; 9],
    }
}

/// Prepares an environment for the shader.
pub fn prepare(src: &Equirect) -> Prepared {
    // Box-filtered copies of the source, sampled at a level matching each
    // GGX sample's footprint so few samples are enough.
    let mut chain = vec![src.clone()];
    while chain.last().is_some_and(|e| e.width > 8) {
        let next = chain
            .last()
            .map(Equirect::half)
            .unwrap_or_else(|| src.clone());
        chain.push(next);
    }
    let mut levels = vec![src.clone()];
    let mut size = (src.width, src.height);
    for level in 1..LEVELS {
        size = ((size.0 / 2).max(8), (size.1 / 2).max(4));
        let roughness = level as f32 / (LEVELS - 1) as f32;
        levels.push(blur(&chain, size, roughness));
    }
    Prepared {
        levels,
        sh: sh9(&chain[chain.len().saturating_sub(3).min(2)]),
    }
}

/// The environment as reflected by a surface of `roughness` (GGX, with the
/// view along the normal), at `size`.
fn blur(chain: &[Equirect], size: (usize, usize), roughness: f32) -> Equirect {
    let a = roughness * roughness;
    let base = &chain[0];
    let texel_angle = 4.0 * PI / (base.width * base.height) as f32;
    let out = Equirect {
        width: size.0,
        height: size.1,
        texels: Vec::new(),
    };
    let mut texels = vec![Vec3::ZERO; size.0 * size.1];
    // The browser has no threads here: one row after another.
    if cfg!(target_arch = "wasm32") {
        for (y, row) in texels.chunks_mut(size.0).enumerate() {
            blur_row(chain, &out, y, row, a, texel_angle);
        }
        return Equirect { texels, ..out };
    }
    // Rows in parallel, a band per thread.
    let threads = std::thread::available_parallelism()
        .map_or(4, |n| n.get())
        .min(16);
    let band = size.1.div_ceil(threads);
    std::thread::scope(|s| {
        for (i, rows) in texels.chunks_mut(band * size.0).enumerate() {
            let out = &out;
            s.spawn(move || {
                for (j, row) in rows.chunks_mut(size.0).enumerate() {
                    blur_row(chain, out, i * band + j, row, a, texel_angle);
                }
            });
        }
    });
    Equirect { texels, ..out }
}

/// Row `y` of [`blur`]'s output, for GGX width `a`.
fn blur_row(
    chain: &[Equirect],
    out: &Equirect,
    y: usize,
    row: &mut [Vec3],
    a: f32,
    texel_angle: f32,
) {
    for (x, texel) in row.iter_mut().enumerate() {
        let n = out.direction(x, y);
        let (t, b) = basis(n);
        let mut sum = Vec3::ZERO;
        let mut weight = 0.0;
        for i in 0..SAMPLES {
            let xi = hammersley(i, SAMPLES);
            let h_local = ggx_half_vector(xi, a);
            let h = t * h_local.x + b * h_local.y + n * h_local.z;
            let l = 2.0 * n.dot(h) * h - n;
            let n_l = n.dot(l);
            if n_l <= 0.0 {
                continue;
            }
            // The source level whose texels cover this sample's share of
            // the sphere.
            let pdf = d_ggx(h_local.z, a) / 4.0;
            let sample_angle = 1.0 / (SAMPLES as f32 * pdf + 1e-4);
            let lod = (0.5 * (sample_angle / texel_angle).log2() + 1.0)
                .clamp(0.0, (chain.len() - 1) as f32);
            let src = &chain[lod.round() as usize];
            sum += src.sample(uv_of(l)) * n_l;
            weight += n_l;
        }
        *texel = if weight > 0.0 {
            sum / weight
        } else {
            Vec3::ZERO
        };
    }
}

/// Tangent and bitangent around `n`.
fn basis(n: Vec3) -> (Vec3, Vec3) {
    let up = if n.y.abs() < 0.999 { Vec3::Y } else { Vec3::X };
    let t = up.cross(n).normalize();
    (t, n.cross(t))
}

fn hammersley(i: u32, n: u32) -> Vec2 {
    Vec2::new(
        i as f32 / n as f32,
        i.reverse_bits() as f32 * 2.328_306_4e-10,
    )
}

/// A GGX-distributed half vector around +Z.
fn ggx_half_vector(xi: Vec2, a: f32) -> Vec3 {
    let phi = 2.0 * PI * xi.x;
    let cos_t = ((1.0 - xi.y) / (1.0 + (a * a - 1.0) * xi.y))
        .max(0.0)
        .sqrt();
    let sin_t = (1.0 - cos_t * cos_t).max(0.0).sqrt();
    Vec3::new(sin_t * phi.cos(), sin_t * phi.sin(), cos_t)
}

fn d_ggx(n_h: f32, a: f32) -> f32 {
    let a2 = (a * a).max(1e-8);
    let f = n_h * n_h * (a2 - 1.0) + 1.0;
    a2 / (PI * f * f)
}

/// The diffuse light of an environment as nine SH coefficients, already
/// convolved with the cosine lobe and divided by π (so evaluating them
/// gives what a white Lambertian surface reflects).
fn sh9(env: &Equirect) -> [Vec3; 9] {
    let mut c = [Vec3::ZERO; 9];
    let mut total = 0.0;
    for y in 0..env.height {
        let theta = (y as f32 + 0.5) / env.height as f32 * PI;
        // Solid angle of a texel on this row.
        let dw = theta.sin() * (PI / env.height as f32) * (2.0 * PI / env.width as f32);
        for x in 0..env.width {
            let d = env.direction(x, y);
            let col = env.texels[y * env.width + x];
            for (k, b) in sh_basis(d).iter().enumerate() {
                c[k] += col * *b * dw;
            }
            total += dw;
        }
    }
    // Correct the sum to exactly 4π.
    let fix = 4.0 * PI / total;
    // Cosine-lobe convolution per band, then / π.
    let band = [PI, 2.0 * PI / 3.0, PI / 4.0];
    for (k, coeff) in c.iter_mut().enumerate() {
        let l = match k {
            0 => 0,
            1..=3 => 1,
            _ => 2,
        };
        *coeff *= fix * band[l] / PI;
    }
    c
}

/// The real SH basis up to band 2 at `d`.
pub fn sh_basis(d: Vec3) -> [f32; 9] {
    [
        0.282_095,
        0.488_603 * d.y,
        0.488_603 * d.z,
        0.488_603 * d.x,
        1.092_548 * d.x * d.y,
        1.092_548 * d.y * d.z,
        0.315_392 * (3.0 * d.z * d.z - 1.0),
        1.092_548 * d.x * d.z,
        0.546_274 * (d.x * d.x - d.y * d.y),
    ]
}

/// The split-sum BRDF table: for n·v (across) and roughness (down), the
/// scale and bias to apply to F0 for the prefiltered reflection.
pub fn brdf_lut() -> Vec<[f32; 2]> {
    let n = LUT_SIZE;
    let mut out = Vec::with_capacity(n * n);
    for y in 0..n {
        let roughness = (y as f32 + 0.5) / n as f32;
        let a = roughness * roughness;
        for x in 0..n {
            let n_v = ((x as f32 + 0.5) / n as f32).max(1e-3);
            let v = Vec3::new((1.0 - n_v * n_v).sqrt(), 0.0, n_v);
            let (mut scale, mut bias) = (0.0, 0.0);
            const COUNT: u32 = 128;
            for i in 0..COUNT {
                let h = ggx_half_vector(hammersley(i, COUNT), a);
                let l = 2.0 * v.dot(h) * h - v;
                let (n_l, n_h, v_h) = (l.z.max(0.0), h.z.max(0.0), v.dot(h).max(0.0));
                if n_l > 0.0 {
                    let g = smith_g(n_v, n_l, a);
                    let g_vis = g * v_h / (n_h * n_v).max(1e-6);
                    let fc = (1.0 - v_h).powi(5);
                    scale += (1.0 - fc) * g_vis;
                    bias += fc * g_vis;
                }
            }
            out.push([scale / COUNT as f32, bias / COUNT as f32]);
        }
    }
    out
}

/// Smith G for image-based lighting (k = a / 2).
fn smith_g(n_v: f32, n_l: f32, a: f32) -> f32 {
    let k = a / 2.0;
    let g1 = |x: f32| x / (x * (1.0 - k) + k);
    g1(n_v) * g1(n_l)
}

/// f32 to IEEE half floats (round to nearest), for Rgba16Float textures.
pub fn f16_bits(f: f32) -> u16 {
    let bits = f.to_bits();
    let sign = ((bits >> 16) & 0x8000) as u16;
    let exp = ((bits >> 23) & 0xff) as i32;
    let mant = bits & 0x7f_ffff;
    if exp == 0xff {
        return sign | 0x7c00 | if mant != 0 { 0x200 } else { 0 };
    }
    let e = exp - 127 + 15;
    if e >= 31 {
        return sign | 0x7bff; // largest finite
    }
    if e <= 0 {
        if e < -10 {
            return sign;
        }
        let m = (mant | 0x80_0000) >> (1 - e);
        return sign | ((m + 0x1000) >> 13) as u16;
    }
    let half = sign | ((e as u16) << 10) | (mant >> 13) as u16;
    // Round to nearest.
    if mant & 0x1000 != 0 { half + 1 } else { half }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn directions_round_trip() {
        for d in [
            Vec3::X,
            Vec3::NEG_Z,
            Vec3::new(0.3, 0.5, 0.8).normalize(),
            Vec3::new(-0.6, -0.2, 0.1).normalize(),
        ] {
            let back = direction(uv_of(d));
            assert!((back - d).length() < 1e-4, "{d} {back}");
        }
        assert!((direction(Vec2::new(0.5, 0.0)) - Vec3::Y).length() < 1e-5);
    }

    #[test]
    fn uniform_light_stays_uniform() {
        let env = Equirect {
            width: 64,
            height: 32,
            texels: vec![Vec3::splat(0.5); 64 * 32],
        };
        let p = prepare(&env);
        assert_eq!(p.levels.len(), LEVELS);
        // Diffuse: a white surface reflects the same 0.5 in every direction.
        for n in [Vec3::Y, Vec3::NEG_X, Vec3::new(0.3, -0.8, 0.5).normalize()] {
            let basis = sh_basis(n);
            let e: Vec3 = p.sh.iter().zip(basis).map(|(c, b)| *c * b).sum();
            assert!((e - Vec3::splat(0.5)).length() < 0.02, "{e}");
        }
        // Reflections: every level stays 0.5.
        for level in &p.levels {
            for t in &level.texels {
                assert!((*t - Vec3::splat(0.5)).length() < 0.01);
            }
        }
    }

    #[test]
    fn brdf_table_is_sensible() {
        let lut = brdf_lut();
        assert_eq!(lut.len(), LUT_SIZE * LUT_SIZE);
        // Smooth, head-on: reflects F0 (scale ≈ 1, bias ≈ 0).
        let [s, b] = lut[LUT_SIZE - 1];
        assert!(s > 0.9 && b < 0.05, "{s} {b}");
        for [s, b] in lut {
            assert!((0.0..=1.05).contains(&(s + b)));
        }
    }

    #[test]
    fn half_floats() {
        assert_eq!(f16_bits(0.0), 0);
        assert_eq!(f16_bits(1.0), 0x3c00);
        assert_eq!(f16_bits(-2.0), 0xc000);
        assert_eq!(f16_bits(0.5), 0x3800);
        assert_eq!(f16_bits(1e9), 0x7bff);
    }

    #[test]
    fn studio_is_brighter_towards_the_key() {
        let key = Vec3::new(-0.4, 0.7, 0.6).normalize();
        let env = studio(key);
        let at = |d: Vec3| env.sample(uv_of(d));
        assert!(at(key).x > 3.0 * at(-key).x);
        // Sky above the ground.
        assert!(at(Vec3::Y).x > at(Vec3::NEG_Y).x);
    }
}
