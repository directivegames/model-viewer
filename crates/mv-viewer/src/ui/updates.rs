//! Updates: the toolbar button and its popup with the version, status,
//! actions and settings.

use egui::{RichText, Ui};

use super::widgets::switch;
use super::{UiAction, style};
use crate::update::Status;

/// What the UI shows about updates (window mode only).
pub struct UpdateView {
    pub current: String,
    pub status: Status,
    pub auto_check: bool,
    /// Why this copy cannot install updates itself (a development build).
    pub cannot_install: Option<String>,
}

/// The toolbar's update button: the version when there is nothing to do,
/// otherwise what is pending (accent-filled when it needs the user). It
/// opens a popup with the status, the actions and the settings.
/// `open` opens the popup (after Help > Check for updates).
pub fn toolbar(ui: &mut Ui, u: &UpdateView, open: bool, actions: &mut Vec<UiAction>) {
    let (text, accent) = match &u.status {
        Status::Available(r) if u.cannot_install.is_none() => {
            (format!("Update to {}", r.version), true)
        }
        Status::Available(r) => (format!("{} available", r.version), true),
        Status::Downloading(_, done, total) => {
            (format!("Updating… {}", percent(*done, *total)), false)
        }
        Status::Installing(_) => ("Installing update…".to_string(), false),
        Status::Installed(r) => (format!("Restart for {}", r.version), true),
        Status::Failed(_) => ("Update failed".to_string(), false),
        Status::Checking => ("Checking…".to_string(), false),
        Status::Idle | Status::UpToDate => (format!("v{}", u.current), false),
    };
    let colour = match (&u.status, accent) {
        (_, true) => style::STRONG,
        (Status::Failed(_), _) => style::ERROR,
        _ => style::MUTED,
    };
    let mut button = egui::Button::new(RichText::new(text).color(colour));
    if accent {
        button = button.fill(style::ACCENT.gamma_multiply(0.8));
    }
    let response = ui.add(button).on_hover_text("Updates");
    if open {
        egui::Popup::open_id(ui.ctx(), egui::Popup::default_response_id(&response));
    }
    egui::Popup::from_toggle_button_response(&response)
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
        .align(egui::RectAlign::BOTTOM_END)
        .width(270.0)
        .show(|ui| {
            ui.spacing_mut().item_spacing.y = 8.0;
            body(ui, u, actions);
        });
}

fn body(ui: &mut Ui, u: &UpdateView, actions: &mut Vec<UiAction>) {
    ui.horizontal(|ui| {
        ui.label(RichText::new("Model Viewer").color(style::MUTED));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.label(RichText::new(&u.current).color(style::TEXT));
        });
    });

    let busy = matches!(
        u.status,
        Status::Checking | Status::Downloading(..) | Status::Installing(_)
    );
    match &u.status {
        Status::Idle => {}
        Status::Checking => {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label("Checking for updates…");
            });
        }
        Status::UpToDate => {
            ui.label(RichText::new("You have the latest version.").color(style::GOOD));
        }
        Status::Available(r) => {
            ui.label(
                RichText::new(format!("Version {} is available.", r.version))
                    .color(style::INFO)
                    .strong(),
            );
            if let Some(why) = &u.cannot_install {
                ui.add(egui::Label::new(RichText::new(why).small().color(style::MUTED)).wrap());
            }
        }
        Status::Downloading(r, done, total) => {
            ui.label(format!("Downloading {}…", r.version));
            let fraction = if *total > 0 {
                *done as f32 / *total as f32
            } else {
                0.0
            };
            ui.add(
                egui::ProgressBar::new(fraction)
                    .desired_height(8.0)
                    .fill(style::ACCENT),
            );
            ui.label(
                RichText::new(format!(
                    "{:.1} of {:.1} MB",
                    *done as f64 / 1e6,
                    *total as f64 / 1e6
                ))
                .small()
                .color(style::MUTED),
            );
        }
        Status::Installing(r) => {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(format!("Installing {}…", r.version));
            });
        }
        Status::Installed(r) => {
            ui.label(
                RichText::new(format!("{} is installed. Restart to use it.", r.version))
                    .color(style::GOOD),
            );
        }
        Status::Failed(e) => {
            ui.add(
                egui::Label::new(RichText::new(format!("Update failed: {e}")).color(style::ERROR))
                    .wrap(),
            );
        }
    }

    ui.horizontal_wrapped(|ui| match &u.status {
        Status::Available(_) => {
            if u.cannot_install.is_none() && ui.button("Install").clicked() {
                actions.push(UiAction::InstallUpdate);
            }
            if ui.button("Release notes").clicked() {
                actions.push(UiAction::OpenReleasePage);
            }
            if ui
                .button("Skip")
                .on_hover_text("Do not offer this version again automatically")
                .clicked()
            {
                actions.push(UiAction::SkipUpdate);
            }
        }
        Status::Installed(_) => {
            if ui.button("Restart now").clicked() {
                actions.push(UiAction::RestartForUpdate);
            }
        }
        _ => {
            if ui
                .add_enabled(!busy, egui::Button::new("Check now"))
                .clicked()
            {
                actions.push(UiAction::CheckForUpdates);
            }
        }
    });

    ui.horizontal(|ui| {
        ui.label("Check automatically");
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let mut on = u.auto_check;
            if switch(ui, &mut on)
                .on_hover_text("Look for a new release at start, at most once a day")
                .changed()
            {
                actions.push(UiAction::SetAutoCheck(on));
            }
        });
    });
}

fn percent(done: u64, total: u64) -> String {
    match (done * 100).checked_div(total) {
        Some(p) => format!("{p}%"),
        None => format!("{:.1} MB", done as f64 / 1e6),
    }
}
