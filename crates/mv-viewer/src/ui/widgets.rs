//! Small building blocks for the panel: cards, switches, keycaps, chips.

use egui::{Color32, CornerRadius, Response, RichText, Sense, Stroke, StrokeKind, Ui};

use super::style;

/// A card with a collapsible title row; open by default unless `open` is
/// false. Remembers its state per `title`.
pub fn card<R>(ui: &mut Ui, title: &str, open: bool, add: impl FnOnce(&mut Ui) -> R) {
    card_with_state(ui, title, title, open, add);
}

/// A card whose open/closed state is remembered per `state_key`: a new key
/// starts again from `open` (e.g. to open the card once when it needs
/// attention).
pub fn card_with_state<R>(
    ui: &mut Ui,
    title: &str,
    state_key: impl std::hash::Hash + std::fmt::Debug,
    open: bool,
    add: impl FnOnce(&mut Ui) -> R,
) {
    egui::Frame::new()
        .fill(style::CARD)
        .corner_radius(CornerRadius::same(8))
        .inner_margin(egui::Margin::symmetric(12, 10))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            let id = ui.make_persistent_id(("card", state_key));
            egui::collapsing_header::CollapsingState::load_with_default_open(ui.ctx(), id, open)
                .show_header(ui, |ui| {
                    ui.label(
                        RichText::new(title.to_uppercase())
                            .size(11.5)
                            .strong()
                            .color(style::MUTED),
                    );
                })
                .body(|ui| {
                    ui.add_space(2.0);
                    add(ui);
                });
        });
}

/// An on/off switch.
pub fn switch(ui: &mut Ui, on: &mut bool) -> Response {
    let size = egui::vec2(32.0, 18.0);
    let (rect, mut response) = ui.allocate_exact_size(size, Sense::click());
    if response.clicked() {
        *on = !*on;
        response.mark_changed();
    }
    response
        .widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, ui.is_enabled(), *on, ""));
    if ui.is_rect_visible(rect) {
        let t = ui.ctx().animate_bool_responsive(response.id, *on);
        let off = ui.visuals().widgets.inactive.bg_fill;
        let track = lerp_colour(off, style::ACCENT, t);
        let track = if response.hovered() {
            track.gamma_multiply(1.15)
        } else {
            track
        };
        let r = rect.height() / 2.0;
        ui.painter()
            .rect(rect, r, track, Stroke::NONE, StrokeKind::Inside);
        let x = egui::lerp((rect.left() + r)..=(rect.right() - r), t);
        ui.painter()
            .circle_filled(egui::pos2(x, rect.center().y), r - 3.0, style::STRONG);
    }
    response
}

/// A row with a label on the left and, on the right, a keyboard hint and a
/// switch.
pub fn switch_row(ui: &mut Ui, label: &str, key: &str, on: &mut bool) -> Response {
    ui.horizontal(|ui| {
        ui.label(label);
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let r = switch(ui, on);
            keycap(ui, key);
            r
        })
        .inner
    })
    .inner
}

/// A key name drawn like a key.
pub fn keycap(ui: &mut Ui, key: &str) {
    egui::Frame::new()
        .stroke(Stroke::new(1.0, Color32::from_rgb(66, 73, 86)))
        .fill(Color32::from_rgb(40, 44, 52))
        .corner_radius(CornerRadius::same(4))
        .inner_margin(egui::Margin::symmetric(5, 1))
        .show(ui, |ui| {
            ui.label(
                RichText::new(key)
                    .monospace()
                    .size(11.0)
                    .color(style::MUTED),
            );
        });
}

/// A label / value row: muted label, value on the right.
pub fn property(ui: &mut Ui, label: &str, value: impl Into<RichText>) {
    ui.horizontal(|ui| {
        ui.label(RichText::new(label).color(style::MUTED));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.add(egui::Label::new(value.into().color(style::TEXT)).truncate());
        });
    });
}

/// A big number with a small label under it.
pub fn stat_tile(ui: &mut Ui, label: &str, value: &str, width: f32) {
    egui::Frame::new()
        .fill(Color32::from_rgb(28, 31, 37))
        .corner_radius(CornerRadius::same(6))
        .inner_margin(egui::Margin::symmetric(10, 8))
        .show(ui, |ui| {
            ui.set_width(width - 20.0);
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 1.0;
                ui.label(
                    RichText::new(value)
                        .size(18.0)
                        .strong()
                        .color(style::STRONG),
                );
                ui.label(RichText::new(label).size(11.0).color(style::MUTED));
            });
        });
}

/// A small rounded tag with a coloured dot. One widget (measured before it
/// is placed), so a row of chips wraps.
pub fn chip(ui: &mut Ui, text: &str, dot: Color32) -> Response {
    let galley = ui.painter().layout_no_wrap(
        text.to_string(),
        egui::FontId::proportional(11.5),
        style::TEXT,
    );
    let pad = egui::vec2(8.0, 3.0);
    let dot_w = 11.0;
    let size = egui::vec2(
        pad.x * 2.0 + dot_w + galley.size().x,
        pad.y * 2.0 + galley.size().y,
    );
    let (rect, response) = ui.allocate_exact_size(size, Sense::hover());
    if ui.is_rect_visible(rect) {
        let fill = if response.hovered() {
            Color32::from_rgb(52, 58, 69)
        } else {
            Color32::from_rgb(42, 47, 56)
        };
        let painter = ui.painter();
        painter.rect_filled(rect, CornerRadius::same(10), fill);
        painter.circle_filled(
            egui::pos2(rect.left() + pad.x + 3.0, rect.center().y),
            3.0,
            dot,
        );
        painter.galley(
            egui::pos2(rect.left() + pad.x + dot_w, rect.top() + pad.y),
            galley,
            style::TEXT,
        );
    }
    response
}

/// A full-width segmented control: one button per option, the chosen one
/// filled with the accent colour.
pub fn segmented<T: PartialEq + Copy>(ui: &mut Ui, value: &mut T, options: &[(T, &str, &str)]) {
    let n = options.len() as f32;
    let gap = 2.0;
    let width = (ui.available_width() - gap * (n - 1.0)) / n;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = gap;
        for &(v, label, hint) in options {
            let selected = *value == v;
            let text =
                RichText::new(label).color(if selected { style::STRONG } else { style::TEXT });
            let mut button = egui::Button::new(text).min_size(egui::vec2(width, 26.0));
            if selected {
                button = button.fill(style::ACCENT.gamma_multiply(0.8));
            }
            if ui.add(button).on_hover_text(hint).clicked() {
                *value = v;
            }
        }
    });
}

fn lerp_colour(a: Color32, b: Color32, t: f32) -> Color32 {
    let l = |x: u8, y: u8| (f32::from(x) + (f32::from(y) - f32::from(x)) * t).round() as u8;
    Color32::from_rgb(l(a.r(), b.r()), l(a.g(), b.g()), l(a.b(), b.b()))
}
