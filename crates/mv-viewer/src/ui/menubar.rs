//! The menu bar on Linux, drawn with egui at the top of the window (Windows
//! and macOS have a native one, `menu.rs`, which needs no GTK here). Same
//! items and shortcuts; the app's own key handling does the shortcuts.
//! The web version draws it too, without quitting and updates.

use egui::{Button, RichText};

use super::{UiAction, style};
use crate::command::Command;

pub fn show(
    ui: &mut egui::Ui,
    recent: &[String],
    themes: &mut dg_ui::egui_theme_button::ThemeButton,
    actions: &mut Vec<UiAction>,
) {
    let look = style::look(ui.ctx());
    let desktop = !cfg!(target_arch = "wasm32");
    egui::Panel::top("menubar")
        .frame(
            egui::Frame::new()
                .fill(look.menu_bar)
                .inner_margin(egui::Margin::symmetric(6, 2)),
        )
        .show(ui, |ui| {
            egui::MenuBar::new().ui(ui, |ui| {
                ui.menu_button("File", |ui| {
                    item(ui, actions, "Open…", "Ctrl+O", Command::Open);
                    item(ui, actions, "Open URL…", "Ctrl+L", Command::OpenUrl);
                    ui.menu_button("Open Recent", |ui| {
                        if recent.is_empty() {
                            ui.add_enabled(false, Button::new("No recent files"));
                        }
                        for (i, entry) in recent.iter().enumerate() {
                            let (name, place) = super::recent_label(entry);
                            let text = if place.is_empty() {
                                name
                            } else {
                                format!("{name}  ({place})")
                            };
                            if ui.button(text).clicked() {
                                actions.push(UiAction::OpenRecent(i));
                            }
                        }
                        if !recent.is_empty() {
                            ui.separator();
                            if ui.button("Clear Recent").clicked() {
                                actions.push(UiAction::ClearRecent);
                            }
                        }
                    });
                    ui.separator();
                    item(ui, actions, "Reload", "F5", Command::Reload);
                    ui.separator();
                    // The browser downloads the image without asking where.
                    let (save, transparent) = if desktop {
                        ("Save View As…", "Save View with Transparent Background…")
                    } else {
                        ("Save View", "Save View with Transparent Background")
                    };
                    item(ui, actions, save, "Ctrl+S", Command::SaveView);
                    item(
                        ui,
                        actions,
                        transparent,
                        "Ctrl+Shift+S",
                        Command::SaveViewTransparent,
                    );
                    if desktop {
                        ui.separator();
                        item(ui, actions, "Quit", "Ctrl+Q", Command::Quit);
                    }
                });
                ui.menu_button("Edit", |ui| {
                    item(ui, actions, "Copy View", "Ctrl+C", Command::CopyView);
                });
                ui.menu_button("Help", |ui| {
                    if desktop {
                        item(
                            ui,
                            actions,
                            "Check for updates…",
                            "",
                            Command::CheckForUpdates,
                        );
                    }
                    item(ui, actions, "Release notes", "", Command::ReleaseNotes);
                    ui.separator();
                    ui.label(
                        RichText::new(format!("Model Viewer {}", crate::update::current_version()))
                            .color(look.muted),
                    );
                });
                // On the desktop it is in the status bar.
                if desktop {
                    return;
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    super::updates::theme_button(ui, themes, actions);
                });
            });
        });
}

/// A menu item running `command`, with its shortcut on the right.
fn item(ui: &mut egui::Ui, actions: &mut Vec<UiAction>, text: &str, keys: &str, command: Command) {
    let look = style::look(ui.ctx());
    let button = Button::new(text).shortcut_text(RichText::new(keys).color(look.muted));
    if ui.add(button).clicked() {
        actions.push(UiAction::Command(command));
    }
}
