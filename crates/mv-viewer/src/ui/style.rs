//! The app's look: the colours of the theme on screen (dg-ui's, picked with
//! the theme button) by what the UI uses them for, and spacing and text
//! sizes on top of egui's.

use dg_ui::egui_theme::{self, mix};
use egui::{Color32, CornerRadius, FontFamily, FontId, TextStyle};

/// Marks drawn straight on the 3D view, the same in every theme.
pub const ON_VIEW: Color32 = Color32::from_rgb(244, 246, 248);

/// Axis colours, as in most 3D tools: X red, Y green, Z blue.
pub const AXIS_X: Color32 = Color32::from_rgb(232, 82, 88);
pub const AXIS_Y: Color32 = Color32::from_rgb(128, 202, 72);
pub const AXIS_Z: Color32 = Color32::from_rgb(72, 142, 240);

/// The colours for the theme on screen.
#[derive(Clone, Copy)]
pub struct Look {
    pub text: Color32,
    pub strong: Color32,
    /// Labels next to values, section titles, hints.
    pub muted: Color32,
    /// Links, progress, a switch that is on: some themes' accent is grey.
    pub link: Color32,
    /// The main button, the play button.
    pub accent: Color32,
    pub accent_hover: Color32,
    /// Text and marks on the accent.
    pub on_accent: Color32,
    /// Behind what is selected or turned on, under `strong` text.
    pub selection: Color32,
    /// Behind a selection that is not the one the view follows.
    pub inactive_selection: Color32,
    pub warning: Color32,
    pub error: Color32,
    pub good: Color32,
    pub info: Color32,
    /// Side panel background.
    pub panel: Color32,
    /// Cards inside the panel.
    pub card: Color32,
    /// Translucent overlays on the 3D view (stats, timeline).
    pub overlay: Color32,
    pub status_bar: Color32,
    /// The menu bar drawn in the window (Linux and the web).
    #[cfg(not(any(windows, target_os = "macos")))]
    pub menu_bar: Color32,
    /// Keys, chips and buttons that are off, and the line around a key.
    pub chip: Color32,
    pub chip_border: Color32,
    /// Laid over anything under the mouse.
    pub hover: Color32,
    /// The knob of a switch that is off, and of one that is on.
    pub knob: Color32,
    pub knob_on: Color32,
}

/// The look of the theme on screen now.
pub fn look(ctx: &egui::Context) -> Look {
    let theme = egui_theme::current(ctx);
    let c = &theme.colors;
    let on_panel = |amount| mix(c.panel, c.text, amount);
    Look {
        text: c.text,
        strong: if theme.dark {
            mix(c.text, Color32::WHITE, 0.5)
        } else {
            mix(c.text, Color32::BLACK, 0.4)
        },
        // Some themes' own is too faint over the view.
        muted: mix(c.muted, c.text, 0.25),
        link: c.link,
        accent: c.primary,
        accent_hover: mix(c.primary, c.on_primary, 0.15),
        on_accent: c.on_primary,
        selection: c.selection,
        inactive_selection: on_panel(0.16),
        // The light themes' own is nearly black in some.
        warning: if theme.dark {
            c.warning
        } else {
            Color32::from_rgb(176, 96, 0)
        },
        error: c.error,
        good: c.success,
        info: c.info,
        panel: c.panel,
        card: on_panel(0.04),
        // The view behind is often dark: the light themes let less through.
        overlay: c.popup.gamma_multiply(if theme.dark { 0.92 } else { 0.94 }),
        status_bar: c.status_bar,
        #[cfg(not(any(windows, target_os = "macos")))]
        menu_bar: c.title_bar,
        chip: on_panel(0.09),
        chip_border: on_panel(0.24),
        hover: c.text.gamma_multiply(0.07),
        knob: if theme.dark { c.text } else { c.background },
        knob_on: c.background,
    }
}

/// Text sizes, spacing and rounded corners, for every theme: a theme changes
/// only colours.
pub fn apply(ctx: &egui::Context) {
    ctx.all_styles_mut(|s| {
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
        v.window_corner_radius = CornerRadius::same(8);
        v.menu_corner_radius = CornerRadius::same(8);
        v.slider_trailing_fill = true;
        let w = &mut v.widgets;
        for state in [
            &mut w.noninteractive,
            &mut w.inactive,
            &mut w.hovered,
            &mut w.active,
            &mut w.open,
        ] {
            state.corner_radius = CornerRadius::same(6);
            state.expansion = 0.0;
        }
    });
}
