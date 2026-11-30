//! The Open URL dialog (File > Open URL…, Ctrl+L or Cmd+L): a link to a
//! model on the web.

use egui::RichText;

use super::{UiAction, style};
use crate::remote;

/// The dialog's state, kept between frames.
#[derive(Debug, Default)]
pub struct UrlPrompt {
    pub open: bool,
    pub text: String,
    /// Focus the text field on the next frame (just opened).
    pub focus: bool,
}

impl UrlPrompt {
    /// Opens the dialog, with the clipboard's link if it holds one, else
    /// the last link typed.
    pub fn show(&mut self, clipboard: Option<String>) {
        if let Some(text) = clipboard.filter(|t| remote::is_url(t)) {
            self.text = text.trim().to_string();
        }
        self.open = true;
        self.focus = true;
    }
}

pub fn dialog(ctx: &egui::Context, p: &mut UrlPrompt, actions: &mut Vec<UiAction>) {
    if !p.open {
        return;
    }
    let mut submit = false;
    let mut cancel = false;
    let response = egui::Modal::new(egui::Id::unique("open_url")).show(ctx, |ui| {
        ui.set_width(460.0);
        ui.spacing_mut().item_spacing.y = 8.0;
        ui.label(
            RichText::new("Open URL")
                .size(16.0)
                .strong()
                .color(style::STRONG),
        );
        let formats = if cfg!(target_arch = "wasm32") {
            "A link to a .glb, .gltf or .usdz file."
        } else {
            "A link to a .glb, .gltf, .fbx or .usdz file."
        };
        ui.label(RichText::new(formats).color(style::MUTED));
        let edit = ui.add(
            egui::TextEdit::singleline(&mut p.text)
                .hint_text("https://…")
                .desired_width(f32::INFINITY),
        );
        if p.focus {
            edit.request_focus();
            p.focus = false;
        }
        let valid = remote::is_url(&p.text);
        if edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) && valid {
            submit = true;
        }
        if !valid && !p.text.trim().is_empty() {
            ui.label(
                RichText::new("Links start with https:// or http://")
                    .small()
                    .color(style::WARN),
            );
        }
        ui.separator();
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui.add_enabled(valid, egui::Button::new("Open")).clicked() {
                submit = true;
            }
            if ui.button("Cancel").clicked() {
                cancel = true;
            }
        });
    });
    if submit {
        p.open = false;
        actions.push(UiAction::OpenUrl);
    } else if cancel || response.should_close() {
        p.open = false;
    }
}
