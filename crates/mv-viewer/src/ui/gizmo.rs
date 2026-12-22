//! The axis gizmo in the bottom-right corner of the 3D view: the world X, Y
//! and Z axes as the camera sees them. Clicking an axis end looks along it.

use egui::{Align2, Color32, FontId, Pos2, Rect, Sense, Stroke, Vec2};
use glam::Vec3;

use super::{UiAction, style};
use crate::camera::Axis;

/// The camera's orientation, in world space.
#[derive(Debug, Clone, Copy)]
pub struct GizmoView {
    pub right: Vec3,
    pub up: Vec3,
    /// From the target towards the eye.
    pub back: Vec3,
}

/// Size of the gizmo's square, in points.
pub const SIZE: f32 = 104.0;
const ARM: f32 = 36.0;
const BUBBLE: f32 = 10.0;
const NEG_BUBBLE: f32 = 7.0;

struct End {
    axis: Axis,
    positive: bool,
    pos: Pos2,
    /// Towards the viewer is positive.
    depth: f32,
}

/// Draws the gizmo with its top-right corner at `top_right`.
pub fn show(ctx: &egui::Context, top_right: Pos2, view: &GizmoView, actions: &mut Vec<UiAction>) {
    let rect = Rect::from_min_size(top_right - Vec2::new(SIZE, 0.0), Vec2::splat(SIZE));
    egui::Area::new(egui::Id::unique("axis_gizmo"))
        .fade_in(false)
        .fixed_pos(rect.min)
        .order(egui::Order::Foreground)
        .show(ctx, |ui| {
            let (rect, response) = ui.allocate_exact_size(Vec2::splat(SIZE), Sense::click());
            let c = rect.center();
            let mut ends: Vec<End> = [(Axis::X, Vec3::X), (Axis::Y, Vec3::Y), (Axis::Z, Vec3::Z)]
                .into_iter()
                .flat_map(|(axis, dir)| {
                    [(axis, true, dir), (axis, false, -dir)].map(|(axis, positive, d)| End {
                        axis,
                        positive,
                        pos: c + Vec2::new(d.dot(view.right), -d.dot(view.up)) * ARM,
                        depth: d.dot(view.back),
                    })
                })
                .collect();
            // Far ends first, so near ones are drawn on top.
            ends.sort_by(|a, b| a.depth.total_cmp(&b.depth));

            // The end under the pointer: the nearest to the viewer wins.
            let hovered = response
                .hover_pos()
                .and_then(|p| ends.iter().rposition(|e| e.pos.distance(p) <= BUBBLE + 2.0));

            let painter = ui.painter();
            if response.hovered() {
                painter.circle_filled(c, SIZE / 2.0 - 2.0, Color32::from_white_alpha(14));
            }
            for (i, e) in ends.iter().enumerate() {
                let colour = colour(e.axis);
                let hot = hovered == Some(i);
                // Fade ends that point away from the viewer.
                let fade = 0.55 + 0.45 * (e.depth * 0.5 + 0.5);
                if e.positive {
                    painter.line_segment([c, e.pos], Stroke::new(2.0, colour.gamma_multiply(fade)));
                    let r = if hot { BUBBLE + 1.5 } else { BUBBLE };
                    painter.circle_filled(e.pos, r, colour.gamma_multiply(fade));
                    if hot {
                        painter.circle_stroke(e.pos, r, Stroke::new(1.5, style::ON_VIEW));
                    }
                    painter.text(
                        e.pos,
                        Align2::CENTER_CENTER,
                        name(e.axis),
                        FontId::proportional(11.0),
                        Color32::from_rgb(20, 22, 26),
                    );
                } else {
                    let r = if hot { NEG_BUBBLE + 1.5 } else { NEG_BUBBLE };
                    painter.circle_filled(e.pos, r, colour.gamma_multiply(0.30 * fade));
                    painter.circle_stroke(
                        e.pos,
                        r,
                        Stroke::new(
                            1.2,
                            if hot {
                                style::ON_VIEW
                            } else {
                                colour.gamma_multiply(fade)
                            },
                        ),
                    );
                }
            }

            if let Some(i) = hovered {
                let e = &ends[i];
                let tip = format!(
                    "View from {}{} ({})",
                    if e.positive { "+" } else { "−" },
                    name(e.axis),
                    side(e.axis, e.positive)
                );
                let response = response.on_hover_text_at_pointer(tip);
                if response.clicked() {
                    actions.push(UiAction::LookFrom(e.axis, e.positive));
                }
            }
        });
}

fn colour(axis: Axis) -> Color32 {
    match axis {
        Axis::X => style::AXIS_X,
        Axis::Y => style::AXIS_Y,
        Axis::Z => style::AXIS_Z,
    }
}

fn name(axis: Axis) -> &'static str {
    match axis {
        Axis::X => "X",
        Axis::Y => "Y",
        Axis::Z => "Z",
    }
}

/// glTF's axes: +Y up, +Z front, +X right (of the model, seen from front).
fn side(axis: Axis, positive: bool) -> &'static str {
    match (axis, positive) {
        (Axis::X, true) => "right",
        (Axis::X, false) => "left",
        (Axis::Y, true) => "top",
        (Axis::Y, false) => "bottom",
        (Axis::Z, true) => "front",
        (Axis::Z, false) => "back",
    }
}
