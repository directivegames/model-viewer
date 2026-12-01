//! Z-buffered triangle rasteriser with perspective-correct interpolation.

use std::collections::HashMap;

use glam::{Mat3, Vec2, Vec3, Vec4, Vec4Swizzles};
use mv_core::{AlphaMode, Material, Scene, TexRef};

use crate::RgbaImage;
use crate::camera::Camera;
use crate::texture::{Tex, linear_to_srgb8, srgb8_to_linear};

/// Colour (linear, premultiplied alpha) and depth buffers.
pub struct Target {
    w: u32,
    h: u32,
    color: Vec<Vec4>,
    depth: Vec<f32>,
    /// Drawn over the averaged image (at the output size): the splats.
    overlay: Option<Vec<Vec4>>,
}

impl Target {
    pub fn new(w: u32, h: u32) -> Self {
        let n = (w * h) as usize;
        Self {
            w,
            h,
            color: vec![Vec4::ZERO; n],
            depth: vec![f32::INFINITY; n],
            overlay: None,
        }
    }

    pub fn width(&self) -> u32 {
        self.w
    }

    pub fn height(&self) -> u32 {
        self.h
    }

    /// The depth drawn at pixel (x, y).
    pub fn depth_at(&self, x: u32, y: u32) -> f32 {
        self.depth[(y * self.w + x) as usize]
    }

    /// Premultiplied linear colours to draw over the image after averaging
    /// (`ss` times smaller than this target each way).
    pub fn set_overlay(&mut self, overlay: Vec<Vec4>) {
        self.overlay = Some(overlay);
    }

    /// Averages `ss`×`ss` blocks, composites over `background` and encodes sRGB.
    pub fn resolve(&self, ss: u32, background: [u8; 4]) -> RgbaImage {
        let (ow, oh) = (self.w / ss, self.h / ss);
        let bg_a = background[3] as f32 / 255.0;
        let bg = Vec4::new(
            srgb8_to_linear(background[0]) * bg_a,
            srgb8_to_linear(background[1]) * bg_a,
            srgb8_to_linear(background[2]) * bg_a,
            bg_a,
        );
        let mut pixels = Vec::with_capacity((ow * oh * 4) as usize);
        let inv = 1.0 / (ss * ss) as f32;
        for y in 0..oh {
            for x in 0..ow {
                let mut sum = Vec4::ZERO;
                for sy in 0..ss {
                    let row = ((y * ss + sy) * self.w + x * ss) as usize;
                    for sx in 0..ss as usize {
                        sum += self.color[row + sx];
                    }
                }
                let mut c = sum * inv;
                if let Some(o) = &self.overlay {
                    let o = o[(y * ow + x) as usize];
                    c = o + c * (1.0 - o.w);
                }
                let c = c + bg * (1.0 - c.w);
                let a = c.w;
                let rgb = if a > 0.0 { c.xyz() / a } else { Vec3::ZERO };
                pixels.extend_from_slice(&[
                    linear_to_srgb8(rgb.x),
                    linear_to_srgb8(rgb.y),
                    linear_to_srgb8(rgb.z),
                    (a.clamp(0.0, 1.0) * 255.0 + 0.5) as u8,
                ]);
            }
        }
        RgbaImage {
            width: ow,
            height: oh,
            pixels,
        }
    }
}

/// A transformed vertex.
#[derive(Clone, Copy)]
struct V {
    /// Screen position in pixels (y down).
    screen: Vec2,
    /// Depth in 0..1 (linear in screen space).
    z: f32,
    /// 1 / clip w, for perspective-correct interpolation.
    inv_w: f32,
    normal: Vec3,
    uv0: Vec2,
    uv1: Vec2,
    color: Vec4,
}

/// Lights, in world space.
struct Lights {
    key_dir: Vec3,
    key: Vec3,
    fill_dir: Vec3,
    fill: Vec3,
    sky: Vec3,
    ground: Vec3,
    view_dir: Vec3,
}

/// Textures prepared for one render, keyed by (texture index, is sRGB).
type TexCache = HashMap<(usize, bool), Tex>;

struct Ctx {
    lights: Lights,
    textures: TexCache,
}

impl Ctx {
    fn sample(&self, tex: &Option<TexRef>, srgb: bool, v: &V) -> Option<Vec4> {
        let r = tex.as_ref()?;
        let t = self.textures.get(&(r.texture, srgb))?;
        let uv = if r.tex_coord == 1 { v.uv1 } else { v.uv0 };
        Some(t.sample(r.apply(uv)))
    }

    /// Shades one sample. Returns linear premultiplied RGBA.
    fn shade(&self, m: &Material, v: &V, front: bool) -> Vec4 {
        let mut base = m.base_color * v.color;
        if let Some(t) = self.sample(&m.base_color_texture, true, v) {
            base *= t;
        }
        let alpha = match m.alpha_mode {
            AlphaMode::Opaque => 1.0,
            _ => base.w.clamp(0.0, 1.0),
        };
        let rgb = if m.unlit {
            base.xyz()
        } else {
            let (mut metallic, mut roughness) = (m.metallic, m.roughness);
            if let Some(t) = self.sample(&m.metallic_roughness_texture, false, v) {
                roughness *= t.y;
                metallic *= t.z;
            }
            let roughness = roughness.clamp(0.04, 1.0);
            let metallic = metallic.clamp(0.0, 1.0);
            let mut n = v.normal.normalize_or(Vec3::Y);
            if !front {
                n = -n;
            }
            let l = &self.lights;
            let hemi = l.ground.lerp(l.sky, n.y * 0.5 + 0.5);
            let diffuse_color = base.xyz() * (1.0 - metallic);
            let f0 = Vec3::splat(0.04).lerp(base.xyz(), metallic);
            let n_key = n.dot(l.key_dir).max(0.0);
            let n_fill = n.dot(l.fill_dir).max(0.0);
            let diffuse = diffuse_color * (hemi + l.key * n_key + l.fill * n_fill);
            // Blinn-Phong highlight from the key light, plus a rough stand-in
            // for environment reflection so metals are not black.
            let h = (l.key_dir + l.view_dir).normalize_or(Vec3::Y);
            let shininess =
                (2.0 / (roughness * roughness * roughness * roughness) - 2.0).clamp(1.0, 2048.0);
            let spec_norm = (shininess + 8.0) / (8.0 * std::f32::consts::PI);
            let highlight = f0 * l.key * spec_norm * n.dot(h).max(0.0).powf(shininess) * n_key;
            let env = f0 * hemi * (1.6 - roughness);
            diffuse + highlight + env
        };
        let mut emissive = m.emissive;
        if emissive != Vec3::ZERO
            && let Some(t) = self.sample(&m.emissive_texture, true, v)
        {
            emissive *= t.xyz();
        }
        ((rgb + emissive) * alpha).extend(alpha)
    }
}

pub fn draw_scene(target: &mut Target, scene: &Scene, camera: &Camera) {
    let back = -camera.forward;
    let lights = Lights {
        key_dir: (-camera.right * 0.45 + camera.up * 0.75 + back * 0.5).normalize(),
        key: Vec3::splat(0.85),
        fill_dir: (camera.right * 0.7 + camera.up * 0.05 + back * 0.4).normalize(),
        fill: Vec3::splat(0.25),
        sky: Vec3::splat(0.42),
        ground: Vec3::splat(0.16),
        view_dir: back,
    };
    let ctx = Ctx {
        lights,
        textures: prepare_textures(scene),
    };

    let vp = camera.view_proj();
    let (w, h) = (target.w as f32, target.h as f32);
    let mut blended: Vec<([V; 3], &Material, f32)> = Vec::new();

    for (prim, world) in scene.draws() {
        let material = scene.material(prim);
        let mvp = vp * *world;
        let normal_matrix = Mat3::from_mat4(*world).inverse().transpose();
        let mirrored = world.determinant() < 0.0;
        let verts: Vec<V> = (0..prim.positions.len())
            .map(|i| {
                let clip = mvp * prim.positions[i].extend(1.0);
                let inv_w = if clip.w.abs() > 1e-12 {
                    1.0 / clip.w
                } else {
                    0.0
                };
                let ndc = clip.xyz() * inv_w;
                V {
                    screen: Vec2::new((ndc.x * 0.5 + 0.5) * w, (0.5 - ndc.y * 0.5) * h),
                    z: ndc.z,
                    inv_w,
                    normal: normal_matrix * prim.normals[i],
                    uv0: prim.uv0.as_ref().map_or(Vec2::ZERO, |u| u[i]),
                    uv1: prim.uv1.as_ref().map_or(Vec2::ZERO, |u| u[i]),
                    color: prim.colors.as_ref().map_or(Vec4::ONE, |c| c[i]),
                }
            })
            .collect();
        for tri in prim.indices.as_chunks::<3>().0 {
            let mut t = [
                verts[tri[0] as usize],
                verts[tri[1] as usize],
                verts[tri[2] as usize],
            ];
            if mirrored {
                t.swap(1, 2);
            }
            if material.alpha_mode == AlphaMode::Blend {
                let depth = (t[0].z + t[1].z + t[2].z) / 3.0;
                blended.push((t, material, depth));
            } else {
                raster_triangle(target, &ctx, material, &t);
            }
        }
    }

    // Transparent triangles last, far to near.
    blended.sort_by(|a, b| b.2.total_cmp(&a.2));
    for (t, material, _) in &blended {
        raster_triangle(target, &ctx, material, t);
    }
}

fn prepare_textures(scene: &Scene) -> TexCache {
    let mut cache = TexCache::new();
    for m in &scene.materials {
        let refs = [
            (m.base_color_texture, true),
            (m.emissive_texture, true),
            (m.metallic_roughness_texture, false),
        ];
        for (r, srgb) in refs {
            let Some(r) = r else { continue };
            if cache.contains_key(&(r.texture, srgb)) {
                continue;
            }
            if let Some((img, sampler)) = scene.image(&r) {
                cache.insert((r.texture, srgb), Tex::prepare(img, sampler, srgb));
            }
        }
    }
    cache
}

fn edge(a: Vec2, b: Vec2, c: Vec2) -> f32 {
    (b.x - a.x) * (c.y - a.y) - (b.y - a.y) * (c.x - a.x)
}

fn raster_triangle(target: &mut Target, ctx: &Ctx, m: &Material, t: &[V; 3]) {
    // The camera is fitted around all geometry, so vertices behind it only
    // come from degenerate data; skip rather than clip.
    if t.iter().any(|v| v.inv_w <= 0.0 || !v.screen.is_finite()) {
        return;
    }
    let area = edge(t[0].screen, t[1].screen, t[2].screen);
    if area.abs() < 1e-12 {
        return;
    }
    // Counter-clockwise in glTF becomes negative area with y pointing down.
    let front = area < 0.0;
    if !front && !m.double_sided {
        return;
    }

    let min = t[0].screen.min(t[1].screen).min(t[2].screen);
    let max = t[0].screen.max(t[1].screen).max(t[2].screen);
    let x0 = (min.x.floor().max(0.0)) as u32;
    let y0 = (min.y.floor().max(0.0)) as u32;
    let x1 = (max.x.ceil().min(target.w as f32)) as u32;
    let y1 = (max.y.ceil().min(target.h as f32)) as u32;
    let inv_area = 1.0 / area;

    for y in y0..y1 {
        for x in x0..x1 {
            let p = Vec2::new(x as f32 + 0.5, y as f32 + 0.5);
            let b0 = edge(t[1].screen, t[2].screen, p) * inv_area;
            let b1 = edge(t[2].screen, t[0].screen, p) * inv_area;
            let b2 = edge(t[0].screen, t[1].screen, p) * inv_area;
            if b0 < 0.0 || b1 < 0.0 || b2 < 0.0 {
                continue;
            }
            let z = b0 * t[0].z + b1 * t[1].z + b2 * t[2].z;
            let i = (y * target.w + x) as usize;
            if !(0.0..=1.0).contains(&z) || z >= target.depth[i] {
                continue;
            }
            // Perspective-correct weights.
            let (p0, p1, p2) = (b0 * t[0].inv_w, b1 * t[1].inv_w, b2 * t[2].inv_w);
            let s = 1.0 / (p0 + p1 + p2);
            let (p0, p1, p2) = (p0 * s, p1 * s, p2 * s);
            let v = V {
                screen: p,
                z,
                inv_w: 0.0,
                normal: t[0].normal * p0 + t[1].normal * p1 + t[2].normal * p2,
                uv0: t[0].uv0 * p0 + t[1].uv0 * p1 + t[2].uv0 * p2,
                uv1: t[0].uv1 * p0 + t[1].uv1 * p1 + t[2].uv1 * p2,
                color: t[0].color * p0 + t[1].color * p1 + t[2].color * p2,
            };
            let c = ctx.shade(m, &v, front);
            match m.alpha_mode {
                AlphaMode::Opaque => {
                    target.color[i] = c;
                    target.depth[i] = z;
                }
                AlphaMode::Mask => {
                    if c.w >= m.alpha_cutoff {
                        target.color[i] = c / c.w;
                        target.depth[i] = z;
                    }
                }
                AlphaMode::Blend => {
                    let dst = target.color[i];
                    target.color[i] = c + dst * (1.0 - c.w);
                }
            }
        }
    }
}
