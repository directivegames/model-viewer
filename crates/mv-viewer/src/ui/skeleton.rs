//! The skeleton overlay (B): each bone as a tapered shape from the joint it
//! hangs from to its joint, and each joint as a dot, drawn over the 3D view
//! (always on top, so bones inside the mesh show).

use egui::{Color32, Pos2, Rect, Shape, Stroke, pos2, vec2};
use glam::{Mat4, Vec3};

use super::style;

const BONE_FILL: Color32 = Color32::from_rgba_premultiplied(30, 125, 140, 170);
const BONE_EDGE: Color32 = style::ACCENT_STRONG;
const JOINT: Color32 = Color32::from_rgb(244, 246, 248);
const SHADOW: Color32 = Color32::from_rgba_premultiplied(0, 0, 0, 150);
const JOINT_RADIUS: f32 = 3.0;

/// Draws the joints at `positions` (world space; `parents` from
/// [`crate::skeleton::Skeleton`]) as seen through `view_proj` in `rect`.
pub fn show(
    ctx: &egui::Context,
    rect: Rect,
    view_proj: Mat4,
    positions: &[Vec3],
    parents: &[Option<usize>],
) {
    let painter = ctx
        .layer_painter(egui::LayerId::new(
            egui::Order::Background,
            egui::Id::unique("skeleton"),
        ))
        .with_clip_rect(rect);
    let screen: Vec<Option<Pos2>> = positions
        .iter()
        .map(|&p| project(view_proj, rect, p))
        .collect();
    for (i, parent) in parents.iter().enumerate() {
        let from = parent.and_then(|p| screen.get(p).copied().flatten());
        if let (Some(a), Some(Some(b))) = (from, screen.get(i))
            && let Some(points) = bone(a, *b)
        {
            // A dark outline first, so bones stand out on light meshes too.
            painter.add(Shape::closed_line(points.clone(), Stroke::new(3.5, SHADOW)));
            painter.add(Shape::convex_polygon(
                points,
                BONE_FILL,
                Stroke::new(1.2, BONE_EDGE),
            ));
        }
    }
    for (i, p) in screen.iter().enumerate() {
        let Some(p) = *p else { continue };
        // Root joints a little larger.
        let root = parents.get(i).is_some_and(Option::is_none);
        let r = if root {
            JOINT_RADIUS + 1.5
        } else {
            JOINT_RADIUS
        };
        painter.circle(p, r + 1.0, SHADOW, Stroke::NONE);
        painter.circle(p, r, JOINT, Stroke::new(1.0, BONE_EDGE));
    }
}

/// A bone from `from` (the parent joint) to `to`: a thin diamond, widest a
/// fifth of the way along, so its direction shows. `None` when too short to
/// draw.
fn bone(from: Pos2, to: Pos2) -> Option<Vec<Pos2>> {
    let d = to - from;
    let len = d.length();
    if len < 1.0 {
        return None;
    }
    let dir = d / len;
    let side = vec2(-dir.y, dir.x) * (len * 0.1).clamp(1.5, 7.0);
    let wide = from + d * 0.2;
    Some(vec![from, wide + side, to, wide - side])
}

/// Where world point `p` lands in `rect`, or `None` behind the camera.
fn project(view_proj: Mat4, rect: Rect, p: Vec3) -> Option<Pos2> {
    let clip = view_proj * p.extend(1.0);
    if clip.w <= 1e-6 {
        return None;
    }
    let ndc = clip.truncate() / clip.w;
    Some(pos2(
        rect.left() + (ndc.x * 0.5 + 0.5) * rect.width(),
        rect.top() + (0.5 - ndc.y * 0.5) * rect.height(),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn projects_into_the_rect() {
        let rect = Rect::from_min_size(pos2(10.0, 20.0), vec2(200.0, 100.0));
        let centre = project(Mat4::IDENTITY, rect, Vec3::ZERO).unwrap();
        assert_eq!(centre, pos2(110.0, 70.0));
        let top_right = project(Mat4::IDENTITY, rect, Vec3::new(1.0, 1.0, 0.0)).unwrap();
        assert_eq!(top_right, pos2(210.0, 20.0));
        let behind = Mat4::from_cols_array(&[
            1.0, 0.0, 0.0, 0.0, //
            0.0, 1.0, 0.0, 0.0, //
            0.0, 0.0, 1.0, -1.0, //
            0.0, 0.0, 0.0, 0.0,
        ]);
        assert_eq!(project(behind, rect, Vec3::new(0.0, 0.0, 1.0)), None);
    }

    #[test]
    fn bones_point_from_parent_to_child() {
        assert!(bone(pos2(0.0, 0.0), pos2(0.5, 0.0)).is_none());
        let points = bone(pos2(0.0, 0.0), pos2(100.0, 0.0)).unwrap();
        assert_eq!(
            points,
            [
                pos2(0.0, 0.0),
                pos2(20.0, 7.0),
                pos2(100.0, 0.0),
                pos2(20.0, -7.0)
            ]
        );
    }
}
