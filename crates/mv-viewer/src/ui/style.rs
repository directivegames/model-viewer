//! The app's look: colours, spacing and text sizes on top of egui's dark
//! theme. The accent is the teal of the app icon.

use egui::{Color32, CornerRadius, FontFamily, FontId, Stroke, TextStyle};

/// A selection that is not the one the view follows.
pub const INACTIVE_SELECTION: Color32 = Color32::from_rgb(0x3a, 0x40, 0x48);
pub const ACCENT: Color32 = Color32::from_rgb(38, 166, 186);
pub const ACCENT_STRONG: Color32 = Color32::from_rgb(70, 200, 218);
/// Labels next to values, section titles, hints.
pub const MUTED: Color32 = Color32::from_rgb(138, 146, 158);
pub const TEXT: Color32 = Color32::from_rgb(218, 222, 228);
pub const STRONG: Color32 = Color32::from_rgb(244, 246, 248);
pub const WARN: Color32 = Color32::from_rgb(240, 190, 90);
pub const ERROR: Color32 = Color32::from_rgb(255, 120, 110);
pub const GOOD: Color32 = Color32::from_rgb(110, 200, 140);
pub const INFO: Color32 = Color32::from_rgb(130, 190, 255);

/// Side panel and toolbar background.
pub const PANEL: Color32 = Color32::from_rgb(26, 29, 34);
/// Cards inside the panel.
pub const CARD: Color32 = Color32::from_rgb(34, 38, 45);
/// Translucent overlays on the 3D view (stats, timeline).
pub const OVERLAY: Color32 = Color32::from_rgba_premultiplied(18, 20, 24, 215);

/// Axis colours, as in most 3D tools: X red, Y green, Z blue.
pub const AXIS_X: Color32 = Color32::from_rgb(232, 82, 88);
pub const AXIS_Y: Color32 = Color32::from_rgb(128, 202, 72);
pub const AXIS_Z: Color32 = Color32::from_rgb(72, 142, 240);

pub fn apply(ctx: &egui::Context) {
    ctx.style_mut_of(egui::Theme::Dark, |s| {
        s.text_styles = [
            (
                TextStyle::Small,
                FontId::new(11.0, FontFamily::Proportional),
            ),
            (TextStyle::Body, FontId::new(13.5, FontFamily::Proportional)),
            (
                TextStyle::Button,
                FontId::new(13.5, FontFamily::Proportional),
            ),
            (
                TextStyle::Heading,
                FontId::new(16.0, FontFamily::Proportional),
            ),
            (
                TextStyle::Monospace,
                FontId::new(12.5, FontFamily::Monospace),
            ),
        ]
        .into();

        let sp = &mut s.spacing;
        sp.item_spacing = egui::vec2(8.0, 6.0);
        sp.button_padding = egui::vec2(10.0, 4.0);
        sp.interact_size.y = 24.0;
        sp.combo_width = 160.0;

        let v = &mut s.visuals;
        v.override_text_color = None;
        v.panel_fill = PANEL;
        v.window_fill = Color32::from_rgb(30, 33, 39);
        v.extreme_bg_color = Color32::from_rgb(18, 20, 24);
        v.faint_bg_color = CARD;
        v.window_corner_radius = CornerRadius::same(8);
        v.menu_corner_radius = CornerRadius::same(8);
        v.window_stroke = Stroke::new(1.0, Color32::from_rgb(52, 57, 66));
        v.selection.bg_fill = ACCENT.gamma_multiply(0.75);
        v.selection.stroke = Stroke::new(1.0, STRONG);
        v.hyperlink_color = ACCENT_STRONG;
        v.warn_fg_color = WARN;
        v.error_fg_color = ERROR;
        v.slider_trailing_fill = true;

        let radius = CornerRadius::same(6);
        let w = &mut v.widgets;
        w.noninteractive.bg_stroke = Stroke::new(1.0, Color32::from_rgb(46, 51, 60));
        w.noninteractive.fg_stroke = Stroke::new(1.0, TEXT);
        w.noninteractive.corner_radius = radius;
        for (state, bg, fg) in [
            (&mut w.inactive, Color32::from_rgb(44, 49, 58), TEXT),
            (&mut w.hovered, Color32::from_rgb(54, 60, 71), STRONG),
            (&mut w.active, Color32::from_rgb(62, 69, 82), STRONG),
            (&mut w.open, Color32::from_rgb(54, 60, 71), STRONG),
        ] {
            state.bg_fill = bg;
            state.weak_bg_fill = bg;
            state.bg_stroke = Stroke::NONE;
            state.fg_stroke = Stroke::new(1.0, fg);
            state.corner_radius = radius;
            state.expansion = 0.0;
        }
        w.hovered.bg_stroke = Stroke::new(1.0, Color32::from_rgb(76, 84, 98));
    });
}
