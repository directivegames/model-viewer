//! The size of the whole UI, the same as in the GPUI apps (dg-ui's `zoom`):
//! Ctrl (Cmd on a Mac) with plus or = makes it larger, with minus smaller,
//! and with 0 puts it back to 100%, in steps of 10% from 60% to 200%. It is
//! egui's zoom factor, kept in the settings file, and the status bar shows
//! it when it is not 100%.
//!
//! egui's own zoom keys are turned off ([`Viewer::new`](crate::viewer::Viewer::new)):
//! they go from 20% to 500% and keep nothing. The web version leaves the
//! keys to the browser, which zooms the page.

use egui::{Key, KeyboardShortcut, Modifiers};

use crate::prefs;

/// The smallest size, 60%.
pub const MIN: f32 = 0.6;
/// The largest size, 200%.
pub const MAX: f32 = 2.0;
/// One step, 10%.
pub const STEP: f32 = 0.1;

/// `zoom` rounded to whole tenths and kept within [`MIN`] and [`MAX`]; 1.0
/// when it is not a number.
pub fn clamp(zoom: f32) -> f32 {
    if !zoom.is_finite() {
        return 1.0;
    }
    ((zoom * 10.0).round() / 10.0).clamp(MIN, MAX)
}

/// Sets the size from the next frame on and keeps it.
pub fn set(ctx: &egui::Context, zoom: f32) {
    let zoom = clamp(zoom);
    if zoom != ctx.zoom_factor() {
        ctx.set_zoom_factor(zoom);
        prefs::save_zoom(zoom);
    }
}

/// Handles Ctrl (Cmd) with plus, =, minus and 0. Call once a frame, before
/// the UI, in the window (not the web version).
#[cfg_attr(target_arch = "wasm32", allow(dead_code))]
pub fn keys(ctx: &egui::Context) {
    let pressed = |key| {
        ctx.input_mut(|i| i.consume_shortcut(&KeyboardShortcut::new(Modifiers::COMMAND, key)))
    };
    let zoom = ctx.zoom_factor();
    if pressed(Key::Num0) {
        set(ctx, 1.0);
    } else if pressed(Key::Plus) || pressed(Key::Equals) {
        set(ctx, zoom + STEP);
    } else if pressed(Key::Minus) {
        set(ctx, zoom - STEP);
    }
}

#[cfg(test)]
mod tests {
    use super::{MAX, MIN, STEP, clamp};

    #[test]
    fn steps_land_on_whole_tenths_and_stop_at_the_ends() {
        let mut z = 1.0;
        for _ in 0..5 {
            z = clamp(z + STEP);
        }
        assert_eq!(z, 1.5);
        for _ in 0..5 {
            z = clamp(z - STEP);
        }
        assert_eq!(z, 1.0);
        assert_eq!(clamp(MAX + STEP), MAX);
        assert_eq!(clamp(MIN - STEP), MIN);
        assert_eq!(clamp(f32::NAN), 1.0);
    }
}
