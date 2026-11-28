use std::sync::OnceLock;

use glam::{Vec2, Vec4};
use mv_core::{Image, Sampler, Wrap};

/// Textures larger than this are box-filtered down before rendering. A
/// thumbnail never shows more detail, and smaller textures alias less.
const MAX_SIZE: u32 = 512;

/// A texture prepared for sampling: linear RGBA floats.
pub struct Tex {
    w: u32,
    h: u32,
    data: Vec<Vec4>,
    sampler: Sampler,
}

fn srgb_to_linear_lut() -> &'static [f32; 256] {
    static LUT: OnceLock<[f32; 256]> = OnceLock::new();
    LUT.get_or_init(|| {
        std::array::from_fn(|i| {
            let c = i as f32 / 255.0;
            if c <= 0.04045 {
                c / 12.92
            } else {
                ((c + 0.055) / 1.055).powf(2.4)
            }
        })
    })
}

impl Tex {
    /// Converts an image to linear floats (decoding sRGB if `srgb`), reducing it
    /// by a power of two until it fits in [`MAX_SIZE`].
    pub fn prepare(img: &Image, sampler: &Sampler, srgb: bool) -> Tex {
        let lut = srgb_to_linear_lut();
        let decode = |v: u8| {
            if srgb {
                lut[v as usize]
            } else {
                v as f32 / 255.0
            }
        };
        let mut k = 1u32;
        while img.width.max(img.height) / k > MAX_SIZE {
            k *= 2;
        }
        let w = (img.width / k).max(1);
        let h = (img.height / k).max(1);
        let mut data = Vec::with_capacity((w * h) as usize);
        for y in 0..h {
            for x in 0..w {
                let mut sum = Vec4::ZERO;
                let mut count = 0.0;
                for sy in (y * k)..((y + 1) * k).min(img.height) {
                    for sx in (x * k)..((x + 1) * k).min(img.width) {
                        let i = ((sy * img.width + sx) * 4) as usize;
                        let p = &img.rgba[i..i + 4];
                        sum += Vec4::new(
                            decode(p[0]),
                            decode(p[1]),
                            decode(p[2]),
                            p[3] as f32 / 255.0,
                        );
                        count += 1.0;
                    }
                }
                data.push(sum / count);
            }
        }
        Tex {
            w,
            h,
            data,
            sampler: *sampler,
        }
    }

    fn texel(&self, x: i64, y: i64) -> Vec4 {
        let x = wrap(x, self.w as i64, self.sampler.wrap_u);
        let y = wrap(y, self.h as i64, self.sampler.wrap_v);
        self.data[(y * self.w as i64 + x) as usize]
    }

    /// Samples at a UV coordinate (bilinear unless the file asks for nearest).
    pub fn sample(&self, uv: Vec2) -> Vec4 {
        if !uv.is_finite() {
            return Vec4::ONE;
        }
        let x = uv.x * self.w as f32 - 0.5;
        let y = uv.y * self.h as f32 - 0.5;
        if self.sampler.nearest {
            return self.texel((x + 0.5).floor() as i64, (y + 0.5).floor() as i64);
        }
        let x0 = x.floor();
        let y0 = y.floor();
        let fx = x - x0;
        let fy = y - y0;
        let (x0, y0) = (x0 as i64, y0 as i64);
        let top = self.texel(x0, y0).lerp(self.texel(x0 + 1, y0), fx);
        let bottom = self.texel(x0, y0 + 1).lerp(self.texel(x0 + 1, y0 + 1), fx);
        top.lerp(bottom, fy)
    }
}

fn wrap(i: i64, n: i64, mode: Wrap) -> i64 {
    match mode {
        Wrap::Repeat => i.rem_euclid(n),
        Wrap::ClampToEdge => i.clamp(0, n - 1),
        Wrap::MirroredRepeat => {
            let period = i.rem_euclid(2 * n);
            if period < n {
                period
            } else {
                2 * n - 1 - period
            }
        }
    }
}

/// Encodes a linear value in 0..1 as an sRGB byte.
pub fn linear_to_srgb8(c: f32) -> u8 {
    let c = c.clamp(0.0, 1.0);
    let s = if c <= 0.003_130_8 {
        c * 12.92
    } else {
        1.055 * c.powf(1.0 / 2.4) - 0.055
    };
    (s * 255.0 + 0.5) as u8
}

/// Decodes an sRGB byte to a linear value.
pub fn srgb8_to_linear(v: u8) -> f32 {
    srgb_to_linear_lut()[v as usize]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wrap_modes() {
        assert_eq!(wrap(-1, 4, Wrap::Repeat), 3);
        assert_eq!(wrap(5, 4, Wrap::ClampToEdge), 3);
        assert_eq!(wrap(4, 4, Wrap::MirroredRepeat), 3);
        assert_eq!(wrap(-1, 4, Wrap::MirroredRepeat), 0);
    }

    #[test]
    fn srgb_round_trip() {
        for v in [0u8, 1, 50, 128, 200, 255] {
            assert_eq!(linear_to_srgb8(srgb8_to_linear(v)), v);
        }
    }

    #[test]
    fn large_images_are_reduced() {
        let img = Image {
            name: None,
            width: 2048,
            height: 1024,
            rgba: vec![255; 2048 * 1024 * 4],
        };
        let t = Tex::prepare(&img, &Sampler::default(), true);
        assert_eq!((t.w, t.h), (512, 256));
        assert!(
            (t.sample(Vec2::new(0.3, 0.7)) - Vec4::ONE)
                .abs()
                .max_element()
                < 1e-5
        );
    }
}
