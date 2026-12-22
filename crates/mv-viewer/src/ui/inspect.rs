//! The card at the top right of the view describing the part clicked in
//! the view (or the node picked in the hierarchy).

use egui::text::{LayoutJob, TextWrapping};
use egui::{CornerRadius, FontId, Pos2, Rect, RichText};

use super::style;

const WIDTH: f32 = 250.0;

/// What the card shows.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct InspectView {
    /// What was picked: "Part" (a draw) or "Node".
    pub kind: &'static str,
    /// Its node's name.
    pub title: String,
    /// Label and value rows.
    pub rows: Vec<(&'static str, String)>,
}

/// Draws the card with its top-right corner at `corner`; returns where it
/// is.
pub fn show(ctx: &egui::Context, corner: Pos2, v: &InspectView) -> Rect {
    let look = style::look(ctx);
    egui::Area::new(egui::Id::unique("inspect"))
        .fade_in(false)
        .pivot(egui::Align2::RIGHT_TOP)
        .fixed_pos(corner)
        .order(egui::Order::Middle)
        .interactable(false)
        .show(ctx, |ui| {
            egui::Frame::new()
                .fill(look.overlay)
                .corner_radius(CornerRadius::same(8))
                .inner_margin(egui::Margin::symmetric(10, 8))
                .show(ui, |ui| {
                    ui.set_width(WIDTH);
                    ui.spacing_mut().item_spacing.y = 3.0;
                    ui.label(
                        RichText::new(v.kind.to_uppercase())
                            .size(11.5)
                            .strong()
                            .color(look.muted),
                    );
                    ui.label(truncated(ui, &v.title, 14.5, look.strong, WIDTH));
                    ui.add_space(2.0);
                    egui::Grid::new("inspect_rows")
                        .num_columns(2)
                        .spacing([10.0, 2.0])
                        .show(ui, |ui| {
                            for (label, value) in &v.rows {
                                ui.label(RichText::new(*label).color(look.muted));
                                ui.label(truncated(ui, value, 13.0, look.text, WIDTH - 90.0));
                                ui.end_row();
                            }
                        });
                    ui.add_space(2.0);
                    ui.label(
                        RichText::new("Esc or click empty space to clear")
                            .size(11.5)
                            .color(look.muted),
                    );
                });
        })
        .response
        .rect
}

/// A one-line label cut to `width` with an ellipsis.
fn truncated(
    ui: &egui::Ui,
    text: &str,
    size: f32,
    color: egui::Color32,
    width: f32,
) -> std::sync::Arc<egui::Galley> {
    let mut job = LayoutJob::simple_singleline(text.to_string(), FontId::proportional(size), color);
    job.wrap = TextWrapping::truncate_at_width(width);
    ui.painter().layout_job(job)
}
