//! The details panel on the right: view settings, model facts, Explorer /
//! Finder integration, controls.

use egui::{RichText, Ui};

use super::widgets::{card, chip, keycap, property, segmented};
use super::{Integration, ModelSummary, UiAction, short, style};
use crate::renderer::{Settings, Shading};

/// What the View card shows besides the settings.
pub struct ViewExtras {
    /// The file camera the view is at.
    pub active_camera: Option<usize>,
}

#[allow(clippy::too_many_arguments)]
pub fn show(
    ui: &mut Ui,
    settings: &mut Settings,
    extras: ViewExtras,
    model: Option<&ModelSummary>,
    selected_node: Option<usize>,
    tree_inactive: bool,
    tree_keys: super::TreeKeys,
    integration: Option<&Integration>,
    actions: &mut Vec<UiAction>,
) {
    ui.spacing_mut().item_spacing.y = 8.0;
    view_card(ui, settings, model, &extras, actions);
    if let Some(model) = model {
        model_card(ui, model, &mut settings.auto_reload);
        checks_card(ui, model);
        super::nodes::show(
            ui,
            &model.nodes,
            selected_node,
            tree_inactive,
            tree_keys,
            actions,
        );
    }
    if let Some(integration) = integration {
        integration_card(ui, integration, actions);
    }
    controls_card(ui);
}

/// Shading. The on/off settings are on the 3D view's bar (`viewbar.rs`).
/// Shading, and the file's lights and cameras when it has any.
fn view_card(
    ui: &mut Ui,
    s: &mut Settings,
    model: Option<&ModelSummary>,
    extras: &ViewExtras,
    actions: &mut Vec<UiAction>,
) {
    let look = style::look(ui.ctx());
    let active_camera = extras.active_camera;
    card(ui, "View", true, |ui| {
        ui.spacing_mut().item_spacing.y = 6.0;
        // The shading modes act on triangles; splats are drawn as captured.
        let meshes = model.is_none_or(|m| m.info.triangles > 0);
        ui.add_enabled_ui(meshes, |ui| {
            segmented(
                ui,
                &mut s.shading,
                &[
                    (Shading::Shaded, "Shaded", "1"),
                    (Shading::BaseColor, "Base", "2"),
                    (Shading::Normals, "Normals", "3"),
                    (Shading::UvChecker, "UV", "4"),
                ],
            );
        })
        .response
        .on_disabled_hover_text("Splats are drawn as captured, whatever the shading");
        exposure_row(ui, s);
        let Some(model) = model else { return };
        if model.lights > 0 {
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(format!("Lights from the file ({})", model.lights))
                        .color(look.muted),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    super::widgets::switch(ui, &mut s.file_lights).on_hover_text(
                        "Light the model with the file's own lights instead of the \
                         viewer's (no shadows)",
                    );
                });
            });
        }
        if !model.cameras.is_empty() {
            ui.horizontal(|ui| {
                ui.label(RichText::new("Camera").color(look.muted));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let current = active_camera
                        .and_then(|i| model.cameras.get(i))
                        .map_or("Free", String::as_str);
                    egui::ComboBox::from_id_salt("file_camera")
                        .selected_text(current)
                        .width(150.0)
                        .show_ui(ui, |ui| {
                            for (i, name) in model.cameras.iter().enumerate() {
                                if ui
                                    .selectable_label(active_camera == Some(i), name)
                                    .clicked()
                                {
                                    actions.push(UiAction::ViewFromCamera(i));
                                }
                            }
                        })
                        .response
                        .on_hover_text("View from one of the file's cameras (C: the next one)");
                });
            });
        }
    });
}

/// The exposure slider.
fn exposure_row(ui: &mut Ui, s: &mut Settings) {
    let look = style::look(ui.ctx());
    ui.horizontal(|ui| {
        ui.label(RichText::new("Exposure").color(look.muted));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let range = crate::prefs::EXPOSURE_RANGE;
            let r = ui
                .add(
                    egui::Slider::new(&mut s.exposure, -range..=range)
                        .step_by(0.1)
                        .custom_formatter(|v, _| format!("{v:+.1} EV")),
                )
                .on_hover_text("Brightness in stops; double-click for 0");
            if r.double_clicked() {
                s.exposure = 0.0;
            }
        });
    });
}

fn model_card(ui: &mut Ui, model: &ModelSummary, auto_reload: &mut bool) {
    let look = style::look(ui.ctx());
    let i = &model.info;
    card(ui, "Model", true, |ui| {
        ui.add(
            egui::Label::new(
                RichText::new(&model.file_name)
                    .size(14.5)
                    .strong()
                    .color(look.strong),
            )
            .truncate(),
        );
        ui.spacing_mut().item_spacing.y = 4.0;
        if i.splats > 0 {
            property(ui, "Splats", super::thousands(i.splats));
        }
        // A splat capture or point cloud has nothing else.
        if i.meshes > 0 || i.splats == 0 {
            property(
                ui,
                "Meshes",
                format!("{} · {}", i.meshes, plural(i.primitives, "primitive")),
            );
            property(ui, "Nodes", i.nodes.to_string());
            property(ui, "Materials", i.materials.to_string());
            property(
                ui,
                "Textures",
                format!("{} · {}", i.textures, plural(i.images, "image")),
            );
        }
        if i.animations > 0 || i.skins > 0 {
            property(
                ui,
                "Animation",
                format!(
                    "{} · {}",
                    plural(i.animations, "clip"),
                    plural(i.skins, "skin")
                ),
            );
        }
        property(
            ui,
            "Size",
            format!(
                "{} × {} × {}",
                short(model.size.x),
                short(model.size.y),
                short(model.size.z)
            ),
        );
        property(ui, "Load time", format!("{:.0} ms", model.load_ms));
        // The web version cannot watch a dropped file.
        if !model.remote && !cfg!(target_arch = "wasm32") {
            ui.horizontal(|ui| {
                ui.label(RichText::new("Reload on change").color(look.muted));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    super::widgets::switch(ui, auto_reload).on_hover_text(
                        "Load the file again when it changes on disk, e.g. \
                         exported again from a 3D app (F5 reloads by hand)",
                    );
                });
            });
        }
        if let Some(g) = &i.generator {
            property(ui, "Generator", g.clone());
        }

        if !i.extensions_used.is_empty() {
            ui.add_space(6.0);
            ui.label(RichText::new("Extensions").color(look.muted));
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = egui::vec2(4.0, 4.0);
                for e in &i.extensions_used {
                    extension_chip(ui, e, i.extensions_required.contains(e));
                }
            });
        }
    });
}

/// What loading warned about and the checks found: a line per finding,
/// with a coloured dot for its severity and why it matters below.
fn checks_card(ui: &mut Ui, model: &ModelSummary) {
    let look = style::look(ui.ctx());
    use mv_core::check::Severity;
    let count = |s: Severity| model.issues.iter().filter(|i| i.severity == s).count();
    let (errors, warnings, notes) = (
        count(Severity::Error),
        count(Severity::Warning),
        count(Severity::Note),
    );
    let mut parts = Vec::new();
    if errors > 0 {
        parts.push(plural(errors, "error"));
    }
    if warnings > 0 {
        parts.push(plural(warnings, "warning"));
    }
    if notes > 0 {
        parts.push(plural(notes, "note"));
    }
    let title = if parts.is_empty() {
        "Checks · all clear".to_string()
    } else {
        format!("Checks · {}", parts.join(", "))
    };
    // Open by itself when something is wrong; the key changes with the
    // model's findings so it opens again for the next one.
    let open = errors + warnings > 0;
    let key = ("checks", model.file_name.as_str(), errors, warnings);
    super::widgets::card_with_state(ui, &title, key, open, |ui| {
        ui.spacing_mut().item_spacing.y = 6.0;
        if model.issues.is_empty() {
            ui.label(
                RichText::new("Nothing found: the geometry, materials and textures look fine.")
                    .color(look.muted),
            );
        }
        for issue in &model.issues {
            let colour = match issue.severity {
                Severity::Error => look.error,
                Severity::Warning => look.warning,
                Severity::Note => look.muted,
            };
            ui.horizontal_top(|ui| {
                let (dot, _) = ui.allocate_exact_size(egui::vec2(10.0, 16.0), egui::Sense::hover());
                ui.painter().circle_filled(
                    egui::pos2(dot.center().x, dot.top() + 8.0),
                    3.5,
                    colour,
                );
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 1.0;
                    ui.add(egui::Label::new(RichText::new(&issue.message).color(look.text)).wrap());
                    if let Some(hint) = issue.hint {
                        ui.add(
                            egui::Label::new(RichText::new(hint).size(11.5).color(look.muted))
                                .wrap(),
                        );
                    }
                });
            });
        }
        ui.add_space(2.0);
        ui.label(
            RichText::new("The viewer's own checks, not the Khronos glTF Validator.")
                .size(11.5)
                .color(look.muted),
        );
    });
}

/// An extension as a chip: green when fully supported, amber when
/// approximated or ignored, red when unknown. The tooltip says how it is
/// handled.
fn extension_chip(ui: &mut Ui, name: &str, required: bool) {
    let look = style::look(ui.ctx());
    use mv_core::extensions::{Support, note, support};
    let level = support(name);
    let dot = match level {
        Support::Full => look.good,
        Support::Approximate | Support::Ignored => look.warning,
        Support::Unknown => look.error,
    };
    let short_name = name
        .strip_prefix("KHR_")
        .or_else(|| name.strip_prefix("EXT_"))
        .unwrap_or(name);
    let mut tip = name.to_string();
    if required {
        tip.push_str(" (required)");
    }
    match level {
        Support::Unknown => tip.push_str("\nNot supported"),
        _ => {
            if let Some(n) = note(name) {
                tip.push('\n');
                tip.push_str(n);
            } else {
                tip.push_str("\nSupported");
            }
        }
    }
    let label = if required {
        format!("{short_name} *")
    } else {
        short_name.to_string()
    };
    chip(ui, &label, dot).on_hover_text(tip);
}

fn integration_card(ui: &mut Ui, i: &Integration, actions: &mut Vec<UiAction>) {
    let look = style::look(ui.ctx());
    let title = if cfg!(target_os = "macos") {
        "Finder"
    } else {
        "Explorer"
    };
    card(ui, title, true, |ui| {
        ui.add(egui::Label::new(RichText::new(&i.status).color(look.text)).wrap());
        if !cfg!(target_os = "macos") {
            let (dot, text) = if i.thumbnails {
                (look.good, "Thumbnails are on")
            } else {
                (look.muted, "Thumbnails are off")
            };
            ui.horizontal(|ui| {
                let (r, _) = ui.allocate_exact_size(egui::vec2(8.0, 8.0), egui::Sense::hover());
                ui.painter().circle_filled(r.center(), 4.0, dot);
                ui.label(text);
            });
        }
        if let Some(message) = &i.message {
            ui.add(egui::Label::new(RichText::new(message).color(look.info)).wrap());
        }
        for note in &i.notes {
            ui.add(egui::Label::new(RichText::new(note).color(look.warning)).wrap());
        }
        ui.add_enabled_ui(!i.busy, |ui| {
            ui.horizontal_wrapped(|ui| {
                if cfg!(target_os = "macos") {
                    finder_buttons(ui, i, actions);
                } else {
                    explorer_buttons(ui, i, actions);
                }
            })
        });
    });
}

fn explorer_buttons(ui: &mut Ui, i: &Integration, actions: &mut Vec<UiAction>) {
    let label = if i.registered {
        "Register again"
    } else {
        "Register"
    };
    if ui
        .button(label)
        .on_hover_text(
            "Open model files (glTF, FBX, USD) with Model Viewer, for the \
             current user. Thumbnails need Turn on thumbnails.",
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
}

fn finder_buttons(ui: &mut Ui, i: &Integration, actions: &mut Vec<UiAction>) {
    if i.default_elsewhere
        && ui
            .button("Make Model Viewer the default")
            .on_hover_text(
                "Open .glb and .gltf files with Model Viewer when you double-click them \
                 in Finder (macOS may ask you to confirm)",
            )
            .clicked()
    {
        actions.push(UiAction::MakeDefault);
    }
}

fn controls_card(ui: &mut Ui) {
    let look = style::look(ui.ctx());
    let (open_key, copy_key, save_key) = if cfg!(target_os = "macos") {
        ("Cmd+O", "Cmd+C", "Cmd+S")
    } else {
        ("Ctrl+O", "Ctrl+C", "Ctrl+S")
    };
    card(ui, "Controls", false, |ui| {
        ui.spacing_mut().item_spacing.y = 4.0;
        for (keys, action) in [
            (&["Drag"][..], "Orbit"),
            (&["Right drag", "Shift drag"][..], "Pan"),
            (&["Wheel", "Pinch"][..], "Zoom to cursor"),
            (&["Click"][..], "Inspect a part"),
            (&["Esc"][..], "Clear the selection"),
            (&["R"][..], "Reset view"),
            (&["1", "2", "3", "4"][..], "Shading (4: UV checker)"),
            (&["C"][..], "Next file camera"),
            (&["F"][..], "Fly mode (Esc: stop)"),
            (&["W", "A", "S", "D"][..], "Flying: move"),
            (&["Q", "E"][..], "Flying: down, up"),
            (&["Shift"][..], "Flying: faster"),
            (&["Mouse", "Wheel"][..], "Flying: look, speed"),
            (&["W", "G", "L"][..], "Wireframe, grid, lighting"),
            (&["S"][..], "Shadows"),
            (&["V"][..], "Vsync"),
            (&["M", "T"][..], "Materials, textures list"),
            (&["Up", "Down"][..], "Move in the list or tree"),
            (&["D"][..], "Draw call colours"),
            (&["B"][..], "Skeleton: bones, names"),
            (&["Space"][..], "Play / pause"),
            (&["Left", "Right"][..], "Fold node / step a frame"),
            (&[open_key][..], "Open file"),
            (&["F5"][..], "Reload the model"),
            (&[copy_key][..], "Copy view as image"),
            (&[save_key][..], "Save view as PNG"),
        ]
        .into_iter()
        // The browser paces the web version's frames.
        .filter(|(_, action)| !cfg!(target_arch = "wasm32") || *action != "Vsync")
        {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 3.0;
                for k in keys {
                    keycap(ui, k);
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(RichText::new(action).color(look.muted));
                });
            });
        }
    });
}

/// "1 image", "3 images".
fn plural(n: usize, word: &str) -> String {
    if n == 1 {
        format!("1 {word}")
    } else {
        format!("{n} {word}s")
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn plural() {
        assert_eq!(super::plural(1, "clip"), "1 clip");
        assert_eq!(super::plural(0, "clip"), "0 clips");
        assert_eq!(super::plural(12, "image"), "12 images");
    }
}
