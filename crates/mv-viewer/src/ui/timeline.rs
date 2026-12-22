//! The animation bar at the bottom of the 3D view: play/pause, clip,
//! scrubber, time and speed.

use egui::{Align2, CornerRadius, Rect, RichText};

use super::{Clip, ModelSummary, style};
use crate::viewer::AnimState;

/// Gap between the bar and the bottom of the view, in points.
const MARGIN: f32 = 14.0;
const MAX_WIDTH: f32 = 820.0;

/// Draws the bar; returns where it is (`None` when the view is too narrow).
pub fn show(
    ctx: &egui::Context,
    view: Rect,
    model: &ModelSummary,
    a: &mut AnimState,
) -> Option<Rect> {
    let look = style::look(ctx);
    let width = (view.width() - 2.0 * MARGIN).min(MAX_WIDTH);
    if width < 260.0 {
        return None;
    }
    let shown = egui::Area::new(egui::Id::unique("timeline"))
        .fade_in(false)
        .pivot(Align2::CENTER_BOTTOM)
        .fixed_pos(egui::pos2(view.center().x, view.bottom() - MARGIN))
        .order(egui::Order::Middle)
        .show(ctx, |ui| {
            egui::Frame::new()
                .fill(look.overlay)
                .corner_radius(CornerRadius::same(10))
                .inner_margin(egui::Margin::symmetric(10, 7))
                .show(ui, |ui| {
                    ui.set_width(width - 20.0);
                    ui.horizontal(|ui| bar(ui, model, a));
                });
        });
    Some(shown.response.rect)
}

fn bar(ui: &mut egui::Ui, model: &ModelSummary, a: &mut AnimState) {
    let look = style::look(ui.ctx());
    let label = |i: Option<usize>| match i {
        Some(i) => model.animations[i].name.clone(),
        None => "Rest pose".to_string(),
    };
    let clip = a.current.map(|i| &model.animations[i]);
    let duration = clip.map_or(0.0, |c| c.duration.max(0.0));

    // Play / pause.
    if ui
        .add_enabled_ui(a.current.is_some(), |ui| play_button(ui, a.playing))
        .inner
        .on_hover_text(if a.playing {
            "Pause (Space)"
        } else {
            "Play (Space)"
        })
        .clicked()
    {
        a.playing = !a.playing;
    }

    // Clip.
    let before = a.current;
    egui::ComboBox::from_id_salt("timeline_clip")
        .selected_text(RichText::new(label(a.current)).color(look.text))
        .width(150.0)
        .truncate()
        .show_ui(ui, |ui| {
            let options = std::iter::once(None).chain((0..model.animations.len()).map(Some));
            let items: Vec<(Option<usize>, egui::Response)> = options
                .map(|o| (o, ui.selectable_value(&mut a.current, o, label(o))))
                .collect();
            // Arrow keys move focus from the focused item. Focus the clip
            // shown when the list opens, so they move from there and not
            // from the top of the list.
            let focused = ui.memory(|m| m.focused());
            let in_list = items.iter().any(|(_, r)| Some(r.id) == focused);
            if !in_list && let Some((_, r)) = items.iter().find(|(o, _)| *o == before) {
                r.request_focus();
                r.scroll_to_me(None);
            }
            // A mouse click closes the list by itself; Enter on the focused
            // item only selects it.
            if items.iter().any(|(_, r)| r.changed()) {
                ui.close();
            }
        });
    if a.current != before {
        a.time = 0.0;
        a.dirty = true;
        a.playing = a.current.is_some();
    }

    // Scrubber, then time, frame and speed on the right.
    let time_w = 96.0;
    let frame_w = 76.0;
    let speed_w = 52.0;
    let gaps = 3.0 * ui.spacing().item_spacing.x;
    let slider_w = (ui.available_width() - time_w - frame_w - speed_w - gaps).max(40.0);
    ui.spacing_mut().slider_width = slider_w;
    let scrub = ui.add_enabled(
        a.current.is_some(),
        egui::Slider::new(&mut a.time, 0.0..=duration.max(0.001)).show_value(false),
    );
    if scrub.changed() {
        a.dirty = true;
    }
    ui.add_sized(
        [time_w, 20.0],
        egui::Label::new(
            RichText::new(format!("{:>5.2} / {:<5.2}s", a.time, duration))
                .monospace()
                .color(look.text),
        ),
    );
    // Fixed width so the bar does not shift as the digits change.
    let frames = match clip {
        Some(c) => format!("{:>4} / {:<4}", c.frame_at(a.time), c.frames()),
        None => format!("{:^11}", "-"),
    };
    let frame_label = ui.add_sized(
        [frame_w, 20.0],
        egui::Label::new(RichText::new(frames).monospace().color(look.text)),
    );
    if clip.is_some() {
        frame_label.on_hover_text(format!(
            "Frame / last frame at {} fps. Left / Right step a frame while paused.",
            Clip::FPS
        ));
    }
    ui.add_sized(
        [speed_w, 22.0],
        egui::DragValue::new(&mut a.speed)
            .range(0.1..=4.0)
            .speed(0.01)
            .fixed_decimals(2)
            .suffix("×"),
    )
    .on_hover_text("Playback speed: drag or type (0.1–4×)");
}

/// The play / pause button, with the icon drawn as shapes (the default
/// fonts have no media symbols).
fn play_button(ui: &mut egui::Ui, playing: bool) -> egui::Response {
    let look = style::look(ui.ctx());
    let (rect, response) = ui.allocate_exact_size(egui::vec2(30.0, 24.0), egui::Sense::click());
    if ui.is_rect_visible(rect) {
        let fill = if !ui.is_enabled() {
            ui.visuals().widgets.inactive.bg_fill
        } else if response.hovered() {
            look.accent_hover
        } else {
            look.accent
        };
        let painter = ui.painter();
        painter.rect_filled(rect, CornerRadius::same(6), fill);
        let c = rect.center();
        let ink = if ui.is_enabled() {
            look.on_accent
        } else {
            look.muted
        };
        if playing {
            for dx in [-3.5, 3.5] {
                painter.rect_filled(
                    Rect::from_center_size(c + egui::vec2(dx, 0.0), egui::vec2(3.5, 11.0)),
                    CornerRadius::same(1),
                    ink,
                );
            }
        } else {
            let pts = vec![
                c + egui::vec2(-4.0, -6.0),
                c + egui::vec2(6.0, 0.0),
                c + egui::vec2(-4.0, 6.0),
            ];
            painter.add(egui::Shape::convex_polygon(pts, ink, egui::Stroke::NONE));
        }
    }
    response
}
