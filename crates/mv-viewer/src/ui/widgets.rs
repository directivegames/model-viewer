//! Small building blocks for the UI: cards, switches, key toggles, keycaps,
//! chips.

use egui::{Color32, CornerRadius, Rect, Response, RichText, Sense, Stroke, StrokeKind, Ui};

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
    let look = style::look(ui.ctx());
    egui::Frame::new()
        .fill(look.card)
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
                            .color(look.muted),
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
    let look = style::look(ui.ctx());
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
        let track = lerp_colour(off, look.link, t);
        let knob = lerp_colour(look.knob, look.knob_on, t);
        let track = if response.hovered() {
            track.blend(look.hover)
        } else {
            track
        };
        let r = rect.height() / 2.0;
        ui.painter()
            .rect(rect, r, track, Stroke::NONE, StrokeKind::Inside);
        let x = egui::lerp((rect.left() + r)..=(rect.right() - r), t);
        ui.painter()
            .circle_filled(egui::pos2(x, rect.center().y), r - 3.0, knob);
    }
    response
}

/// A key name drawn like a key.
pub fn keycap(ui: &mut Ui, key: &str) {
    let look = style::look(ui.ctx());
    egui::Frame::new()
        .stroke(Stroke::new(1.0, look.chip_border))
        .fill(look.chip)
        .corner_radius(CornerRadius::same(4))
        .inner_margin(egui::Margin::symmetric(5, 1))
        .show(ui, |ui| {
            ui.label(RichText::new(key).monospace().size(11.0).color(look.muted));
        });
}

/// A setting shown as its name and hotkey; lit with the accent colour when
/// on, and clicking flips it.
pub fn key_toggle(ui: &mut Ui, label: &str, key: &str, on: &mut bool) -> Response {
    let mut response = key_button(ui, label, key, *on, 0.0, Color32::TRANSPARENT);
    if response.clicked() {
        *on = !*on;
        response.mark_changed();
    }
    response
}

/// A button like [`key_toggle`] for a setting with more than two states:
/// drawn on or off, the caller acts on its click.
pub fn key_state(ui: &mut Ui, label: &str, key: &str, on: bool) -> Response {
    key_button(ui, label, key, on, 0.0, Color32::TRANSPARENT)
}

/// The width of a [`key_toggle`] / [`key_state`] button.
pub fn key_button_width(ui: &Ui, label: &str, key: &str) -> f32 {
    let painter = ui.painter();
    let label = painter.layout_no_wrap(
        label.to_string(),
        egui::FontId::proportional(13.0),
        Color32::WHITE,
    );
    let key = painter.layout_no_wrap(
        key.to_string(),
        egui::FontId::monospace(11.0),
        Color32::WHITE,
    );
    // As in `key_button`: padding, gap, keycap padding.
    9.0 * 2.0 + label.size().x + 7.0 + key.size().x + 4.0 * 2.0
}

/// A button showing `label` and its hotkey as a keycap, centred in at least
/// `min_width`; filled with the accent colour when `on`, else with
/// `off_fill`. One measured widget with an ID from `label` (not egui's
/// automatic IDs, which repeat for widgets allocated this way and made a
/// click flip two neighbours).
fn key_button(
    ui: &mut Ui,
    label: &str,
    key: &str,
    on: bool,
    min_width: f32,
    off_fill: Color32,
) -> Response {
    let look = style::look(ui.ctx());
    let enabled = ui.is_enabled();
    let (text, key_text, key_stroke, fill) = if on {
        (
            look.strong,
            look.link,
            look.link.gamma_multiply(0.7),
            look.selection,
        )
    } else {
        (look.muted, look.muted, look.chip_border, off_fill)
    };
    let dim = |c: Color32| if enabled { c } else { c.gamma_multiply(0.45) };
    let painter = ui.painter();
    let label_galley =
        painter.layout_no_wrap(label.to_string(), egui::FontId::proportional(13.0), text);
    let key_galley =
        painter.layout_no_wrap(key.to_string(), egui::FontId::monospace(11.0), key_text);
    let pad = egui::vec2(9.0, 5.0);
    let key_pad = egui::vec2(4.0, 1.0);
    let gap = 7.0;
    let key_size = key_galley.size() + key_pad * 2.0;
    let content = label_galley.size().x + gap + key_size.x;
    let size = egui::vec2(
        (pad.x * 2.0 + content).max(min_width),
        label_galley.size().y.max(key_size.y) + pad.y * 2.0,
    );
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    let id = ui.scope_id().with(("key_button", label));
    let response = ui.interact(rect, id, Sense::click());
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, enabled, on, label));
    if ui.is_rect_visible(rect) {
        let fill = match (response.hovered() && enabled, on) {
            (true, true) => look.selection.blend(look.hover),
            (true, false) => off_fill.blend(look.hover),
            (false, _) => fill,
        };
        let painter = ui.painter();
        painter.rect_filled(rect, CornerRadius::same(6), dim(fill));
        let y = rect.center().y;
        let left = rect.center().x - content / 2.0;
        painter.galley(
            egui::pos2(left, y - label_galley.size().y / 2.0),
            label_galley,
            dim(text),
        );
        let key_rect = Rect::from_min_size(
            egui::pos2(left + content - key_size.x, y - key_size.y / 2.0),
            key_size,
        );
        painter.rect_stroke(
            key_rect,
            CornerRadius::same(3),
            Stroke::new(1.0, dim(key_stroke)),
            StrokeKind::Inside,
        );
        painter.galley(key_rect.min + key_pad, key_galley, dim(key_text));
    }
    response
}

/// A label / value row: muted label, value on the right.
pub fn property(ui: &mut Ui, label: &str, value: impl Into<RichText>) {
    let look = style::look(ui.ctx());
    ui.horizontal(|ui| {
        ui.label(RichText::new(label).color(look.muted));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.add(egui::Label::new(value.into().color(look.text)).truncate());
        });
    });
}

/// A small rounded tag with a coloured dot. One widget (measured before it
/// is placed), so a row of chips wraps.
pub fn chip(ui: &mut Ui, text: &str, dot: Color32) -> Response {
    let look = style::look(ui.ctx());
    let galley = ui.painter().layout_no_wrap(
        text.to_string(),
        egui::FontId::proportional(11.5),
        look.text,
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
            look.chip.blend(look.hover)
        } else {
            look.chip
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
            look.text,
        );
    }
    response
}

/// A full-width segmented control: one button per option with its hotkey,
/// the chosen one filled with the accent colour.
pub fn segmented<T: PartialEq + Copy>(ui: &mut Ui, value: &mut T, options: &[(T, &str, &str)]) {
    let look = style::look(ui.ctx());
    let n = options.len() as f32;
    let gap = 2.0;
    let width = (ui.available_width() - gap * (n - 1.0)) / n;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = gap;
        for &(v, label, key) in options {
            let off = look.chip;
            if key_button(ui, label, key, *value == v, width, off).clicked() {
                *value = v;
            }
        }
    });
}

fn lerp_colour(a: Color32, b: Color32, t: f32) -> Color32 {
    let l = |x: u8, y: u8| (f32::from(x) + (f32::from(y) - f32::from(x)) * t).round() as u8;
    Color32::from_rgb(l(a.r(), b.r()), l(a.g(), b.g()), l(a.b(), b.b()))
}
