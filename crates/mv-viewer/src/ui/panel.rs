//! The details panel on the right: view settings, model facts, Explorer /
//! Finder integration, controls.

use egui::{RichText, Ui};

use super::widgets::{card, chip, keycap, property, segmented, stat_tile, switch_row};
use super::{Integration, ModelSummary, UiAction, UpdateView, short, style, thousands, updates};
use crate::renderer::{Settings, Shading};

pub fn show(
    ui: &mut Ui,
    settings: &mut Settings,
    wireframe_supported: bool,
    model: Option<&ModelSummary>,
    integration: Option<&Integration>,
    update: Option<&UpdateView>,
    actions: &mut Vec<UiAction>,
) {
    ui.spacing_mut().item_spacing.y = 8.0;
    view_card(ui, settings, wireframe_supported);
    if let Some(model) = model {
        model_card(ui, model);
    }
    if let Some(integration) = integration {
        integration_card(ui, integration, actions);
    }
    if let Some(u) = update {
        updates::updates_card(ui, u, actions);
    }
    controls_card(ui);
}

fn view_card(ui: &mut Ui, s: &mut Settings, wireframe_supported: bool) {
    card(ui, "View", true, |ui| {
        ui.spacing_mut().item_spacing.y = 6.0;
        segmented(
            ui,
            &mut s.shading,
            &[
                (Shading::Shaded, "Shaded", "1"),
                (Shading::BaseColor, "Base colour", "2"),
                (Shading::Normals, "Normals", "3"),
            ],
        );
        ui.add_space(2.0);
        ui.add_enabled_ui(s.shading == Shading::Shaded, |ui| {
            switch_row(ui, "Lighting", "L", &mut s.lighting)
        });
        ui.add_enabled_ui(wireframe_supported, |ui| {
            switch_row(ui, "Wireframe", "W", &mut s.wireframe)
        })
        .response
        .on_disabled_hover_text("This GPU does not support line rendering");
        switch_row(ui, "Grid", "G", &mut s.grid);
        switch_row(ui, "Axis gizmo", "A", &mut s.gizmo);
        switch_row(ui, "Stats", "S", &mut s.stats);
        ui.horizontal(|ui| {
            ui.label("Background");
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.color_edit_button_rgb(&mut s.background);
            });
        });
    });
}

fn model_card(ui: &mut Ui, model: &ModelSummary) {
    let i = &model.info;
    card(ui, "Model", true, |ui| {
        ui.add(
            egui::Label::new(
                RichText::new(&model.file_name)
                    .size(14.5)
                    .strong()
                    .color(style::STRONG),
            )
            .truncate(),
        );
        let half = (ui.available_width() - ui.spacing().item_spacing.x) / 2.0;
        ui.horizontal(|ui| {
            stat_tile(ui, "triangles", &thousands(i.triangles), half);
            stat_tile(ui, "vertices", &thousands(i.vertices), half);
        });
        ui.spacing_mut().item_spacing.y = 4.0;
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
        if let Some(g) = &i.generator {
            property(ui, "Generator", g.clone());
        }

        if !i.extensions_used.is_empty() {
            ui.add_space(6.0);
            ui.label(RichText::new("Extensions").color(style::MUTED));
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = egui::vec2(4.0, 4.0);
                for e in &i.extensions_used {
                    extension_chip(ui, e, i.extensions_required.contains(e));
                }
            });
        }

        if !model.warnings.is_empty() {
            ui.add_space(6.0);
            let id = ui.make_persistent_id("warnings");
            egui::collapsing_header::CollapsingState::load_with_default_open(ui.ctx(), id, false)
                .show_header(ui, |ui| {
                    ui.label(
                        RichText::new(plural(model.warnings.len(), "warning")).color(style::WARN),
                    );
                })
                .body(|ui| {
                    for w in &model.warnings {
                        ui.add(egui::Label::new(RichText::new(w).small()).wrap());
                    }
                });
        }
    });
}

/// An extension as a chip: green when fully supported, amber when
/// approximated or ignored, red when unknown. The tooltip says how it is
/// handled.
fn extension_chip(ui: &mut Ui, name: &str, required: bool) {
    use mv_core::extensions::{Support, note, support};
    let level = support(name);
    let dot = match level {
        Support::Full => style::GOOD,
        Support::Approximate | Support::Ignored => style::WARN,
        Support::Unknown => style::ERROR,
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
    let title = if cfg!(target_os = "macos") {
        "Finder"
    } else {
        "Explorer"
    };
    card(ui, title, true, |ui| {
        ui.add(egui::Label::new(RichText::new(&i.status).color(style::TEXT)).wrap());
        if !cfg!(target_os = "macos") {
            let (dot, text) = if i.thumbnails {
                (style::GOOD, "Thumbnails are on")
            } else {
                (style::MUTED, "Thumbnails are off")
            };
            ui.horizontal(|ui| {
                let (r, _) = ui.allocate_exact_size(egui::vec2(8.0, 8.0), egui::Sense::hover());
                ui.painter().circle_filled(r.center(), 4.0, dot);
                ui.label(text);
            });
        }
        if let Some(message) = &i.message {
            ui.add(egui::Label::new(RichText::new(message).color(style::INFO)).wrap());
        }
        for note in &i.notes {
            ui.add(egui::Label::new(RichText::new(note).color(style::WARN)).wrap());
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
    let open_key = if cfg!(target_os = "macos") {
        "Cmd+O"
    } else {
        "Ctrl+O"
    };
    card(ui, "Controls", false, |ui| {
        ui.spacing_mut().item_spacing.y = 4.0;
        for (keys, action) in [
            (&["Drag"][..], "Orbit"),
            (&["Right drag", "Shift drag"][..], "Pan"),
            (&["Wheel", "Pinch"][..], "Zoom to cursor"),
            (&["Double-click", "F"][..], "Frame model"),
            (&["R"][..], "Reset view"),
            (&["1", "2", "3"][..], "Shading"),
            (&["W", "G", "L"][..], "Wireframe, grid, lighting"),
            (&["A", "S"][..], "Axis gizmo, stats"),
            (&["Space"][..], "Play / pause"),
            (&[open_key][..], "Open file"),
        ] {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 3.0;
                for k in keys {
                    keycap(ui, k);
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(RichText::new(action).color(style::MUTED));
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
