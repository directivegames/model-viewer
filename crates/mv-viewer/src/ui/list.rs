//! The lists over the 3D view (materials, textures): a titled, scrolling
//! panel of rows, one of which can be picked by clicking it or with
//! Up / Down.

use egui::{Color32, CornerRadius, Pos2, Rect, Response, RichText, Sense, Ui, vec2};

use super::style;

pub const WIDTH: f32 = 240.0;

/// The row picked in a list (clicked, or with Up / Down).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ListPick {
    pub selected: Option<usize>,
    /// Scroll the list to the selection (it moved by key).
    pub scroll: bool,
    /// The selection is not what the view highlights (the node tree was
    /// used last): drawn grey. Set by the viewer every frame.
    pub inactive: bool,
}

impl ListPick {
    /// Moves the selection `delta` rows in a list of `count`, stopping at
    /// the ends; with nothing selected, Down picks the first and Up the
    /// last.
    pub fn step(&mut self, count: usize, delta: i32) {
        if count == 0 {
            return;
        }
        let last = count as i64 - 1;
        self.selected = Some(match self.selected {
            None if delta > 0 => 0,
            None => last as usize,
            Some(i) => (i as i64 + i64::from(delta)).clamp(0, last) as usize,
        });
        self.scroll = true;
    }
}

/// Draws a list titled `title` with `count` rows of `row_height`, its
/// top-left corner at `corner`, at most `max_height` tall (it scrolls when
/// longer). `row` paints row `i` in its rect (picked or not) and returns
/// the row's response with any tooltip. Returns where the list is.
#[allow(clippy::too_many_arguments)]
pub fn show(
    ctx: &egui::Context,
    id: &str,
    title: &str,
    corner: Pos2,
    max_height: f32,
    count: usize,
    row_height: f32,
    pick: &mut ListPick,
    mut row: impl FnMut(&mut Ui, Rect, usize, bool, Response) -> Response,
) -> Rect {
    egui::Area::new(egui::Id::unique(id))
        .fade_in(false)
        .fixed_pos(corner)
        .order(egui::Order::Middle)
        .show(ctx, |ui| {
            // The area offers last frame's size; room for every row.
            ui.set_max_height(max_height);
            egui::Frame::new()
                .fill(style::OVERLAY)
                .corner_radius(CornerRadius::same(8))
                .inner_margin(egui::Margin::symmetric(6, 7))
                .show(ui, |ui| {
                    ui.set_width(WIDTH);
                    ui.spacing_mut().item_spacing.y = 4.0;
                    ui.horizontal(|ui| {
                        ui.add_space(4.0);
                        ui.label(RichText::new(title).size(11.5).strong().color(style::MUTED));
                        ui.label(
                            RichText::new(count.to_string())
                                .size(11.5)
                                .color(style::MUTED),
                        );
                    });
                    // Header and margins take about 40 points.
                    let rows_height = (max_height - 40.0).max(row_height * 3.0);
                    ui.spacing_mut().item_spacing.y = 0.0;
                    egui::ScrollArea::vertical()
                        .max_height(rows_height)
                        .auto_shrink([false, true])
                        .show(ui, |ui| {
                            for i in 0..count {
                                let selected = pick.selected == Some(i);
                                let width = ui.available_width();
                                let (rect, response) =
                                    ui.allocate_exact_size(vec2(width, row_height), Sense::click());
                                if ui.is_rect_visible(rect) {
                                    let fill = if selected && pick.inactive {
                                        style::INACTIVE_SELECTION
                                    } else if selected {
                                        style::ACCENT.gamma_multiply(0.55)
                                    } else if response.hovered() {
                                        Color32::from_white_alpha(14)
                                    } else {
                                        Color32::TRANSPARENT
                                    };
                                    ui.painter().rect_filled(rect, CornerRadius::same(5), fill);
                                }
                                let r = row(ui, rect, i, selected, response);
                                if selected && pick.scroll {
                                    r.scroll_to_me(None);
                                }
                                if r.clicked() {
                                    pick.selected = (!selected).then_some(i);
                                }
                            }
                            pick.scroll = false;
                        });
                });
        })
        .response
        .rect
}

/// "1 draw", "1,200 triangles".
pub fn plural(n: usize, what: &str) -> String {
    let n_text = super::thousands(n);
    if n == 1 {
        format!("{n_text} {what}")
    } else {
        format!("{n_text} {what}s")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arrow_keys_step_and_stop_at_the_ends() {
        let mut p = ListPick::default();
        p.step(3, 1);
        assert_eq!(p.selected, Some(0));
        assert!(p.scroll);
        p.step(3, 1);
        p.step(3, 1);
        p.step(3, 1);
        assert_eq!(p.selected, Some(2));
        p.step(3, -5);
        assert_eq!(p.selected, Some(0));
        let mut p = ListPick::default();
        p.step(3, -1);
        assert_eq!(p.selected, Some(2));
        let mut p = ListPick::default();
        p.step(0, 1);
        assert_eq!(p.selected, None);
    }

    #[test]
    fn plurals() {
        assert_eq!(plural(1, "draw"), "1 draw");
        assert_eq!(plural(1200, "triangle"), "1,200 triangles");
    }
}
