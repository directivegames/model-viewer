//! The textures list over the 3D view (T): each image the model's
//! materials use, with a thumbnail, its size and what it is used for.
//! Clicking one, or moving to it with Up / Down, shows it large at the
//! bottom left of the view and highlights the parts whose materials use it
//! (drawn by the renderer). Buttons under the picture show one channel at a
//! time and the model's UV layout over it.

use std::sync::Arc;

use egui::text::{LayoutJob, TextWrapping};
use egui::{Color32, CornerRadius, FontId, Pos2, Rect, RichText, Stroke, StrokeKind, vec2};
use mv_core::Scene;

use super::list::{self, ListPick, plural};
use super::style;
use crate::prepare::MipChain;

const ROW: f32 = 38.0;
const THUMB: f32 = 30.0;
/// Largest side of the row thumbnails and of the picked texture's view, in
/// pixels.
const THUMB_PIXELS: u32 = 64;
const PREVIEW_PIXELS: u32 = 512;
/// Largest side of the picked texture's view, in points.
const VIEW_SIZE: f32 = 256.0;
/// What the view adds around the picture: margins, the channel buttons and
/// three lines of text.
const VIEW_EXTRA: f32 = 112.0;
/// Rows of the list kept visible above the view, at least.
const MIN_LIST: f32 = 40.0 + 3.0 * ROW;

/// One image in the list, in the scene's image order.
#[derive(Clone)]
pub struct TextureEntry {
    pub name: String,
    /// Width and height; `None` when the image could not be loaded.
    pub size: Option<(u32, u32)>,
    /// What the materials use it as ("base colour", "normal", …).
    pub slots: Vec<&'static str>,
    /// The materials using it (renderer indices).
    pub materials: Vec<usize>,
    /// Draw calls whose material uses it.
    pub draws: usize,
    /// GPU memory of its mip chain, in bytes.
    pub bytes: u64,
    /// Small and larger previews, uploaded to egui.
    pub thumb: Option<egui::TextureHandle>,
    pub preview: Option<egui::TextureHandle>,
    /// The preview's pixels (RGBA8), for the channel views.
    pub pixels: Option<Preview>,
}

/// A preview level's pixels.
#[derive(Clone)]
pub struct Preview {
    pub width: u32,
    pub height: u32,
    pub rgba: Arc<Vec<u8>>,
}

/// Which channels the picked texture's view shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Channel {
    /// Colour and transparency (over a checkerboard).
    #[default]
    Rgba,
    /// Colour only, opaque.
    Rgb,
    R,
    G,
    B,
    /// Transparency as grey.
    A,
}

impl Channel {
    const ALL: [(Channel, &'static str, &'static str); 6] = [
        (Channel::Rgba, "RGBA", "Colour and transparency"),
        (Channel::Rgb, "RGB", "Colour only, ignoring transparency"),
        (Channel::R, "R", "Red channel (occlusion in packed maps)"),
        (Channel::G, "G", "Green channel (roughness in packed maps)"),
        (Channel::B, "B", "Blue channel (metallic in packed maps)"),
        (Channel::A, "A", "Alpha channel"),
    ];

    /// `rgba` shown as this channel: one opaque grey per texel for R, G, B
    /// and A, or the colour without alpha for RGB. `None` for RGBA (the
    /// texture as it is).
    pub fn apply(self, rgba: &[u8]) -> Option<Vec<u8>> {
        let pick =
            |f: fn(&[u8; 4]) -> [u8; 4]| Some(rgba.as_chunks::<4>().0.iter().flat_map(f).collect());
        match self {
            Channel::Rgba => None,
            Channel::Rgb => pick(|p| [p[0], p[1], p[2], 255]),
            Channel::R => pick(|p| [p[0], p[0], p[0], 255]),
            Channel::G => pick(|p| [p[1], p[1], p[1], 255]),
            Channel::B => pick(|p| [p[2], p[2], p[2], 255]),
            Channel::A => pick(|p| [p[3], p[3], p[3], 255]),
        }
    }
}

/// The picked texture's view: its options, and the images the viewer makes
/// for them (the channel shown, the UV layout).
#[derive(Default)]
pub struct TextureView {
    pub channel: Channel,
    /// Draw the UV layout of the parts using the texture over it.
    pub uv: bool,
    /// The picked texture in `channel` (`None`: the preview as it is), and
    /// which texture and channel it was made for.
    pub picture: Option<egui::TextureHandle>,
    pub picture_for: Option<(usize, Channel)>,
    /// The UV layout (white lines on transparent), and for which texture.
    pub uv_image: Option<egui::TextureHandle>,
    pub uv_for: Option<usize>,
}

/// What each of `scene`'s images is used for: per image, its slots and
/// the materials using it, in material order.
pub fn usage(scene: &Scene) -> Vec<(Vec<&'static str>, Vec<usize>)> {
    let mut usage = vec![(Vec::new(), Vec::new()); scene.images.len()];
    for (mi, m) in scene.materials.iter().enumerate() {
        for (tex, slot) in slots(m) {
            let image = tex
                .as_ref()
                .and_then(|t| scene.textures.get(t.texture)?.image);
            let Some((slots, materials)) = image.and_then(|i| usage.get_mut(i)) else {
                continue;
            };
            if !slots.contains(&slot) {
                slots.push(slot);
            }
            if !materials.contains(&mi) {
                materials.push(mi);
            }
        }
    }
    usage
}

/// A material's texture slots and their names.
pub fn slots(m: &mv_core::Material) -> [(&Option<mv_core::TexRef>, &'static str); 5] {
    [
        (&m.base_color_texture, "base colour"),
        (&m.metallic_roughness_texture, "metallic-roughness"),
        (&m.normal_texture, "normal"),
        (&m.occlusion_texture, "occlusion"),
        (&m.emissive_texture, "emissive"),
    ]
}

/// The list entries for `scene`, with previews from its mip chains (one
/// per image) uploaded through `ctx`. `material_draws` is the number of
/// draw calls per material.
pub fn entries(
    ctx: &egui::Context,
    scene: &Scene,
    mips: &[Option<MipChain>],
    material_draws: &[usize],
) -> Vec<TextureEntry> {
    usage(scene)
        .into_iter()
        .enumerate()
        .map(|(i, (slots, materials))| {
            let image = scene.images.get(i).and_then(Option::as_ref);
            let name = image
                .and_then(|img| img.name.as_deref())
                .map(file_name)
                .filter(|n| !n.is_empty())
                .unwrap_or_else(|| format!("Image {i}"));
            let chain = mips.get(i).and_then(Option::as_ref);
            let upload = |max: u32, what: &str| {
                let chain = chain?;
                let (w, h, pixels) = level_at_most(chain, max)?;
                let image =
                    egui::ColorImage::from_rgba_unmultiplied([w as usize, h as usize], pixels);
                Some(ctx.load_texture(
                    format!("texture {i} {what}"),
                    image,
                    egui::TextureOptions::LINEAR,
                ))
            };
            let pixels =
                chain
                    .and_then(|c| level_at_most(c, PREVIEW_PIXELS))
                    .map(|(width, height, px)| Preview {
                        width,
                        height,
                        rgba: Arc::new(px.to_vec()),
                    });
            TextureEntry {
                name,
                size: chain.map(|c| (c.width, c.height)),
                draws: materials
                    .iter()
                    .map(|&m| material_draws.get(m).copied().unwrap_or(0))
                    .sum(),
                bytes: chain.map_or(0, |c| c.levels.iter().map(|l| l.len() as u64).sum()),
                slots,
                materials,
                thumb: upload(THUMB_PIXELS, "thumb"),
                preview: upload(PREVIEW_PIXELS, "preview"),
                pixels,
            }
        })
        .collect()
}

/// The last part of a path or URL: FBX and USD name textures by their
/// path.
fn file_name(name: &str) -> String {
    let name = name.trim();
    name.rsplit(['/', '\\'])
        .next()
        .filter(|n| !n.is_empty())
        .unwrap_or(name)
        .to_string()
}

/// The largest level of `chain` whose sides are at most `max` (the
/// smallest level when none is): its width, height and pixels.
fn level_at_most(chain: &MipChain, max: u32) -> Option<(u32, u32, &[u8])> {
    let size = |level: usize| {
        (
            (chain.width >> level).max(1),
            (chain.height >> level).max(1),
        )
    };
    let level = (0..chain.levels.len())
        .find(|&l| {
            let (w, h) = size(l);
            w.max(h) <= max
        })
        .unwrap_or(chain.levels.len().checked_sub(1)?);
    let (w, h) = size(level);
    Some((w, h, chain.levels.get(level)?.as_slice()))
}

/// Draws the list with its top-left corner at `corner`, and the picked
/// texture with its bottom-left corner at `bottom_left`; the list stops
/// above the texture (it scrolls when longer).
pub fn show(
    ctx: &egui::Context,
    corner: Pos2,
    bottom_left: Pos2,
    entries: &[TextureEntry],
    pick: &mut ListPick,
    tv: &mut TextureView,
) {
    let room = bottom_left.y - corner.y;
    let picked = pick.selected.and_then(|i| entries.get(i).map(|e| (i, e)));
    // The picture's side: smaller when the view is short, none when tiny.
    let side = VIEW_SIZE.min(room - MIN_LIST - 8.0 - VIEW_EXTRA);
    let view_height = match picked {
        Some(_) if side >= 64.0 => side + VIEW_EXTRA + 8.0,
        _ => 0.0,
    };
    list::show(
        ctx,
        "textures",
        "TEXTURES",
        corner,
        room - view_height,
        entries.len(),
        ROW,
        pick,
        |ui, rect, i, selected, response| {
            let e = &entries[i];
            if ui.is_rect_visible(rect) {
                paint_row(ui.painter(), rect, e, selected);
            }
            response
        },
    );
    if let Some((i, e)) = picked
        && view_height > 0.0
    {
        view(ctx, bottom_left, side, i, e, tv);
    }
}

/// The picked texture (`index`), at most `side` points wide and tall, with
/// the channel and UV buttons and what it is and what uses it, its
/// bottom-left corner at `at`.
fn view(
    ctx: &egui::Context,
    at: Pos2,
    side: f32,
    index: usize,
    e: &TextureEntry,
    tv: &mut TextureView,
) {
    let look = style::look(ctx);
    egui::Area::new(egui::Id::unique("texture_view"))
        .fade_in(false)
        .pivot(egui::Align2::LEFT_BOTTOM)
        .fixed_pos(at)
        .order(egui::Order::Middle)
        .show(ctx, |ui| {
            egui::Frame::new()
                .fill(look.overlay)
                .corner_radius(CornerRadius::same(8))
                .inner_margin(egui::Margin::same(8))
                .show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 2.0;
                    let size = e.preview.as_ref().map_or(vec2(side, side), |t| {
                        let s = t.size_vec2();
                        s * (side / s.x.max(s.y))
                    });
                    // Never narrower than the buttons.
                    let width = size.x.max(VIEW_SIZE.min(side.max(200.0)));
                    let (rect, _) =
                        ui.allocate_exact_size(vec2(width, size.y), egui::Sense::hover());
                    let rect = Rect::from_min_size(rect.min, size);
                    let uv = Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));
                    // The channel image, once the viewer has made it.
                    let picture = match tv.channel {
                        Channel::Rgba => e.preview.as_ref(),
                        c if tv.picture_for == Some((index, c)) => tv.picture.as_ref(),
                        _ => e.preview.as_ref(),
                    };
                    if tv.channel == Channel::Rgba {
                        checker(ui.painter(), rect);
                    }
                    match picture {
                        Some(t) => {
                            ui.painter().image(t.id(), rect, uv, Color32::WHITE);
                        }
                        None => {
                            checker(ui.painter(), rect);
                            ui.painter().text(
                                rect.center(),
                                egui::Align2::CENTER_CENTER,
                                "Not loaded",
                                FontId::proportional(13.0),
                                look.muted,
                            );
                        }
                    }
                    if tv.uv
                        && tv.uv_for == Some(index)
                        && let Some(t) = &tv.uv_image
                    {
                        ui.painter().image(t.id(), rect, uv, Color32::WHITE);
                    }
                    ui.add_space(6.0);
                    ui.set_max_width(width);
                    buttons(ui, tv);
                    ui.add_space(4.0);
                    ui.add(
                        egui::Label::new(RichText::new(&e.name).strong().color(look.strong))
                            .truncate(),
                    );
                    // One line each (truncated), so the height is known.
                    ui.add(egui::Label::new(RichText::new(summary(e)).color(look.text)).truncate());
                    let used_by = match e.materials.len() {
                        0 => format!("No material uses it · {}", megabytes(e.bytes)),
                        n => format!(
                            "{} · {} · {}",
                            plural(n, "material"),
                            plural(e.draws, "draw"),
                            megabytes(e.bytes)
                        ),
                    };
                    ui.add(egui::Label::new(RichText::new(used_by).color(look.muted)).truncate());
                });
        });
}

/// The channel buttons and the UV toggle.
fn buttons(ui: &mut egui::Ui, tv: &mut TextureView) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 2.0;
        for (c, label, tip) in Channel::ALL {
            if small_toggle(ui, label, tv.channel == c)
                .on_hover_text(tip)
                .clicked()
            {
                tv.channel = c;
            }
        }
        ui.add_space(8.0);
        if small_toggle(ui, "UV", tv.uv)
            .on_hover_text("The UV layout of the parts using this texture")
            .clicked()
        {
            tv.uv = !tv.uv;
        }
    });
}

fn small_toggle(ui: &mut egui::Ui, label: &str, on: bool) -> egui::Response {
    let look = style::look(ui.ctx());
    let text = RichText::new(label)
        .size(11.5)
        .color(if on { look.strong } else { look.muted });
    let fill = if on { look.selection } else { look.hover };
    ui.add(
        egui::Button::new(text)
            .fill(fill)
            .corner_radius(CornerRadius::same(4))
            .min_size(vec2(26.0, 20.0)),
    )
}

/// "5.3 MB", or "48 KB" under a tenth of a megabyte.
pub fn megabytes(bytes: u64) -> String {
    let mb = bytes as f64 / (1024.0 * 1024.0);
    if mb < 0.1 {
        format!("{} KB", (bytes as f64 / 1024.0).ceil() as u64)
    } else if mb >= 10.0 {
        format!("{mb:.0} MB")
    } else {
        format!("{mb:.1} MB")
    }
}

/// Draws the UV layout of `scene`'s parts that use image `image` as white
/// lines on a transparent `width` × `height` RGBA image, each triangle
/// moved into the 0–1 square (repeating textures). Each material uses the
/// UV set (and transform) of its first slot showing the image.
pub fn uv_layout(scene: &Scene, image: usize, width: u32, height: u32) -> Vec<u8> {
    let (w, h) = (width.max(1) as usize, height.max(1) as usize);
    let mut px = vec![0u8; w * h * 4];
    // Each material's reference to the image, if any.
    let refs: Vec<Option<mv_core::TexRef>> = scene
        .materials
        .iter()
        .map(|m| {
            slots(m).into_iter().find_map(|(tex, _)| {
                let t = tex.as_ref()?;
                (scene.textures.get(t.texture)?.image == Some(image)).then_some(*t)
            })
        })
        .collect();
    let mut plot = |x: i64, y: i64| {
        if x >= 0 && y >= 0 && (x as usize) < w && (y as usize) < h {
            let i = (y as usize * w + x as usize) * 4;
            px[i..i + 4].copy_from_slice(&[255, 255, 255, 220]);
        }
    };
    // Lines (Bresenham) between texel positions.
    let mut line = |a: glam::Vec2, b: glam::Vec2| {
        let (mut x0, mut y0) = (a.x.floor() as i64, a.y.floor() as i64);
        let (x1, y1) = (b.x.floor() as i64, b.y.floor() as i64);
        let dx = (x1 - x0).abs();
        let dy = -(y1 - y0).abs();
        let (sx, sy) = (if x0 < x1 { 1 } else { -1 }, if y0 < y1 { 1 } else { -1 });
        let mut err = dx + dy;
        // Long lines are clipped by `plot`; stop runaway ones.
        for _ in 0..(w + h) * 4 {
            plot(x0, y0);
            if x0 == x1 && y0 == y1 {
                break;
            }
            let e2 = 2 * err;
            if e2 >= dy {
                err += dy;
                x0 += sx;
            }
            if e2 <= dx {
                err += dx;
                y0 += sy;
            }
        }
    };
    let scale = glam::Vec2::new(w as f32, h as f32);
    for mesh in &scene.meshes {
        for p in &mesh.primitives {
            let Some(r) = p.material.and_then(|m| refs.get(m).copied().flatten()) else {
                continue;
            };
            let Some(uvs) = p.uv(r.tex_coord) else {
                continue;
            };
            for tri in p.indices.as_chunks::<3>().0 {
                let get = |i: u32| uvs.get(i as usize).map(|&uv| r.apply(uv));
                let (Some(a), Some(b), Some(c)) = (get(tri[0]), get(tri[1]), get(tri[2])) else {
                    continue;
                };
                // Into the 0–1 square by the triangle's centre.
                let shift = ((a + b + c) / 3.0).floor();
                let [a, b, c] = [a, b, c].map(|v| (v - shift) * scale);
                line(a, b);
                line(b, c);
                line(c, a);
            }
        }
    }
    px
}

fn paint_row(painter: &egui::Painter, rect: Rect, e: &TextureEntry, selected: bool) {
    let look = style::look(painter.ctx());
    let thumb = Rect::from_center_size(
        Pos2::new(rect.left() + 6.0 + THUMB / 2.0, rect.center().y),
        vec2(THUMB, THUMB),
    );
    // A checkerboard behind, so transparent texels show.
    checker(painter, thumb);
    if let Some(t) = &e.thumb {
        painter.image(
            t.id(),
            fit(thumb, t.size_vec2()),
            Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
            Color32::WHITE,
        );
    }
    painter.rect_stroke(
        thumb,
        CornerRadius::same(3),
        Stroke::new(1.0, Color32::from_black_alpha(160)),
        StrokeKind::Outside,
    );

    let unused = e.materials.is_empty();
    let left = thumb.right() + 9.0;
    let width = (rect.right() - 7.0 - left).max(10.0);
    let name_color = if unused {
        look.muted
    } else if selected {
        look.strong
    } else {
        look.text
    };
    let line = |text: String, size: f32, color: Color32| {
        let mut job = LayoutJob::simple_singleline(text, FontId::proportional(size), color);
        job.wrap = TextWrapping::truncate_at_width(width);
        painter.layout_job(job)
    };
    let name = line(e.name.clone(), 13.0, name_color);
    // Grey is hard to read on some themes' selection.
    let info_color = if selected { look.text } else { look.muted };
    let info = line(summary(e), 11.5, info_color);
    let top = rect.center().y - (name.size().y + info.size().y) / 2.0;
    let name_height = name.size().y;
    painter.galley(Pos2::new(left, top), name, name_color);
    painter.galley(Pos2::new(left, top + name_height), info, info_color);
}

/// The row's second line: "1024 × 1024 · base colour".
fn summary(e: &TextureEntry) -> String {
    let size = match e.size {
        Some((w, h)) => format!("{w} × {h}"),
        None => "not loaded".to_string(),
    };
    if e.slots.is_empty() {
        format!("{size} · unused")
    } else {
        format!("{size} · {}", e.slots.join(", "))
    }
}

/// `size` scaled to fit inside `area`, centred.
fn fit(area: Rect, size: egui::Vec2) -> Rect {
    let scale = (area.width() / size.x.max(1.0)).min(area.height() / size.y.max(1.0));
    Rect::from_center_size(area.center(), size * scale)
}

fn checker(painter: &egui::Painter, rect: Rect) {
    painter.rect_filled(rect, CornerRadius::ZERO, Color32::from_gray(90));
    // Small cells in thumbnails; about 32 across a large view.
    let cell = (rect.width().max(rect.height()) / 32.0).max(5.0);
    let (cols, rows) = (
        (rect.width() / cell).ceil() as i32,
        (rect.height() / cell).ceil() as i32,
    );
    for y in 0..rows {
        for x in (y % 2..cols).step_by(2) {
            let min = rect.min + vec2(x as f32 * cell, y as f32 * cell);
            let r = Rect::from_min_size(min, vec2(cell, cell)).intersect(rect);
            painter.rect_filled(r, CornerRadius::ZERO, Color32::from_gray(130));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn helmet() -> Scene {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../tests/models/DamagedHelmet/glTF-Binary/DamagedHelmet.glb");
        let options = mv_core::LoadOptions {
            images: mv_core::ImageSelection::None,
            ..Default::default()
        };
        mv_core::load_path(&path, &options).unwrap()
    }

    #[test]
    fn finds_what_each_image_is_for() {
        let scene = helmet();
        let usage = usage(&scene);
        assert_eq!(usage.len(), scene.images.len());
        // Every image is used by the one material, each for its own slot.
        assert!(usage.iter().all(|(_, m)| m == &[0]));
        let mut slots: Vec<&str> = usage.iter().flat_map(|(s, _)| s.clone()).collect();
        slots.sort_unstable();
        assert!(slots.contains(&"base colour") && slots.contains(&"normal"));
    }

    #[test]
    fn draws_the_uv_layout() {
        let scene = helmet();
        let px = uv_layout(&scene, 0, 64, 64);
        assert_eq!(px.len(), 64 * 64 * 4);
        let lit = px.as_chunks::<4>().0.iter().filter(|p| p[3] > 0).count();
        // Lines over a good part of the square, not all of it.
        assert!(lit > 200 && lit < 64 * 64, "{lit}");
        // An image no material uses: nothing.
        assert!(uv_layout(&scene, 99, 8, 8).iter().all(|&b| b == 0));
    }

    #[test]
    fn channels() {
        let px = [10, 20, 30, 40, 50, 60, 70, 80];
        assert_eq!(Channel::Rgba.apply(&px), None);
        assert_eq!(
            Channel::G.apply(&px).unwrap(),
            [20, 20, 20, 255, 60, 60, 60, 255]
        );
        assert_eq!(
            Channel::A.apply(&px).unwrap(),
            [40, 40, 40, 255, 80, 80, 80, 255]
        );
        assert_eq!(
            Channel::Rgb.apply(&px).unwrap(),
            [10, 20, 30, 255, 50, 60, 70, 255]
        );
    }

    #[test]
    fn names_from_paths() {
        assert_eq!(file_name("C:\\art\\wood.png"), "wood.png");
        assert_eq!(file_name("textures/metal.jpg"), "metal.jpg");
        assert_eq!(file_name("plain"), "plain");
    }

    #[test]
    fn picks_mip_levels() {
        let chain = MipChain {
            width: 256,
            height: 128,
            levels: vec![
                vec![0; 256 * 128 * 4],
                vec![0; 128 * 64 * 4],
                vec![0; 64 * 32 * 4],
            ],
        };
        let (w, h, px) = level_at_most(&chain, 64).unwrap();
        assert_eq!((w, h, px.len()), (64, 32, 64 * 32 * 4));
        assert_eq!(level_at_most(&chain, 1000).unwrap().0, 256);
        // Smaller than every level: the smallest.
        assert_eq!(level_at_most(&chain, 8).unwrap().0, 64);
    }

    #[test]
    fn summaries() {
        let e = TextureEntry {
            name: "a".into(),
            size: Some((1024, 512)),
            slots: vec!["base colour", "emissive"],
            materials: vec![0],
            draws: 1,
            bytes: 0,
            thumb: None,
            preview: None,
            pixels: None,
        };
        assert_eq!(summary(&e), "1024 × 512 · base colour, emissive");
        let unused = TextureEntry {
            size: None,
            slots: vec![],
            ..e
        };
        assert_eq!(summary(&unused), "not loaded · unused");
        assert_eq!(megabytes(5 * 1024 * 1024 + 300_000), "5.3 MB");
        assert_eq!(megabytes(85 * 1024 * 1024), "85 MB");
        assert_eq!(megabytes(48 * 1024), "48 KB");
    }
}
