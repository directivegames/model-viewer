//! The skeleton overlay (B): each bone as a tapered shape from the joint it
//! hangs from to its joint, each joint as a dot, and optionally the joints'
//! names, drawn over the 3D view (always on top, so bones inside the mesh
//! show).

use egui::emath::GuiRounding;
use egui::{Color32, FontId, Pos2, Rect, Shape, Stroke, pos2, vec2};
use glam::{Mat4, Vec3};

use super::style;
use crate::skeleton::Skeleton;

const BONE_FILL: Color32 = Color32::from_rgba_premultiplied(30, 125, 140, 170);
const BONE_EDGE: Color32 = style::ACCENT_STRONG;
const JOINT: Color32 = Color32::from_rgb(244, 246, 248);
const SHADOW: Color32 = Color32::from_rgba_premultiplied(0, 0, 0, 150);
const NAME: Color32 = Color32::from_rgb(226, 230, 236);
/// The tag behind each name: solid enough to read on a white mesh.
const NAME_TAG: Color32 = Color32::from_rgba_premultiplied(16, 18, 22, 215);
const JOINT_RADIUS: f32 = 3.0;
/// Joint name sizes in points, zoomed out and zoomed in.
const MIN_LABEL: f32 = 11.0;
const MAX_LABEL: f32 = 22.0;

/// Draws the joints at `positions` (world space) as seen through
/// `view_proj` in `rect`, with their `names` if asked.
pub fn show(
    ctx: &egui::Context,
    rect: Rect,
    view_proj: Mat4,
    positions: &[Vec3],
    skeleton: &Skeleton,
    names: bool,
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
    let parents = &skeleton.parents;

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

    if !names {
        return;
    }
    // Names after every dot, so none hides under a joint. Each goes to the
    // first free spot around its joint, or to the right of it when all are
    // taken (overlapping: every name is drawn). They grow as the camera
    // zooms in.
    let lengths: Vec<f32> = parents
        .iter()
        .enumerate()
        .filter_map(|(i, p)| {
            let a = screen.get((*p)?).copied().flatten()?;
            let b = screen.get(i).copied().flatten()?;
            Some(a.distance(b))
        })
        .collect();
    let font = FontId::proportional(label_size(&lengths));
    let mut placed: Vec<Rect> = Vec::new();
    for (i, p) in screen.iter().enumerate() {
        let (Some(p), Some(name)) = (*p, skeleton.names.get(i)) else {
            continue;
        };
        let galley = painter.layout_no_wrap(name.clone(), font.clone(), NAME);
        // A dark tag behind the text, sized with it: crisp on any
        // background (a blurred halo is not, on white).
        let pad = vec2(0.3, 0.1) * font.size;
        let tag = place_tag(p, galley.size() + pad * 2.0, JOINT_RADIUS + 3.0, &placed);
        placed.push(tag);
        painter.rect_filled(tag, 0.25 * font.size, NAME_TAG);
        let at = (tag.min + pad).round_to_pixels(painter.pixels_per_point());
        painter.galley(at, galley, NAME);
    }
}

/// Where a name tag of `size` goes beside the joint at `joint`, `gap` away
/// from it: the first of right, left, above and below on either side that
/// overlaps no tag in `placed`, else the right (overlapping).
fn place_tag(joint: Pos2, size: egui::Vec2, gap: f32, placed: &[Rect]) -> Rect {
    use egui::Align2;
    // Above and below clear a tag on the joint's own row.
    let dy = size.y * 0.5 + 2.0;
    let spots = [
        (Align2::LEFT_CENTER, vec2(gap, 0.0)),
        (Align2::RIGHT_CENTER, vec2(-gap, 0.0)),
        (Align2::LEFT_BOTTOM, vec2(gap, -dy)),
        (Align2::LEFT_TOP, vec2(gap, dy)),
        (Align2::RIGHT_BOTTOM, vec2(-gap, -dy)),
        (Align2::RIGHT_TOP, vec2(-gap, dy)),
    ];
    let rects = spots.map(|(align, offset)| align.anchor_size(joint + offset, size));
    rects
        .iter()
        .find(|r| !placed.iter().any(|p| p.expand(1.0).intersects(**r)))
        .copied()
        .unwrap_or(rects[0])
}

/// The name size in points for bones `lengths` long on screen: the median
/// bone's length sets it, so a zoomed-in skeleton gets larger names.
fn label_size(lengths: &[f32]) -> f32 {
    let mut sorted: Vec<f32> = lengths.iter().copied().filter(|l| l.is_finite()).collect();
    if sorted.is_empty() {
        return MIN_LABEL;
    }
    sorted.sort_by(f32::total_cmp);
    (sorted[sorted.len() / 2] * 0.2).clamp(MIN_LABEL, MAX_LABEL)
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
    fn tags_find_a_free_spot_or_overlap() {
        let joint = pos2(100.0, 100.0);
        let size = vec2(40.0, 10.0);
        let right = place_tag(joint, size, 5.0, &[]);
        assert_eq!(right.left_center(), pos2(105.0, 100.0));
        // Right taken: left.
        let left = place_tag(joint, size, 5.0, &[right]);
        assert_eq!(left.right_center(), pos2(95.0, 100.0));
        // Right and left taken: above right.
        let up = place_tag(joint, size, 5.0, &[right, left]);
        assert!(up.bottom() < 100.0 && up.left() > 100.0);
        // Everything around taken: the right, overlapping.
        let all = Rect::from_center_size(joint, vec2(400.0, 400.0));
        assert_eq!(place_tag(joint, size, 5.0, &[all]), right);
    }

    #[test]
    fn names_grow_with_the_bones() {
        assert_eq!(label_size(&[]), MIN_LABEL);
        assert_eq!(label_size(&[10.0, 20.0, 30.0]), MIN_LABEL);
        assert_eq!(label_size(&[10.0, 80.0, 500.0]), 16.0);
        assert_eq!(label_size(&[400.0, 500.0, 600.0]), MAX_LABEL);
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
