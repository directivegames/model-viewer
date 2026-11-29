//! The view settings bar at the top left of the 3D view: lighting, shadows,
//! wireframe, grid, axis gizmo, materials, textures, draw calls, skeleton
//! and vsync,
//! each with its hotkey,
//! and the background colour.

use egui::{CornerRadius, Pos2, Rect};

use super::style;
use super::widgets::{key_state, key_toggle};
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

/// Whether the model has materials and textures to list.
#[derive(Debug, Clone, Copy)]
pub struct Lists {
    pub materials: bool,
    pub textures: bool,
}

/// Draws the bar with its top-left corner at `corner`; returns where it is.
pub fn show(
    ctx: &egui::Context,
    corner: Pos2,
    s: &mut Settings,
    wireframe_supported: bool,
    bones: Bones,
    lists: Lists,
) -> Rect {
    egui::Area::new(egui::Id::unique("view_bar"))
        .fade_in(false)
        .fixed_pos(corner)
        .order(egui::Order::Middle)
        .show(ctx, |ui| {
            egui::Frame::new()
                .fill(style::OVERLAY)
                .corner_radius(CornerRadius::same(9))
                .inner_margin(egui::Margin::same(4))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 2.0;
                        let shaded =
                            s.shading == Shading::Shaded && s.debug != DebugView::DrawCalls;
                        ui.add_enabled_ui(shaded, |ui| {
                            key_toggle(ui, "Lighting", "L", &mut s.lighting)
                        })
                        .response
                        .on_disabled_hover_text("Lighting applies to the Shaded view");
                        ui.add_enabled_ui(shaded && s.lighting, |ui| {
                            key_toggle(ui, "Shadows", "S", &mut s.shadows)
                        })
                        .response
                        .on_disabled_hover_text("Shadows need lighting, in the Shaded view");
                        ui.add_enabled_ui(wireframe_supported, |ui| {
                            key_toggle(ui, "Wireframe", "W", &mut s.wireframe)
                        })
                        .response
                        .on_disabled_hover_text("This GPU does not support line rendering");
                        key_toggle(ui, "Grid", "G", &mut s.grid);
                        key_toggle(ui, "Gizmo", "A", &mut s.gizmo).on_hover_text("Axis gizmo");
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
                        key_toggle(ui, "Vsync", "V", &mut s.vsync)
                            .on_hover_text("Limit the frame rate to the display's refresh rate");
                        ui.add_space(4.0);
                        ui.spacing_mut().interact_size = egui::vec2(26.0, 22.0);
                        // The swatch's border is the widget fill; make it
                        // stand out from the bar whatever the colour.
                        let w = &mut ui.visuals_mut().widgets;
                        w.inactive.bg_fill = egui::Color32::from_rgb(92, 100, 114);
                        w.hovered.bg_fill = egui::Color32::from_rgb(150, 158, 170);
                        ui.color_edit_button_rgb(&mut s.background)
                            .on_hover_text("Background colour");
                        ui.add_space(2.0);
                    });
                });
        })
        .response
        .rect
}
