//! The materials list over the 3D view (M): each material with a swatch of
//! its base colour and how many draws use it. Clicking one, or moving to it
//! with Up / Down, highlights the parts that use it (drawn by the
//! renderer).

use egui::text::{LayoutJob, TextWrapping};
use egui::{Color32, CornerRadius, FontId, Pos2, Rect, RichText, Sense, Stroke, vec2};
use mv_core::{AlphaMode, Scene};

use super::style;

const WIDTH: f32 = 240.0;
const ROW: f32 = 22.0;

/// One material in the list. Its position in the list is its index in the
/// renderer: the scene's materials, then the default material (listed only
/// when a primitive has no material).
#[derive(Debug, Clone, PartialEq)]
pub struct MaterialEntry {
    pub name: String,
    /// Base colour factor (sRGB, opaque) for the swatch.
    pub color: Color32,
    /// Draw calls (instance primitives) using it, and their triangles.
    pub draws: usize,
    pub triangles: u64,
    pub alpha: AlphaMode,
    pub textured: bool,
}

/// The material picked in the list (clicked, or with Up / Down).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct MaterialPick {
    pub selected: Option<usize>,
    /// Scroll the list to the selection (it moved by key).
    pub scroll: bool,
}

impl MaterialPick {
    /// Moves the selection `delta` rows in a list of `count`, stopping at
    /// the ends; with nothing selected, Down picks the first and Up the
    /// last.
    pub fn step(&mut self, count: usize, delta: i32) {
        if count == 0 {
            return;
        }
        let last = count as i64 - 1;
        self.selected = Some(match self.selected {
            None if delta > 0 => 0,
            None => last as usize,
            Some(i) => (i as i64 + i64::from(delta)).clamp(0, last) as usize,
        });
        self.scroll = true;
    }
}

/// The list entries for `scene`. `texture_color` gives the average colour
/// (linear RGB) of a texture, by index, when known: textured swatches show
/// it times the base colour factor.
pub fn entries(
    scene: &Scene,
    texture_color: &dyn Fn(usize) -> Option<[f32; 3]>,
) -> Vec<MaterialEntry> {
    let n = scene.materials.len();
    let mut draws = vec![0usize; n + 1];
    let mut triangles = vec![0u64; n + 1];
    for inst in &scene.instances {
        let Some(mesh) = scene.meshes.get(inst.mesh) else {
            continue;
        };
        for p in &mesh.primitives {
            let m = p.material.filter(|&m| m < n).unwrap_or(n);
            draws[m] += 1;
            triangles[m] += (p.indices.len() / 3) as u64;
        }
    }
    let entry = |i: usize, m: &mv_core::Material, name: String| {
        let [mut r, mut g, mut b, _] = m.base_color.to_array();
        if let Some([tr, tg, tb]) = m
            .base_color_texture
            .as_ref()
            .and_then(|t| texture_color(t.texture))
        {
            (r, g, b) = (r * tr, g * tg, b * tb);
        }
        MaterialEntry {
            name,
            color: egui::Rgba::from_rgb(r, g, b).into(),
            draws: draws[i],
            triangles: triangles[i],
            alpha: m.alpha_mode,
            textured: m.base_color_texture.is_some(),
        }
    };
    let mut list: Vec<MaterialEntry> = scene
        .materials
        .iter()
        .enumerate()
        .map(|(i, m)| {
            let name = m.name.clone().filter(|s| !s.trim().is_empty());
            entry(i, m, name.unwrap_or_else(|| format!("Material {i}")))
        })
        .collect();
    if draws[n] > 0 {
        list.push(entry(
            n,
            &mv_core::DEFAULT_MATERIAL,
            "(no material)".to_string(),
        ));
    }
    list
}

/// Draws the list with its top-left corner at `corner`, at most
/// `max_height` tall (it scrolls when longer).
pub fn show(
    ctx: &egui::Context,
    corner: Pos2,
    max_height: f32,
    entries: &[MaterialEntry],
    pick: &mut MaterialPick,
) {
    egui::Area::new(egui::Id::unique("materials"))
        .fade_in(false)
        .fixed_pos(corner)
        .order(egui::Order::Middle)
        .show(ctx, |ui| {
            // The area offers last frame's size; room for every row.
            ui.set_max_height(max_height);
            egui::Frame::new()
                .fill(style::OVERLAY)
                .corner_radius(CornerRadius::same(8))
                .inner_margin(egui::Margin::symmetric(6, 7))
                .show(ui, |ui| {
                    ui.set_width(WIDTH);
                    ui.spacing_mut().item_spacing.y = 4.0;
                    ui.horizontal(|ui| {
                        ui.add_space(4.0);
                        ui.label(
                            RichText::new("MATERIALS")
                                .size(11.5)
                                .strong()
                                .color(style::MUTED),
                        );
                        ui.label(
                            RichText::new(entries.len().to_string())
                                .size(11.5)
                                .color(style::MUTED),
                        );
                    });
                    // Header and margins take about 40 points.
                    let rows_height = (max_height - 40.0).max(ROW * 3.0);
                    ui.spacing_mut().item_spacing.y = 0.0;
                    egui::ScrollArea::vertical()
                        .max_height(rows_height)
                        .auto_shrink([false, true])
                        .show(ui, |ui| {
                            for (i, e) in entries.iter().enumerate() {
                                let selected = pick.selected == Some(i);
                                let r = row(ui, e, selected);
                                if selected && pick.scroll {
                                    r.scroll_to_me(None);
                                }
                                if r.clicked() {
                                    pick.selected = (!selected).then_some(i);
                                }
                            }
                            pick.scroll = false;
                        });
                });
        });
}

fn row(ui: &mut egui::Ui, e: &MaterialEntry, selected: bool) -> egui::Response {
    let width = ui.available_width();
    let (rect, response) = ui.allocate_exact_size(vec2(width, ROW), Sense::click());
    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        let fill = if selected {
            style::ACCENT.gamma_multiply(0.55)
        } else if response.hovered() {
            Color32::from_white_alpha(14)
        } else {
            Color32::TRANSPARENT
        };
        painter.rect_filled(rect, CornerRadius::same(5), fill);

        let swatch = Rect::from_center_size(
            Pos2::new(rect.left() + 13.0, rect.center().y),
            vec2(12.0, 12.0),
        );
        painter.circle(
            swatch.center(),
            6.0,
            e.color,
            Stroke::new(1.0, Color32::from_black_alpha(160)),
        );

        let (count, count_color) = if e.draws == 0 {
            ("unused".to_string(), style::MUTED.gamma_multiply(0.7))
        } else {
            (plural(e.draws, "draw"), style::MUTED)
        };
        let count = painter.layout_no_wrap(count, FontId::proportional(11.5), count_color);
        let right = rect.right() - 7.0;
        let name_left = swatch.right() + 8.0;
        let name_width = (right - count.size().x - 8.0 - name_left).max(10.0);
        let text_color = if e.draws == 0 {
            style::MUTED
        } else if selected {
            style::STRONG
        } else {
            style::TEXT
        };
        let mut job =
            LayoutJob::simple_singleline(e.name.clone(), FontId::proportional(13.0), text_color);
        job.wrap = TextWrapping::truncate_at_width(name_width);
        let name = painter.layout_job(job);
        painter.galley(
            Pos2::new(name_left, rect.center().y - name.size().y / 2.0),
            name,
            text_color,
        );
        painter.galley(
            Pos2::new(
                right - count.size().x,
                rect.center().y - count.size().y / 2.0,
            ),
            count,
            count_color,
        );
    }
    response.on_hover_text(details(e))
}

/// The tooltip: the full name and what the material is like.
fn details(e: &MaterialEntry) -> String {
    let alpha = match e.alpha {
        AlphaMode::Opaque => "opaque",
        AlphaMode::Mask => "alpha mask",
        AlphaMode::Blend => "alpha blend",
    };
    let texture = if e.textured {
        ", base colour texture"
    } else {
        ""
    };
    format!(
        "{}\n{} · {}\n{alpha}{texture}\nClick to highlight it (Up / Down: the next one)",
        e.name,
        plural(e.draws, "draw"),
        plural(e.triangles as usize, "triangle"),
    )
}

fn plural(n: usize, what: &str) -> String {
    let n_text = super::thousands(n);
    if n == 1 {
        format!("{n_text} {what}")
    } else {
        format!("{n_text} {what}s")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arrow_keys_step_and_stop_at_the_ends() {
        let mut p = MaterialPick::default();
        p.step(3, 1);
        assert_eq!(p.selected, Some(0));
        assert!(p.scroll);
        p.step(3, 1);
        p.step(3, 1);
        p.step(3, 1);
        assert_eq!(p.selected, Some(2));
        p.step(3, -5);
        assert_eq!(p.selected, Some(0));
        let mut p = MaterialPick::default();
        p.step(3, -1);
        assert_eq!(p.selected, Some(2));
        let mut p = MaterialPick::default();
        p.step(0, 1);
        assert_eq!(p.selected, None);
    }

    #[test]
    fn lists_materials_with_their_draws() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../tests/models/AlphaBlendModeTest/glTF-Binary/AlphaBlendModeTest.glb");
        let options = mv_core::LoadOptions {
            images: mv_core::ImageSelection::None,
            ..Default::default()
        };
        let scene = mv_core::load_path(&path, &options).unwrap();
        let list = entries(&scene, &|_| None);
        assert_eq!(list.len(), scene.materials.len());
        let draws: usize = list.iter().map(|e| e.draws).sum();
        let primitives: usize = scene
            .instances
            .iter()
            .map(|i| scene.meshes[i.mesh].primitives.len())
            .sum();
        assert_eq!(draws, primitives);
        assert!(list.iter().any(|e| e.alpha == AlphaMode::Blend));
        assert!(list.iter().any(|e| e.alpha == AlphaMode::Mask));
    }

    #[test]
    fn plurals() {
        assert_eq!(plural(1, "draw"), "1 draw");
        assert_eq!(plural(1200, "triangle"), "1,200 triangles");
    }
}
