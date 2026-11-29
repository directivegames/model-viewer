//! The textures list over the 3D view (T): each image the model's
//! materials use, with a thumbnail, its size and what it is used for.
//! Clicking one, or moving to it with Up / Down, shows it large beside the
//! at the bottom left of the view and highlights the parts whose materials
//! use it (drawn by the renderer).

use egui::text::{LayoutJob, TextWrapping};
use egui::{Color32, CornerRadius, FontId, Pos2, Rect, Stroke, StrokeKind, vec2};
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
/// What the view adds around the picture: margins and three lines of text.
const VIEW_EXTRA: f32 = 84.0;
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
    /// Small and larger previews, uploaded to egui.
    pub thumb: Option<egui::TextureHandle>,
    pub preview: Option<egui::TextureHandle>,
}

/// What each of `scene`'s images is used for: per image, its slots and
/// the materials using it, in material order.
pub fn usage(scene: &Scene) -> Vec<(Vec<&'static str>, Vec<usize>)> {
    let mut usage = vec![(Vec::new(), Vec::new()); scene.images.len()];
    for (mi, m) in scene.materials.iter().enumerate() {
        let slots = [
            (&m.base_color_texture, "base colour"),
            (&m.metallic_roughness_texture, "metallic-roughness"),
            (&m.normal_texture, "normal"),
            (&m.occlusion_texture, "occlusion"),
            (&m.emissive_texture, "emissive"),
        ];
        for (tex, slot) in slots {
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
                .and_then(|img| img.name.clone())
                .filter(|n| !n.trim().is_empty())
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
            TextureEntry {
                name,
                size: chain.map(|c| (c.width, c.height)),
                draws: materials
                    .iter()
                    .map(|&m| material_draws.get(m).copied().unwrap_or(0))
                    .sum(),
                slots,
                materials,
                thumb: upload(THUMB_PIXELS, "thumb"),
                preview: upload(PREVIEW_PIXELS, "preview"),
            }
        })
        .collect()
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
) {
    let room = bottom_left.y - corner.y;
    let picked = pick.selected.and_then(|i| entries.get(i));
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
    if let Some(e) = picked
        && view_height > 0.0
    {
        view(ctx, bottom_left, side, e);
    }
}

/// The picked texture, at most `side` points wide and tall, with what it
/// is and what uses it, its bottom-left corner at `at`.
fn view(ctx: &egui::Context, at: Pos2, side: f32, e: &TextureEntry) {
    egui::Area::new(egui::Id::unique("texture_view"))
        .fade_in(false)
        .pivot(egui::Align2::LEFT_BOTTOM)
        .fixed_pos(at)
        .order(egui::Order::Middle)
        .interactable(false)
        .show(ctx, |ui| {
            egui::Frame::new()
                .fill(style::OVERLAY)
                .corner_radius(CornerRadius::same(8))
                .inner_margin(egui::Margin::same(8))
                .show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 2.0;
                    let size = e.preview.as_ref().map_or(vec2(side, side), |t| {
                        let s = t.size_vec2();
                        s * (side / s.x.max(s.y))
                    });
                    let (rect, _) = ui.allocate_exact_size(size, egui::Sense::hover());
                    checker(ui.painter(), rect);
                    match &e.preview {
                        Some(t) => {
                            ui.painter().image(
                                t.id(),
                                rect,
                                Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                                Color32::WHITE,
                            );
                        }
                        None => {
                            ui.painter().text(
                                rect.center(),
                                egui::Align2::CENTER_CENTER,
                                "Not loaded",
                                FontId::proportional(13.0),
                                style::MUTED,
                            );
                        }
                    }
                    ui.add_space(6.0);
                    ui.set_max_width(size.x);
                    ui.add(
                        egui::Label::new(
                            egui::RichText::new(&e.name).strong().color(style::STRONG),
                        )
                        .truncate(),
                    );
                    // One line each (truncated), so the height is known.
                    ui.add(
                        egui::Label::new(egui::RichText::new(summary(e)).color(style::TEXT))
                            .truncate(),
                    );
                    let used_by = match e.materials.len() {
                        0 => "No material uses it".to_string(),
                        n => format!("{} · {}", plural(n, "material"), plural(e.draws, "draw")),
                    };
                    ui.add(
                        egui::Label::new(egui::RichText::new(used_by).color(style::MUTED))
                            .truncate(),
                    );
                });
        });
}

fn paint_row(painter: &egui::Painter, rect: Rect, e: &TextureEntry, selected: bool) {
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
        style::MUTED
    } else if selected {
        style::STRONG
    } else {
        style::TEXT
    };
    let line = |text: String, size: f32, color: Color32| {
        let mut job = LayoutJob::simple_singleline(text, FontId::proportional(size), color);
        job.wrap = TextWrapping::truncate_at_width(width);
        painter.layout_job(job)
    };
    let name = line(e.name.clone(), 13.0, name_color);
    let info = line(summary(e), 11.5, style::MUTED);
    let top = rect.center().y - (name.size().y + info.size().y) / 2.0;
    let name_height = name.size().y;
    painter.galley(Pos2::new(left, top), name, name_color);
    painter.galley(Pos2::new(left, top + name_height), info, style::MUTED);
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

    #[test]
    fn finds_what_each_image_is_for() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../tests/models/DamagedHelmet/glTF-Binary/DamagedHelmet.glb");
        let options = mv_core::LoadOptions {
            images: mv_core::ImageSelection::None,
            ..Default::default()
        };
        let scene = mv_core::load_path(&path, &options).unwrap();
        let usage = usage(&scene);
        assert_eq!(usage.len(), scene.images.len());
        // Every image is used by the one material, each for its own slot.
        assert!(usage.iter().all(|(_, m)| m == &[0]));
        let mut slots: Vec<&str> = usage.iter().flat_map(|(s, _)| s.clone()).collect();
        slots.sort_unstable();
        assert!(slots.contains(&"base colour") && slots.contains(&"normal"));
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
            thumb: None,
            preview: None,
        };
        assert_eq!(summary(&e), "1024 × 512 · base colour, emissive");
        let unused = TextureEntry {
            size: None,
            slots: vec![],
            ..e
        };
        assert_eq!(summary(&unused), "not loaded · unused");
    }
}
