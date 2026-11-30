//! Clicking the model: which draw (instance primitive) is under the cursor,
//! found by casting a ray through the posed geometry on the CPU.

use glam::{Mat4, Vec2, Vec3};
use mv_core::Scene;
use mv_core::anim::{self, Pose};

/// What a click hit.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Hit {
    /// The draw, in the renderer's order: instances, then each one's
    /// mesh primitives.
    pub draw: usize,
    pub instance: usize,
    /// The primitive within the instance's mesh.
    pub primitive: usize,
    /// Distance along the ray, in world units.
    pub distance: f32,
}

/// The ray through `ndc` (−1..1, y up) for a camera's `view_proj`
/// (DirectX depth): its origin on the near plane and its direction.
pub fn ray(view_proj: Mat4, ndc: Vec2) -> (Vec3, Vec3) {
    let inv = view_proj.inverse();
    let near = inv.project_point3(ndc.extend(0.0));
    let far = inv.project_point3(ndc.extend(1.0));
    (near, (far - near).normalize_or(Vec3::NEG_Z))
}

/// The nearest draw the ray hits, in `pose`. Both faces count.
pub fn pick(scene: &Scene, pose: &Pose, origin: Vec3, dir: Vec3) -> Option<Hit> {
    let mut best: Option<Hit> = None;
    let mut draw = 0;
    for (ii, inst) in scene.instances.iter().enumerate() {
        let Some(mesh) = scene.meshes.get(inst.mesh) else {
            continue;
        };
        for (pi, p) in mesh.primitives.iter().enumerate() {
            let index = draw;
            draw += 1;
            let deformed = anim::deform(scene, inst, p, pose);
            let skinned = inst.skin.is_some_and(|s| s < scene.skins.len()) && p.joints.is_some();
            // Skinned vertices are in world space already (as on the GPU).
            let world = if skinned {
                Mat4::IDENTITY
            } else {
                pose.instance_world(inst)
            };
            let Some(to_local) = invert(world) else {
                continue;
            };
            let o = to_local.transform_point3(origin);
            let d = to_local.transform_vector3(dir);
            let positions = deformed.as_ref().map_or(&p.positions, |d| &d.positions);
            if deformed.is_none() && !hits_box(&p.bounds, o, d) {
                continue;
            }
            let Some(t) = nearest_triangle(positions, &p.indices, o, d) else {
                continue;
            };
            // Back to world units: the local direction may be scaled.
            let distance = world.transform_vector3(d * t).length();
            if best.is_none_or(|b| distance < b.distance) {
                best = Some(Hit {
                    draw: index,
                    instance: ii,
                    primitive: pi,
                    distance,
                });
            }
        }
    }
    best
}

fn invert(m: Mat4) -> Option<Mat4> {
    let det = m.determinant();
    (det.is_finite() && det.abs() > 1e-20).then(|| m.inverse())
}

/// Whether the ray `o + t·d` (t ≥ 0) meets the box (slab test).
fn hits_box(b: &mv_core::Aabb, o: Vec3, d: Vec3) -> bool {
    if b.is_empty() {
        return false;
    }
    // A little larger, for flat boxes and rounding.
    let pad = Vec3::splat(b.size().max_element() * 1e-4 + 1e-6);
    let inv = d.recip();
    let t0 = (b.min - pad - o) * inv;
    let t1 = (b.max + pad - o) * inv;
    let near = t0.min(t1).max_element().max(0.0);
    let far = t0.max(t1).min_element();
    // NaN (a zero direction component on the box's face) counts as a hit.
    far.partial_cmp(&near) != Some(std::cmp::Ordering::Less)
}

/// The smallest `t` at which the ray meets one of the triangles.
fn nearest_triangle(positions: &[Vec3], indices: &[u32], o: Vec3, d: Vec3) -> Option<f32> {
    let mut best: Option<f32> = None;
    for tri in indices.as_chunks::<3>().0 {
        let get = |i: u32| positions.get(i as usize).copied();
        let (Some(a), Some(b), Some(c)) = (get(tri[0]), get(tri[1]), get(tri[2])) else {
            continue;
        };
        if let Some(t) = ray_triangle(o, d, a, b, c)
            && best.is_none_or(|b| t < b)
        {
            best = Some(t);
        }
    }
    best
}

/// Möller–Trumbore, both faces.
fn ray_triangle(o: Vec3, d: Vec3, a: Vec3, b: Vec3, c: Vec3) -> Option<f32> {
    let e1 = b - a;
    let e2 = c - a;
    let p = d.cross(e2);
    let det = e1.dot(p);
    if det.abs() < 1e-12 {
        return None;
    }
    let inv = 1.0 / det;
    let s = o - a;
    let u = s.dot(p) * inv;
    if !(0.0..=1.0).contains(&u) {
        return None;
    }
    let q = s.cross(e1);
    let v = d.dot(q) * inv;
    if v < 0.0 || u + v > 1.0 {
        return None;
    }
    let t = e2.dot(q) * inv;
    (t >= 0.0).then_some(t)
}

#[cfg(test)]
mod tests {
    use super::*;
    use mv_core::{Aabb, Instance, Mesh, Node, Primitive};

    fn quad(z: f32) -> Primitive {
        let positions = vec![
            Vec3::new(-1.0, -1.0, z),
            Vec3::new(1.0, -1.0, z),
            Vec3::new(1.0, 1.0, z),
            Vec3::new(-1.0, 1.0, z),
        ];
        let mut bounds = Aabb::EMPTY;
        for &p in &positions {
            bounds.extend(p);
        }
        Primitive {
            normals: vec![Vec3::Z; 4],
            positions,
            indices: vec![0, 1, 2, 0, 2, 3],
            bounds,
            ..Default::default()
        }
    }

    fn node(translation: Vec3) -> Node {
        Node {
            name: None,
            parent: None,
            children: Vec::new(),
            translation,
            rotation: glam::Quat::IDENTITY,
            scale: Vec3::ONE,
            weights: None,
        }
    }

    fn instance(mesh: usize, node: usize) -> Instance {
        Instance {
            mesh,
            node_name: None,
            world: Mat4::IDENTITY,
            node,
            local: Mat4::IDENTITY,
            skin: None,
        }
    }

    #[test]
    fn picks_the_nearest_draw() {
        // Two meshes, one of two primitives; the camera looks down −Z.
        let scene = Scene {
            meshes: vec![
                Mesh {
                    primitives: vec![quad(0.0)],
                    ..Default::default()
                },
                Mesh {
                    primitives: vec![quad(0.0), quad(0.5)],
                    ..Default::default()
                },
            ],
            nodes: vec![node(Vec3::ZERO), node(Vec3::new(0.0, 0.0, 1.0))],
            roots: vec![0, 1],
            instances: vec![instance(0, 0), instance(1, 1)],
            ..Default::default()
        };
        let pose = Pose::rest(&scene);
        let origin = Vec3::new(0.2, 0.3, 10.0);
        let hit = pick(&scene, &pose, origin, Vec3::NEG_Z).unwrap();
        // The second mesh's second primitive, at z = 1.5.
        assert_eq!((hit.draw, hit.instance, hit.primitive), (2, 1, 1));
        assert!((hit.distance - 8.5).abs() < 1e-4);
        // Off to the side: nothing.
        assert_eq!(
            pick(&scene, &pose, Vec3::new(3.0, 0.0, 10.0), Vec3::NEG_Z),
            None
        );
        // From behind, the first quad is nearest.
        let hit = pick(&scene, &pose, Vec3::new(0.0, 0.0, -10.0), Vec3::Z).unwrap();
        assert_eq!(hit.draw, 0);
    }

    #[test]
    fn ray_through_the_centre_of_the_view() {
        let view =
            glam::camera::rh::view::look_at_mat4(Vec3::new(0.0, 0.0, 5.0), Vec3::ZERO, Vec3::Y);
        let proj = glam::camera::rh::proj::directx::perspective(1.0, 1.0, 0.1, 100.0);
        let (o, d) = ray(proj * view, Vec2::ZERO);
        assert!((o - Vec3::new(0.0, 0.0, 4.9)).length() < 1e-3);
        assert!((d - Vec3::NEG_Z).length() < 1e-4);
    }
}
