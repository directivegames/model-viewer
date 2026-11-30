//! Updates: the button at the top right of the 3D view (only while an
//! update needs the user) and the updates dialog with the version, status, actions and settings. Help >
//! Check for updates opens the dialog too.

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
    /// The update installs when the app restarts (Windows: the setup runs).
    pub installs_on_restart: bool,
}

/// The update button with its top-right corner at `corner`, shown while an
/// update needs the user: available, downloading, installed (restart) or
/// failed. It opens the dialog.
/// Returns where the button is, while it is shown.
pub fn button(
    ctx: &egui::Context,
    corner: egui::Pos2,
    u: &UpdateView,
    show: &mut bool,
) -> Option<egui::Rect> {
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
        Status::Idle | Status::Checking | Status::UpToDate => return None,
    };
    let colour = match (&u.status, accent) {
        (_, true) => style::STRONG,
        (Status::Failed(_), _) => style::ERROR,
        _ => style::MUTED,
    };
    let fill = if accent {
        style::ACCENT.gamma_multiply(0.8)
    } else {
        style::OVERLAY
    };
    let button = egui::Button::new(RichText::new(text).color(colour))
        .fill(fill)
        .corner_radius(egui::CornerRadius::same(8))
        .min_size(egui::vec2(0.0, 28.0));
    let area = egui::Area::new(egui::Id::unique("update_button"))
        .fade_in(false)
        .pivot(egui::Align2::RIGHT_TOP)
        .fixed_pos(corner)
        .order(egui::Order::Middle)
        .show(ctx, |ui| {
            if ui.add(button).on_hover_text("Updates").clicked() {
                *show = true;
            }
        });
    Some(area.response.rect)
}

/// The updates dialog, while `show` is set; Close, Escape or a click
/// outside clears it.
pub fn dialog(ctx: &egui::Context, u: &UpdateView, show: &mut bool, actions: &mut Vec<UiAction>) {
    if !*show {
        return;
    }
    let response = egui::Modal::new(egui::Id::unique("updates_dialog")).show(ctx, |ui| {
        ui.set_width(300.0);
        ui.spacing_mut().item_spacing.y = 8.0;
        ui.label(
            RichText::new("Updates")
                .size(16.0)
                .strong()
                .color(style::STRONG),
        );
        body(ui, u, actions);
        ui.separator();
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.button("Close").clicked()
        })
        .inner
    });
    if response.inner || response.should_close() {
        *show = false;
    }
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
            let text = if u.installs_on_restart {
                format!("{} is downloaded. Restart to install it.", r.version)
            } else {
                format!("{} is installed. Restart to use it.", r.version)
            };
            ui.label(RichText::new(text).color(style::GOOD));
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
                .on_hover_text("Look for a new release every time the app starts")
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
