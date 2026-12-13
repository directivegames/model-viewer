//! The status bar along the bottom of the window, which holds the update
//! line at its left, the same as grit's, periscope's and winnow's: the
//! version and Check for updates, then a new version, the download, Restart
//! to update, or a failure. What it says and which buttons it has are
//! dg-update's `Updater`'s. At the right, the UI size when it is not 100%,
//! as a button that puts it back (see [`super::zoom`]).

use dg_update::updater::{Action, Line, Tone};
use egui::RichText;

use super::{UiAction, style, zoom};

/// Text size in the bar.
const SIZE: f32 = 12.0;

/// Draws the bar with `line` at its left; a click on a button becomes an
/// [`UiAction::Update`]. Call it before the side panel, so the bar runs
/// under both it and the view.
pub fn status_bar(ui: &mut egui::Ui, line: &Line, actions: &mut Vec<UiAction>) {
    egui::Panel::bottom("status_bar")
        .resizable(false)
        .frame(
            egui::Frame::new()
                .fill(style::PANEL)
                .inner_margin(egui::Margin::symmetric(12, 3)),
        )
        .show(ui, |ui| {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                size_button(ui);
                // The spinner, the text, the download's progress, then the
                // buttons, as in the GPUI apps.
                ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    if line.busy {
                        ui.add(egui::Spinner::new().size(SIZE).color(style::MUTED));
                    }
                    let colour = match line.tone {
                        Tone::Muted => style::MUTED,
                        Tone::Normal => style::TEXT,
                        Tone::Danger => style::ERROR,
                    };
                    ui.add(
                        egui::Label::new(RichText::new(&line.text).size(SIZE).color(colour))
                            .wrap_mode(egui::TextWrapMode::Truncate),
                    )
                    .on_hover_text(&line.text);
                    if let Some(progress) = line.progress {
                        ui.add(
                            egui::ProgressBar::new(progress)
                                .desired_width(120.0)
                                .desired_height(5.0)
                                .fill(style::ACCENT),
                        );
                    }
                    for &action in &line.actions {
                        if button(ui, line, action).clicked() {
                            actions.push(UiAction::Update(action));
                        }
                    }
                });
            });
        });
}

/// The UI size, when it is not 100%; a click puts it back.
fn size_button(ui: &mut egui::Ui) {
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
        .color(style::MUTED);
    let response = ui
        .add(egui::Button::new(text).frame_when_inactive(false).small())
        .on_hover_text(format!(
            "UI size ({modifier} + and {modifier} −). Click for 100%."
        ));
    if response.clicked() {
        zoom::set(ui.ctx(), 1.0);
    }
}

/// One of the line's buttons: filled for the step's main action, plain for
/// the others. Release page says why this copy cannot update itself.
fn button(ui: &mut egui::Ui, line: &Line, action: Action) -> egui::Response {
    let text = RichText::new(action.label()).size(SIZE);
    let button = if action.is_primary() {
        egui::Button::new(text.color(style::STRONG))
            .fill(style::ACCENT.gamma_multiply(0.8))
            .stroke(egui::Stroke::NONE)
    } else {
        egui::Button::new(text.color(style::TEXT)).frame_when_inactive(false)
    };
    let response = ui.add(button.small());
    match (&line.hint, action) {
        (Some(hint), Action::ReleasePage) => response.on_hover_text(hint),
        _ => response,
    }
}
