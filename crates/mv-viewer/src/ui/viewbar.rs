//! The view settings bar at the top left of the 3D view: lighting, shadows,
//! wireframe, grid, axis gizmo, skeleton and vsync, each with its hotkey,
//! and the background colour.

use egui::{CornerRadius, Pos2, Rect};

use super::style;
use super::widgets::key_toggle;
use crate::renderer::{Settings, Shading};

/// Draws the bar with its top-left corner at `corner`; returns where it is.
pub fn show(
    ctx: &egui::Context,
    corner: Pos2,
    s: &mut Settings,
    wireframe_supported: bool,
    has_skeleton: bool,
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
                        ui.add_enabled_ui(s.shading == Shading::Shaded, |ui| {
                            key_toggle(ui, "Lighting", "L", &mut s.lighting)
                        })
                        .response
                        .on_disabled_hover_text("Lighting applies to the Shaded view");
                        ui.add_enabled_ui(s.shading == Shading::Shaded && s.lighting, |ui| {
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
                        ui.add_enabled_ui(has_skeleton, |ui| {
                            key_toggle(ui, "Bones", "B", &mut s.skeleton)
                                .on_hover_text("Skeleton: joints and bones, over the model")
                        })
                        .response
                        .on_disabled_hover_text("This model has no skeleton (no skin)");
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
