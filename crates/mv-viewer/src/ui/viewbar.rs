//! The view settings bar at the top left of the 3D view: lighting, shadows,
//! wireframe, grid, fly mode, materials, textures, draw calls, skeleton and vsync
//! (not in the web version, where the browser paces frames), each with
//! its hotkey, and the environment and background colour.

use egui::{CornerRadius, Pos2, Rect};

use super::widgets::{key_button_width, key_state, key_toggle};
use super::{UiAction, style};
use crate::renderer::{DebugView, Settings, Shading, SkeletonMode};

/// What the Bones toggle can do for the current model.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Bones {
    /// No skin: nothing to show.
    Unavailable,
    Available,
    /// An animation-only file: always on.
    Forced,
}

/// The environment around the model, for its picker.
#[derive(Debug, Clone, Copy)]
pub struct Env<'a> {
    /// The loaded image's name (`None`: the built-in studio).
    pub name: Option<&'a str>,
    /// An image is being prepared.
    pub loading: bool,
}

/// Whether the model has materials and textures to list.
#[derive(Debug, Clone, Copy)]
pub struct Lists {
    /// The model has triangles (lighting, shadows and the wireframe act on
    /// them; Gaussian splats are drawn as captured).
    pub meshes: bool,
    pub materials: bool,
    pub textures: bool,
    /// The file's lights light the model (they cast no shadows).
    pub file_lights: bool,
}

/// Draws the bar with its top-left corner at `corner`, at most
/// `max_width` wide (it wraps onto more rows when narrower); returns where
/// it is.
#[allow(clippy::too_many_arguments)]
pub fn show(
    ctx: &egui::Context,
    corner: Pos2,
    max_width: f32,
    env: Env,
    actions: &mut Vec<UiAction>,
    s: &mut Settings,
    bones: Bones,
    lists: Lists,
) -> Rect {
    let look = style::look(ctx);
    egui::Area::new(egui::Id::unique("view_bar"))
        .fade_in(false)
        .fixed_pos(corner)
        .order(egui::Order::Middle)
        .show(ctx, |ui| {
            egui::Frame::new()
                .fill(look.overlay)
                .corner_radius(CornerRadius::same(9))
                .inner_margin(egui::Margin::same(4))
                .show(ui, |ui| {
                    ui.set_max_width(max_width - 8.0);
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = egui::vec2(2.0, 4.0);
                        let shaded =
                            s.shading == Shading::Shaded && s.debug != DebugView::DrawCalls;
                        const SPLATS: &str = "Splats are drawn as captured, without lighting";
                        let meshes = lists.meshes;
                        wrap_for(ui, "Lighting", "L");
                        ui.add_enabled_ui(meshes && shaded, |ui| {
                            key_toggle(ui, "Lighting", "L", &mut s.lighting)
                        })
                        .response
                        .on_disabled_hover_text(if meshes {
                            "Lighting applies to the Shaded view"
                        } else {
                            SPLATS
                        });
                        wrap_for(ui, "Shadows", "S");
                        ui.add_enabled_ui(
                            meshes && shaded && s.lighting && !lists.file_lights,
                            |ui| key_toggle(ui, "Shadows", "S", &mut s.shadows),
                        )
                        .response
                        .on_disabled_hover_text(if !meshes {
                            "Splats cast no shadows"
                        } else if lists.file_lights {
                            "The file's lights cast no shadows"
                        } else {
                            "Shadows need lighting, in the Shaded view"
                        });
                        wrap_for(ui, "Wireframe", "W");
                        ui.add_enabled_ui(meshes, |ui| {
                            key_toggle(ui, "Wireframe", "W", &mut s.wireframe)
                        })
                        .response
                        .on_disabled_hover_text("Splats have no triangles to outline");
                        key_toggle(ui, "Grid", "G", &mut s.grid);
                        key_toggle(ui, "Fly", "F", &mut s.fly).on_hover_text(
                            "Fly through the scene: W A S D move, Q / E down and up,                              Shift faster, the mouse looks around, the wheel sets the                              speed. Esc gives the mouse back",
                        );
                        // One debug view at a time: each turns the others off.
                        let views = [
                            (
                                DebugView::Materials,
                                "Materials",
                                "M",
                                lists.materials,
                                "List the materials; click one, or use Up / Down, \
                                 to highlight where it is used",
                                "This model has no meshes",
                            ),
                            (
                                DebugView::Textures,
                                "Textures",
                                "T",
                                lists.textures,
                                "List the textures; click one, or use Up / Down, \
                                 to highlight where it is used",
                                "This model has no textures",
                            ),
                            (
                                DebugView::DrawCalls,
                                "Draw calls",
                                "D",
                                lists.materials,
                                "Colour each draw call differently",
                                "This model has no meshes",
                            ),
                        ];
                        for (view, label, key, enabled, hover, disabled) in views {
                            wrap_for(ui, label, key);
                            ui.add_enabled_ui(enabled, |ui| {
                                let r =
                                    key_state(ui, label, key, s.debug == view).on_hover_text(hover);
                                if r.clicked() {
                                    s.debug = s.debug.toggle(view);
                                }
                            })
                            .response
                            .on_disabled_hover_text(disabled);
                        }
                        if bones == Bones::Unavailable {
                            wrap_for(ui, "Bones", "B");
                            ui.add_enabled_ui(false, |ui| key_state(ui, "Bones", "B", false))
                                .response
                                .on_disabled_hover_text("This model has no skeleton");
                        } else {
                            // Off, bones, bones and names (never off when
                            // forced), like the B key.
                            let forced = bones == Bones::Forced;
                            let shown = s.skeleton.shown(forced);
                            let label = match shown {
                                SkeletonMode::Names => "Bones + names",
                                _ => "Bones",
                            };
                            let hover = if forced {
                                "Skeleton, always shown: this file has animation but no mesh. \
                                 Click or B: bones, or bones and names"
                            } else {
                                "Skeleton. Click or B: off, bones, bones and names"
                            };
                            let r = key_state(ui, label, "B", shown != SkeletonMode::Off)
                                .on_hover_text(hover);
                            if r.clicked() {
                                s.skeleton = shown.next(!forced);
                            }
                        }
                        if !cfg!(target_arch = "wasm32") {
                            key_toggle(ui, "Vsync", "V", &mut s.vsync).on_hover_text(
                                "Limit the frame rate to the display's refresh rate",
                            );
                        }
                        ui.add_space(4.0);
                        environment(ui, s, env, actions);
                        // The plain colour, where it shows.
                        if !(s.environment && s.environment_background) {
                            colour(ui, s);
                        }
                        ui.add_space(2.0);
                    });
                });
        })
        .response
        .rect
}

/// The environment picker: the studio, the loaded image, or none (a plain
/// background colour and sky-and-ground light).
fn environment(ui: &mut egui::Ui, s: &mut Settings, env: Env, actions: &mut Vec<UiAction>) {
    let look = style::look(ui.ctx());
    let current = if env.loading {
        "Loading…"
    } else if !s.environment {
        "Plain"
    } else {
        env.name.unwrap_or("Studio")
    };
    egui::ComboBox::from_id_salt("environment")
        .selected_text(egui::RichText::new(current).size(13.0).color(look.text))
        .width(110.0)
        .truncate()
        .show_ui(ui, |ui| {
            let studio = s.environment && env.name.is_none();
            if ui.selectable_label(studio, "Studio").clicked() {
                s.environment = true;
                if env.name.is_some() {
                    actions.push(UiAction::StudioEnvironment);
                }
            }
            if let Some(name) = env.name
                && ui.selectable_label(s.environment, name).clicked()
            {
                s.environment = true;
            }
            if ui
                .selectable_label(!s.environment, "Plain colour")
                .clicked()
            {
                s.environment = false;
            }
            ui.separator();
            ui.add_enabled_ui(s.environment, |ui| {
                ui.checkbox(&mut s.environment_background, "Show as background");
            });
            if ui.button("Load .hdr image…").clicked() {
                actions.push(UiAction::LoadEnvironment);
            }
        })
        .response
        .on_hover_text(
            "Environment: the light and reflections around the model, and the \
             background. The built-in studio, an .hdr image of your own, or a \
             plain colour",
        );
}

/// The background colour swatch.
fn colour(ui: &mut egui::Ui, s: &mut Settings) {
    let look = style::look(ui.ctx());
    ui.scope(|ui| {
        ui.spacing_mut().interact_size = egui::vec2(26.0, 22.0);
        // The swatch's border is the widget fill; make it stand out from
        // the bar whatever the colour.
        let w = &mut ui.visuals_mut().widgets;
        w.inactive.bg_fill = look.chip_border;
        w.hovered.bg_fill = look.muted;
        ui.color_edit_button_rgb(&mut s.background)
            .on_hover_text("Background colour");
    });
}

/// Starts a new row of the bar unless a button of `label` and `key` fits on
/// this one. Buttons inside `add_enabled_ui` do not wrap by themselves.
fn wrap_for(ui: &mut egui::Ui, label: &str, key: &str) {
    if ui.available_size_before_wrap().x < key_button_width(ui, label, key) {
        ui.end_row();
    }
}
