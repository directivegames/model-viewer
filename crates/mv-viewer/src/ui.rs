//! egui overlay: toolbar, model info and view settings.

use egui::{Color32, RichText};

use crate::renderer::{FrameStats, Settings, Shading};

/// What the UI shows about the current model.
#[derive(Default)]
pub struct ModelSummary {
    pub file_name: String,
    pub info: mv_core::ModelInfo,
    pub size: glam::Vec3,
    pub warnings: Vec<String>,
    pub load_ms: f64,
    /// Animation names and durations in seconds.
    pub animations: Vec<(String, f32)>,
}

pub struct UiModel<'a> {
    pub model: Option<&'a ModelSummary>,
    pub settings: &'a mut Settings,
    pub show_panel: &'a mut bool,
    pub loading: Option<&'a str>,
    pub error: Option<&'a str>,
    pub wireframe_supported: bool,
    pub integration: Option<&'a Integration>,
    /// The stats overlay, when it is on and a model is shown.
    pub stats: Option<&'a StatsView>,
    pub anim: &'a mut crate::viewer::AnimState,
}

/// What the stats overlay shows.
pub struct StatsView {
    /// Frames per second and frame time in ms; `None` while idle.
    pub rate: Option<(f32, f32)>,
    pub frame: FrameStats,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UiAction {
    Open,
    Frame,
    Reset,
    /// Explorer section buttons (Windows).
    Register,
    Unregister,
    DefaultApps,
    /// Needs administrator rights (registers for all users).
    EnableThumbnails,
    DisableThumbnails,
    /// Finder section button (macOS): make Model Viewer the default app.
    MakeDefault,
}

/// The panel's Explorer section (Windows: file association and thumbnail
/// handler) or Finder section (macOS: default app; `registered` and
/// `thumbnails` are unused there).
pub struct Integration {
    pub status: String,
    pub registered: bool,
    /// Explorer thumbnails are registered (for all users).
    pub thumbnails: bool,
    /// Waiting for an administrator step (Windows) or the default-app change
    /// (macOS).
    pub busy: bool,
    /// Another app is the default for .glb or .gltf.
    pub default_elsewhere: bool,
    pub notes: Vec<String>,
    /// Result of the last button press.
    pub message: Option<String>,
}

pub fn draw(ui: &mut egui::Ui, m: UiModel) -> Vec<UiAction> {
    let mut actions = Vec::new();

    egui::Panel::top("toolbar").show(ui, |ui| {
        ui.horizontal(|ui| {
            if ui.button("Open…").on_hover_text("Ctrl+O").clicked() {
                actions.push(UiAction::Open);
            }
            ui.separator();
            if ui
                .button("Frame")
                .on_hover_text("F or double-click")
                .clicked()
            {
                actions.push(UiAction::Frame);
            }
            if ui.button("Reset view").on_hover_text("R").clicked() {
                actions.push(UiAction::Reset);
            }
            ui.separator();
            if let Some(model) = m.model {
                ui.label(RichText::new(&model.file_name).strong());
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.toggle_value(m.show_panel, "Details");
                ui.toggle_value(&mut m.settings.stats, "Stats")
                    .on_hover_text("S: frame rate, triangles, vertices, draw calls");
            });
        });
    });

    if *m.show_panel {
        egui::Panel::right("details")
            .resizable(true)
            .default_size(270.0)
            .size_range(220.0..=420.0)
            .show(ui, |ui| {
                egui::ScrollArea::vertical().show(ui, |ui| {
                    view_section(ui, m.settings, m.wireframe_supported);
                    ui.add_space(8.0);
                    if let Some(model) = m.model {
                        if !model.animations.is_empty() {
                            animation_section(ui, model, m.anim);
                            ui.add_space(8.0);
                        }
                        model_section(ui, model);
                    }
                    if let Some(integration) = m.integration {
                        ui.add_space(8.0);
                        integration_section(ui, integration, &mut actions);
                    }
                    ui.add_space(8.0);
                    controls_section(ui);
                });
            });
    }

    if let Some(stats) = m.stats {
        let corner = ui.available_rect_before_wrap().min + egui::vec2(10.0, 10.0);
        stats_overlay(ui.ctx(), corner, stats);
    }

    // Status in the middle of the viewport: loading, error or empty state.
    let message = if let Some(name) = m.loading {
        Some((format!("Loading {name}…"), Color32::LIGHT_GRAY))
    } else if let Some(err) = m.error {
        Some((err.to_string(), Color32::from_rgb(255, 120, 110)))
    } else if m.model.is_none() {
        Some((
            "Drop a .glb or .gltf file here, or press Ctrl+O".to_string(),
            Color32::GRAY,
        ))
    } else {
        None
    };
    if let Some((text, color)) = message {
        egui::Area::new(egui::Id::unique("status"))
            .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
            .interactable(false)
            .show(ui.ctx(), |ui| {
                ui.label(RichText::new(text).size(18.0).color(color));
            });
    }

    actions
}

fn stats_overlay(ctx: &egui::Context, corner: egui::Pos2, s: &StatsView) {
    egui::Area::new(egui::Id::unique("stats_overlay"))
        .fixed_pos(corner)
        .interactable(false)
        .show(ctx, |ui| {
            egui::Frame::new()
                .fill(Color32::from_black_alpha(150))
                .corner_radius(4.0)
                .inner_margin(egui::Margin::symmetric(8, 6))
                .show(ui, |ui| {
                    // Fixed widths: text that changes size every frame would
                    // make egui re-layout and repaint the overlay forever.
                    let rate = match s.rate {
                        Some((fps, ms)) => format!("{fps:>4.0} fps {ms:>5.1} ms"),
                        None => format!("{:<17}", "idle"),
                    };
                    let rows = [
                        ("FPS", rate),
                        ("Triangles", thousands(s.frame.triangles as usize)),
                        ("Vertices", thousands(s.frame.vertices as usize)),
                        ("Draw calls", s.frame.draw_calls.to_string()),
                    ];
                    egui::Grid::new("stats_rows")
                        .num_columns(2)
                        .spacing([12.0, 2.0])
                        .show(ui, |ui| {
                            for (k, v) in rows {
                                ui.label(RichText::new(k).monospace().color(Color32::GRAY));
                                ui.label(RichText::new(v).monospace().color(Color32::WHITE));
                                ui.end_row();
                            }
                        });
                });
        });
}

fn view_section(ui: &mut egui::Ui, s: &mut Settings, wireframe_supported: bool) {
    ui.heading("View");
    ui.horizontal(|ui| {
        ui.selectable_value(&mut s.shading, Shading::Shaded, "Shaded")
            .on_hover_text("1");
        ui.selectable_value(&mut s.shading, Shading::BaseColor, "Base colour")
            .on_hover_text("2");
        ui.selectable_value(&mut s.shading, Shading::Normals, "Normals")
            .on_hover_text("3");
    });
    ui.add_enabled(
        s.shading == Shading::Shaded,
        egui::Checkbox::new(&mut s.lighting, "Lighting (L)"),
    );
    ui.add_enabled(
        wireframe_supported,
        egui::Checkbox::new(&mut s.wireframe, "Wireframe (W)"),
    )
    .on_disabled_hover_text("This GPU does not support line rendering");
    ui.checkbox(&mut s.grid, "Grid (G)");
    ui.checkbox(&mut s.stats, "Stats (S)");
    ui.horizontal(|ui| {
        ui.label("Background");
        ui.color_edit_button_rgb(&mut s.background);
    });
}

fn animation_section(ui: &mut egui::Ui, model: &ModelSummary, a: &mut crate::viewer::AnimState) {
    ui.heading("Animation");
    let label = |i: Option<usize>| match i {
        Some(i) => model.animations[i].0.clone(),
        None => "Rest pose".to_string(),
    };
    let before = a.current;
    egui::ComboBox::from_id_salt("animation")
        .selected_text(label(a.current))
        .width(ui.available_width() - 8.0)
        .show_ui(ui, |ui| {
            ui.selectable_value(&mut a.current, None, label(None));
            for i in 0..model.animations.len() {
                ui.selectable_value(&mut a.current, Some(i), label(Some(i)));
            }
        });
    if a.current != before {
        a.time = 0.0;
        a.dirty = true;
        a.playing = a.current.is_some();
    }
    let Some(current) = a.current else { return };
    let duration = model.animations[current].1.max(0.0);
    ui.horizontal(|ui| {
        let text = if a.playing { "Pause" } else { "Play" };
        if ui.button(text).on_hover_text("Space").clicked() {
            a.playing = !a.playing;
        }
        ui.label(format!("{:.2} / {:.2} s", a.time, duration));
    });
    let full = ui.available_width();
    ui.spacing_mut().slider_width = full - 8.0;
    if ui
        .add(egui::Slider::new(&mut a.time, 0.0..=duration.max(0.001)).show_value(false))
        .changed()
    {
        a.dirty = true;
    }
    // Room for the value box and the label.
    ui.spacing_mut().slider_width = (full - 110.0).max(60.0);
    ui.add(
        egui::Slider::new(&mut a.speed, 0.1..=4.0)
            .logarithmic(true)
            .text("speed")
            .fixed_decimals(2),
    );
}

fn model_section(ui: &mut egui::Ui, model: &ModelSummary) {
    let i = &model.info;
    ui.heading("Model");
    egui::Grid::new("model_info")
        .num_columns(2)
        .spacing([12.0, 4.0])
        .show(ui, |ui| {
            let mut row = |k: &str, v: String| {
                ui.label(k);
                ui.add(egui::Label::new(v).wrap());
                ui.end_row();
            };
            row("Triangles", thousands(i.triangles));
            row("Vertices", thousands(i.vertices));
            row(
                "Meshes",
                format!("{} ({} primitives)", i.meshes, i.primitives),
            );
            row("Nodes", i.nodes.to_string());
            row("Materials", i.materials.to_string());
            row("Textures", format!("{} ({} images)", i.textures, i.images));
            if i.animations > 0 || i.skins > 0 {
                row(
                    "Animation",
                    format!("{} animations, {} skins", i.animations, i.skins),
                );
            }
            row(
                "Size",
                format!(
                    "{} × {} × {}",
                    short(model.size.x),
                    short(model.size.y),
                    short(model.size.z)
                ),
            );
            row("Load time", format!("{:.0} ms", model.load_ms));
            if let Some(g) = &i.generator {
                row("Generator", g.clone());
            }
        });
    if !i.extensions_used.is_empty() {
        ui.add_space(4.0);
        ui.label(RichText::new("Extensions").strong());
        for e in &i.extensions_used {
            let required = i.extensions_required.contains(e);
            ui.label(if required {
                format!("{e} (required)")
            } else {
                e.clone()
            });
            // How the viewer handles it, when not fully.
            let note = match mv_core::extensions::support(e) {
                mv_core::extensions::Support::Unknown => Some("not supported"),
                _ => mv_core::extensions::note(e),
            };
            if let Some(note) = note {
                ui.label(
                    RichText::new(format!("   {note}"))
                        .small()
                        .color(Color32::GRAY),
                );
            }
        }
    }
    if !model.warnings.is_empty() {
        ui.add_space(4.0);
        ui.label(
            RichText::new(format!("Warnings ({})", model.warnings.len()))
                .strong()
                .color(Color32::from_rgb(240, 190, 90)),
        );
        for w in &model.warnings {
            ui.add(egui::Label::new(w).wrap());
        }
    }
}

fn integration_section(ui: &mut egui::Ui, i: &Integration, actions: &mut Vec<UiAction>) {
    if cfg!(target_os = "macos") {
        return finder_section(ui, i, actions);
    }
    ui.heading("Explorer");
    ui.add(egui::Label::new(&i.status).wrap());
    if let Some(message) = &i.message {
        ui.add(egui::Label::new(RichText::new(message).color(Color32::LIGHT_BLUE)).wrap());
    }
    ui.add(
        egui::Label::new(if i.thumbnails {
            "Explorer thumbnails are on."
        } else {
            "Explorer thumbnails are off."
        })
        .wrap(),
    );
    for note in &i.notes {
        ui.add(egui::Label::new(RichText::new(note).color(Color32::from_rgb(240, 190, 90))).wrap());
    }
    ui.add_enabled_ui(!i.busy, |ui| ui.horizontal_wrapped(|ui| {
        let label = if i.registered {
            "Register again"
        } else {
            "Register"
        };
        if ui
            .button(label)
            .on_hover_text(
                "Open .glb and .gltf files with Model Viewer and show their \
                 thumbnails in Explorer (current user only)",
            )
            .clicked()
        {
            actions.push(UiAction::Register);
        }
        if i.registered && ui.button("Unregister").clicked() {
            actions.push(UiAction::Unregister);
        }
        let (label, hover, action) = if i.thumbnails {
            (
                "Turn off thumbnails…",
                "Unregister the Explorer thumbnail handler for all users (asks for administrator rights)",
                UiAction::DisableThumbnails,
            )
        } else {
            (
                "Turn on thumbnails…",
                "Register the Explorer thumbnail handler for all users (asks for administrator rights)",
                UiAction::EnableThumbnails,
            )
        };
        if ui.button(label).on_hover_text(hover).clicked() {
            actions.push(action);
        }
        if i.default_elsewhere
            && ui
                .button("Default apps…")
                .on_hover_text("Open Settings to make Model Viewer the default app")
                .clicked()
        {
            actions.push(UiAction::DefaultApps);
        }
    }));
}

/// macOS: which app Finder opens glTF files with, and a button to make it
/// Model Viewer.
fn finder_section(ui: &mut egui::Ui, i: &Integration, actions: &mut Vec<UiAction>) {
    ui.heading("Finder");
    ui.add(egui::Label::new(&i.status).wrap());
    if let Some(message) = &i.message {
        ui.add(egui::Label::new(RichText::new(message).color(Color32::LIGHT_BLUE)).wrap());
    }
    for note in &i.notes {
        ui.add(egui::Label::new(RichText::new(note).color(Color32::from_rgb(240, 190, 90))).wrap());
    }
    if i.default_elsewhere {
        ui.add_enabled_ui(!i.busy, |ui| {
            if ui
                .button("Make Model Viewer the default")
                .on_hover_text(
                    "Open .glb and .gltf files with Model Viewer when you double-click them \
                     in Finder (macOS may ask you to confirm)",
                )
                .clicked()
            {
                actions.push(UiAction::MakeDefault);
            }
        });
    }
}

fn controls_section(ui: &mut egui::Ui) {
    ui.collapsing("Controls", |ui| {
        egui::Grid::new("controls").num_columns(2).show(ui, |ui| {
            for (k, v) in [
                ("Left drag", "Orbit"),
                ("Right / middle drag", "Pan"),
                ("Shift / Alt + drag", "Pan"),
                ("Wheel, pinch", "Zoom to cursor"),
                ("Double-click, F", "Frame model"),
                ("R", "Reset view"),
                ("1 / 2 / 3", "Shaded / base colour / normals"),
                ("W, G, L", "Wireframe, grid, lighting"),
                ("S", "Stats overlay"),
                ("Space", "Play / pause animation"),
                (
                    if cfg!(target_os = "macos") {
                        "Cmd+O"
                    } else {
                        "Ctrl+O"
                    },
                    "Open file",
                ),
            ] {
                ui.label(k);
                ui.label(v);
                ui.end_row();
            }
        });
    });
}

fn thousands(n: usize) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

fn short(v: f32) -> String {
    if v == 0.0 {
        "0".into()
    } else if v.abs() >= 100.0 {
        format!("{v:.0}")
    } else if v.abs() >= 1.0 {
        format!("{v:.2}")
    } else {
        format!("{v:.3}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_thousands() {
        assert_eq!(thousands(0), "0");
        assert_eq!(thousands(999), "999");
        assert_eq!(thousands(1000), "1,000");
        assert_eq!(thousands(1234567), "1,234,567");
    }
}
