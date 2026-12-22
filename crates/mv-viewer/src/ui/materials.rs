//! The materials list over the 3D view (M): each material with a swatch of
//! its base colour and how many draws use it. Clicking one, or moving to it
//! with Up / Down, highlights the parts that use it (drawn by the
//! renderer).

use egui::text::{LayoutJob, TextWrapping};
use egui::{Color32, FontId, Pos2, Rect, Stroke};
use mv_core::{AlphaMode, Scene};

use super::list::{self, ListPick, plural};
use super::style;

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
    pick: &mut ListPick,
) {
    list::show(
        ctx,
        "materials",
        "MATERIALS",
        corner,
        max_height,
        entries.len(),
        ROW,
        pick,
        |ui, rect, i, selected, response| {
            let e = &entries[i];
            if ui.is_rect_visible(rect) {
                paint_row(ui.painter(), rect, e, selected);
            }
            response.on_hover_text(details(e))
        },
    );
}

fn paint_row(painter: &egui::Painter, rect: Rect, e: &MaterialEntry, selected: bool) {
    let look = style::look(painter.ctx());
    let swatch = Pos2::new(rect.left() + 13.0, rect.center().y);
    painter.circle(
        swatch,
        6.0,
        e.color,
        Stroke::new(1.0, Color32::from_black_alpha(160)),
    );
    // Grey is hard to read on some themes' selection.
    let info_color = if selected { look.text } else { look.muted };
    let (count, count_color) = if e.draws == 0 {
        ("unused".to_string(), info_color.gamma_multiply(0.7))
    } else {
        (plural(e.draws, "draw"), info_color)
    };
    let count = painter.layout_no_wrap(count, FontId::proportional(11.5), count_color);
    let right = rect.right() - 7.0;
    let name_left = swatch.x + 14.0;
    let name_width = (right - count.size().x - 8.0 - name_left).max(10.0);
    let text_color = if e.draws == 0 {
        look.muted
    } else if selected {
        look.strong
    } else {
        look.text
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

#[cfg(test)]
mod tests {
    use super::*;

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
}
