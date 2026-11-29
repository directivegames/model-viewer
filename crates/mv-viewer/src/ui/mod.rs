//! egui overlay: toolbar, details panel, and the overlays on the 3D view
//! (view settings bar, stats, axis gizmo, animation timeline, status
//! messages).

mod gizmo;
mod panel;
pub mod style;
mod timeline;
mod updates;
mod viewbar;
mod widgets;

use egui::{Color32, CornerRadius, RichText};

pub use gizmo::GizmoView;
pub use updates::UpdateView;

use crate::camera::Axis;
use crate::renderer::{FrameStats, Settings};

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
    /// The camera's orientation, for the axis gizmo.
    pub view: GizmoView,
    /// Updates (window mode only).
    pub updates: Option<&'a UpdateView>,
    /// Open the update popup now.
    pub open_updates: bool,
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
    /// Look along an axis, from its positive (`true`) or negative end.
    LookFrom(Axis, bool),
    /// Explorer section buttons (Windows).
    Register,
    Unregister,
    DefaultApps,
    /// Needs administrator rights (registers for all users).
    EnableThumbnails,
    DisableThumbnails,
    /// Finder section button (macOS): make Model Viewer the default app.
    MakeDefault,
    /// Updates (window mode).
    CheckForUpdates,
    InstallUpdate,
    SkipUpdate,
    OpenReleasePage,
    RestartForUpdate,
    SetAutoCheck(bool),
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
    let UiModel {
        model,
        settings,
        show_panel,
        loading,
        error,
        wireframe_supported,
        integration,
        stats,
        anim,
        view,
        updates,
        open_updates,
    } = m;

    toolbar(ui, model, show_panel, updates, open_updates, &mut actions);

    if *show_panel {
        egui::Panel::right("details")
            .resizable(true)
            .default_size(300.0)
            .size_range(250.0..=440.0)
            .frame(
                egui::Frame::new()
                    .fill(style::PANEL)
                    .inner_margin(egui::Margin::symmetric(10, 10)),
            )
            .show(ui, |ui| {
                egui::ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        panel::show(ui, settings, model, integration, &mut actions);
                    });
            });
    }

    // Overlays on the 3D view.
    let view_rect = ui.available_rect_before_wrap();
    // The view bar at the top left, the stats box under it.
    let mut corner = view_rect.min + egui::vec2(12.0, 12.0);
    if model.is_some() {
        let bar = viewbar::show(ui.ctx(), corner, settings, wireframe_supported);
        corner.y = bar.bottom() + 8.0;
    }
    if let Some(stats) = stats {
        stats_overlay(ui.ctx(), corner, stats);
    }
    let timeline = model
        .filter(|m| !m.animations.is_empty())
        .and_then(|model| timeline::show(ui.ctx(), view_rect, model, anim));
    if model.is_some() && settings.gizmo {
        // Bottom right; above the timeline when the timeline reaches under it.
        let right = view_rect.right() - 12.0;
        let bottom = match timeline {
            Some(bar) if bar.right() > right - gizmo::SIZE => bar.top() - 8.0,
            _ => view_rect.bottom() - 12.0,
        };
        gizmo::show(
            ui.ctx(),
            egui::pos2(right, bottom - gizmo::SIZE),
            &view,
            &mut actions,
        );
    }

    // Status in the middle of the view: loading, error or empty state.
    let open_key = if cfg!(target_os = "macos") {
        "Cmd+O"
    } else {
        "Ctrl+O"
    };
    let message = if let Some(name) = loading {
        Some((format!("Loading {name}…"), style::TEXT))
    } else if let Some(err) = error {
        Some((err.to_string(), style::ERROR))
    } else if model.is_none() {
        Some((
            format!("Drop a .glb or .gltf file here, or press {open_key}"),
            style::MUTED,
        ))
    } else {
        None
    };
    if let Some((text, color)) = message {
        egui::Area::new(egui::Id::unique("status"))
            .fade_in(false)
            .pivot(egui::Align2::CENTER_CENTER)
            .fixed_pos(view_rect.center())
            .interactable(false)
            .show(ui.ctx(), |ui| {
                ui.set_max_width(view_rect.width() * 0.8);
                ui.add(egui::Label::new(RichText::new(text).size(17.0).color(color)).wrap());
            });
    }

    actions
}

fn toolbar(
    ui: &mut egui::Ui,
    model: Option<&ModelSummary>,
    show_panel: &mut bool,
    updates: Option<&UpdateView>,
    open_updates: bool,
    actions: &mut Vec<UiAction>,
) {
    egui::Panel::top("toolbar")
        .frame(
            egui::Frame::new()
                .fill(style::PANEL)
                .inner_margin(egui::Margin::symmetric(8, 5))
                .stroke(egui::Stroke::new(1.0, Color32::from_rgb(40, 44, 52))),
        )
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                let open_hint = if cfg!(target_os = "macos") {
                    "Cmd+O"
                } else {
                    "Ctrl+O"
                };
                let open = egui::Button::new(RichText::new("Open…").color(style::STRONG))
                    .fill(style::ACCENT.gamma_multiply(0.8));
                if ui.add(open).on_hover_text(open_hint).clicked() {
                    actions.push(UiAction::Open);
                }
                ui.add_space(4.0);
                ui.add_enabled_ui(model.is_some(), |ui| {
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
                });
                if let Some(model) = model {
                    ui.add_space(8.0);
                    ui.label(
                        RichText::new(&model.file_name)
                            .strong()
                            .color(style::STRONG),
                    );
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.toggle_value(show_panel, "Details")
                        .on_hover_text("Show or hide the details panel");
                    if let Some(u) = updates {
                        ui.add_space(6.0);
                        updates::toolbar(ui, u, open_updates, actions);
                    }
                });
            });
        });
}

fn stats_overlay(ctx: &egui::Context, corner: egui::Pos2, s: &StatsView) {
    egui::Area::new(egui::Id::unique("stats_overlay"))
        .fade_in(false)
        .fixed_pos(corner)
        .interactable(false)
        .show(ctx, |ui| {
            egui::Frame::new()
                .fill(style::OVERLAY)
                .corner_radius(CornerRadius::same(8))
                .inner_margin(egui::Margin::symmetric(10, 7))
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
                                ui.label(RichText::new(k).monospace().color(style::MUTED));
                                ui.label(RichText::new(v).monospace().color(style::STRONG));
                                ui.end_row();
                            }
                        });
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
