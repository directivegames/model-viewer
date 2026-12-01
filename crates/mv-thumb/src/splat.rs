//! Gaussian splats on the CPU: each one's projected ellipse, blended back
//! to front over the meshes (hidden behind them by the depth buffer).
//! Splats are soft, so they are drawn at the output size, not
//! supersampled like the meshes: a million of them cover many pixels.

use glam::{Mat3, Vec2, Vec3, Vec4};
use mv_core::splat::{Splats, sort_back_to_front};

use crate::camera::Camera;
use crate::raster::Target;
use crate::texture::srgb8_to_linear;

/// Draws `splats` over `target`, a supersampled target (`ss` samples per
/// output pixel each way).
pub fn draw(target: &mut Target, ss: u32, splats: &Splats, camera: &Camera) {
    let (ow, oh) = (target.width() / ss, target.height() / ss);
    let mut layer = vec![Vec4::ZERO; (ow * oh) as usize];
    let (w, h) = (ow as f32, oh as f32);
    let view = camera.view;
    let proj = camera.proj;
    let fx = proj.x_axis.x * w * 0.5;
    let fy = proj.y_axis.y * h * 0.5;
    let rotation = Mat3::from_mat4(view);
    let mut order = Vec::new();
    sort_back_to_front(&splats.positions, -view.row(2), &mut order);
    let lut: Vec<f32> = (0..=255u8).map(srgb8_to_linear).collect();
    let linear = |c: f32| lut[(c.clamp(0.0, 1.0) * 255.0 + 0.5) as usize];

    for &i in &order {
        let i = i as usize;
        let p = splats.positions[i];
        let v = view.transform_point3(p);
        let z = -v.z;
        if z <= 1e-6 {
            continue;
        }
        let ndc_z = {
            let c = proj * v.extend(1.0);
            c.z / c.w
        };
        if !(0.0..=1.0).contains(&ndc_z) {
            continue;
        }
        let center = Vec2::new(w * 0.5 + fx * v.x / z, h * 0.5 - fy * v.y / z);

        // The 2D covariance in pixels (y down), with a pixel-wide filter.
        let m = Mat3::from_quat(splats.rotations[i]) * Mat3::from_diagonal(splats.scales[i]);
        let cov3 = m * m.transpose();
        let j = Mat3::from_cols(
            Vec3::new(fx / z, 0.0, 0.0),
            Vec3::new(0.0, -fy / z, 0.0),
            Vec3::new(fx * v.x / (z * z), -fy * v.y / (z * z), 0.0),
        );
        let t = j * rotation;
        let cov2 = t * cov3 * t.transpose();
        let (a0, b, c0) = (cov2.x_axis.x, cov2.y_axis.x, cov2.y_axis.y);
        let (a, c) = (a0 + 0.3, c0 + 0.3);
        let det = a * c - b * b;
        if det <= 0.0 || !det.is_finite() {
            continue;
        }
        let color = splats.color(i, (p - camera.eye).normalize_or_zero());
        let mut opacity = color.w;
        if splats.antialiased {
            opacity *= ((a0 * c0 - b * b).max(0.0) / det).sqrt();
        }
        if opacity < 1.0 / 255.0 {
            continue;
        }
        let rgb = Vec3::new(linear(color.x), linear(color.y), linear(color.z));
        let conic = Vec3::new(c / det, -b / det, a / det);
        // Out to where it fades below 1/255.
        let reach = (2.0 * (opacity * 255.0).ln()).max(0.0).sqrt();
        let radius = Vec2::new(a.sqrt(), c.sqrt()) * reach;
        let min = (center - radius).floor().max(Vec2::ZERO);
        let max = (center + radius).ceil().min(Vec2::new(w - 1.0, h - 1.0));
        if min.x > max.x || min.y > max.y {
            continue;
        }
        for y in min.y as u32..=max.y as u32 {
            for x in min.x as u32..=max.x as u32 {
                let d = Vec2::new(x as f32 + 0.5, y as f32 + 0.5) - center;
                let power =
                    -0.5 * (conic.x * d.x * d.x + 2.0 * conic.y * d.x * d.y + conic.z * d.y * d.y);
                if power > 0.0 {
                    continue;
                }
                let alpha = (opacity * power.exp()).min(0.99);
                if alpha < 1.0 / 255.0 {
                    continue;
                }
                // Hidden by a mesh at the pixel's centre sample.
                if ndc_z >= target.depth_at(x * ss + ss / 2, y * ss + ss / 2) {
                    continue;
                }
                let dst = &mut layer[(y * ow + x) as usize];
                *dst = (rgb * alpha).extend(alpha) + *dst * (1.0 - alpha);
            }
        }
    }
    target.set_overlay(layer);
}
