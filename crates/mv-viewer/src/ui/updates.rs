//! The status bar along the bottom of the window, which holds the update
//! line at its left, the same as grit's, periscope's and winnow's: the
//! version and Check for updates, then a new version, the download, Restart
//! to update, or a failure. What it says and which buttons it has are
//! dg-update's `Updater`'s. At the right, the theme button, and the UI size
//! when it is not 100%, as a button that puts it back (see [`super::zoom`]).

use dg_ui::egui_theme_button::{ThemeButton, ThemeEvent};
use dg_ui::egui_update::update_line;
use dg_update::updater::Line;
use egui::RichText;

use super::{UiAction, style, zoom};

/// Text size in the bar.
const SIZE: f32 = 12.0;

/// Draws the bar with `line` at its left; a click on a button becomes an
/// [`UiAction::Update`]. Call it before the side panel, so the bar runs
/// under both it and the view.
pub fn status_bar(
    ui: &mut egui::Ui,
    line: &Line,
    themes: &mut ThemeButton,
    actions: &mut Vec<UiAction>,
) {
    let look = style::look(ui.ctx());
    egui::Panel::bottom("status_bar")
        .resizable(false)
        .frame(
            egui::Frame::new()
                .fill(look.status_bar)
                .inner_margin(egui::Margin::symmetric(12, 3)),
        )
        .show(ui, |ui| {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                theme_button(ui, themes, actions);
                size_button(ui);
                if let Some(action) = update_line(ui, line) {
                    actions.push(UiAction::Update(action));
                }
            });
        });
}

/// The button that opens the list of themes. The web version, which has no
/// status bar, puts it in the menu bar.
pub fn theme_button(ui: &mut egui::Ui, themes: &mut ThemeButton, actions: &mut Vec<UiAction>) {
    if let Some(ThemeEvent::SaveFailed(text)) = themes.show(ui) {
        actions.push(UiAction::Notice(text));
    }
}

/// The UI size, when it is not 100%; a click puts it back.
fn size_button(ui: &mut egui::Ui) {
    let look = style::look(ui.ctx());
    let size = ui.ctx().zoom_factor();
    if size == 1.0 {
        return;
    }
    let modifier = if cfg!(target_os = "macos") {
        "Cmd"
    } else {
        "Ctrl"
    };
    let text = RichText::new(format!("{:.0}%", size * 100.0))
        .size(SIZE)
        .color(look.muted);
    let response = ui
        .add(egui::Button::new(text).frame_when_inactive(false).small())
        .on_hover_text(format!(
            "UI size ({modifier} + and {modifier} −). Click for 100%."
        ));
    if response.clicked() {
        zoom::set(ui.ctx(), 1.0);
    }
}
