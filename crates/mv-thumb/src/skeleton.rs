//! Thumbnails of animation-only files (an animation clip with no mesh): the
//! node hierarchy at the start of the first animation, as solid geometry
//! the rasterizer draws like any model. Each bone is an octahedron from the
//! parent joint to the child, widest a fifth of the way along; each joint
//! is a small diamond.

use glam::{Mat4, Vec3, Vec4};
use mv_core::anim::Pose;
use mv_core::{Aabb, Instance, Material, Mesh, Node, Primitive, Scene};

/// Bones: the viewer's accent colour (linear RGB).
const BONE: Vec4 = Vec4::new(0.02, 0.38, 0.49, 1.0);
const JOINT: Vec4 = Vec4::new(0.86, 0.88, 0.9, 1.0);

/// A scene of bone and joint shapes for `scene`'s node hierarchy.
pub fn skeleton_scene(scene: &Scene) -> Scene {
    let pose = if scene.animations.is_empty() {
        Pose::rest(scene)
    } else {
        Pose::at(scene, 0, 0.0)
    };
    // Nodes under the roots, each with its parent (if shown).
    let mut shown: Vec<(usize, Option<usize>)> = Vec::new();
    let mut seen = vec![false; scene.nodes.len()];
    let mut stack: Vec<(usize, Option<usize>)> = scene.roots.iter().map(|&r| (r, None)).collect();
    while let Some((n, parent)) = stack.pop() {
        if n < seen.len() && !seen[n] {
            seen[n] = true;
            shown.push((n, parent));
            stack.extend(scene.nodes[n].children.iter().map(|&c| (c, Some(n))));
        }
    }
    let at = |n: usize| {
        pose.world
            .get(n)
            .map_or(Vec3::ZERO, |m| m.w_axis.truncate())
    };

    let mut extent = Aabb::EMPTY;
    for &(n, _) in &shown {
        extent.extend(at(n));
    }
    let size = extent.size().max_element();
    let size = if size > 0.0 { size } else { 1.0 };

    let mut bones = Shapes::default();
    let mut joints = Shapes::default();
    for &(n, parent) in &shown {
        joints.joint(at(n), size * 0.02);
        if let Some(p) = parent {
            bones.bone(at(p), at(n), size);
        }
    }
    let primitives: Vec<Primitive> = [(bones, 0), (joints, 1)]
        .into_iter()
        .filter(|(s, _)| !s.positions.is_empty())
        .map(|(s, material)| s.into_primitive(material))
        .collect();
    let mut bounds = Aabb::EMPTY;
    for p in &primitives {
        bounds.union(&p.bounds);
    }
    let mut out = Scene {
        meshes: vec![Mesh {
            name: None,
            primitives,
            weights: Vec::new(),
        }],
        instances: vec![Instance {
            mesh: 0,
            node_name: None,
            world: Mat4::IDENTITY,
            node: 0,
            local: Mat4::IDENTITY,
            skin: None,
        }],
        nodes: vec![Node {
            name: None,
            parent: None,
            children: Vec::new(),
            translation: Vec3::ZERO,
            rotation: glam::Quat::IDENTITY,
            scale: Vec3::ONE,
            weights: None,
        }],
        roots: vec![0],
        materials: vec![material(BONE), material(JOINT)],
        bounds,
        ..Default::default()
    };
    out.info.triangles = out.draws().map(|(p, _)| p.triangle_count()).sum();
    out
}

fn material(colour: Vec4) -> Material {
    Material {
        base_color: colour,
        metallic: 0.0,
        roughness: 0.55,
        double_sided: true,
        ..Default::default()
    }
}

/// Flat-shaded triangles, each with its own three vertices.
#[derive(Default)]
struct Shapes {
    positions: Vec<Vec3>,
    normals: Vec<Vec3>,
}

impl Shapes {
    /// A triangle facing away from `inside`.
    fn triangle(&mut self, inside: Vec3, mut t: [Vec3; 3]) {
        let mut n = (t[1] - t[0]).cross(t[2] - t[0]);
        let centre = (t[0] + t[1] + t[2]) / 3.0;
        if n.dot(centre - inside) < 0.0 {
            t.swap(1, 2);
            n = -n;
        }
        let n = n.normalize_or_zero();
        self.positions.extend(t);
        self.normals.extend([n; 3]);
    }

    /// An octahedron from `a` to `b`; `size` is the skeleton's extent.
    fn bone(&mut self, a: Vec3, b: Vec3, size: f32) {
        let d = b - a;
        let len = d.length();
        if len < size * 1e-4 {
            return;
        }
        let dir = d / len;
        let width = (len * 0.1).clamp(size * 0.004, size * 0.03);
        let (u, v) = dir.any_orthonormal_pair();
        let mid = a + d * 0.2;
        let ring = [
            mid + u * width,
            mid + v * width,
            mid - u * width,
            mid - v * width,
        ];
        let inside = a + d * 0.4;
        for i in 0..4 {
            let (r0, r1) = (ring[i], ring[(i + 1) % 4]);
            self.triangle(inside, [a, r0, r1]);
            self.triangle(inside, [b, r1, r0]);
        }
    }

    /// A diamond of radius `r` around `c`.
    fn joint(&mut self, c: Vec3, r: f32) {
        let axes = [Vec3::X, Vec3::Y, Vec3::Z].map(|a| a * r);
        for sx in [-1.0, 1.0] {
            for sy in [-1.0, 1.0] {
                for sz in [-1.0, 1.0] {
                    self.triangle(c, [c + axes[0] * sx, c + axes[1] * sy, c + axes[2] * sz]);
                }
            }
        }
    }

    fn into_primitive(self, material: usize) -> Primitive {
        let mut bounds = Aabb::EMPTY;
        for &p in &self.positions {
            bounds.extend(p);
        }
        Primitive {
            indices: (0..self.positions.len() as u32).collect(),
            positions: self.positions,
            normals: self.normals,
            material: Some(material),
            bounds,
            ..Default::default()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn node(children: Vec<usize>, y: f32) -> Node {
        Node {
            name: None,
            parent: None,
            children,
            translation: Vec3::new(0.0, y, 0.0),
            rotation: glam::Quat::IDENTITY,
            scale: Vec3::ONE,
            weights: None,
        }
    }

    #[test]
    fn bones_and_joints() {
        // 0 -> 1 -> 2, a chain of two bones and three joints.
        let scene = Scene {
            nodes: vec![node(vec![1], 0.0), node(vec![2], 1.0), node(vec![], 1.0)],
            roots: vec![0],
            ..Default::default()
        };
        let s = skeleton_scene(&scene);
        let prims = &s.meshes[0].primitives;
        assert_eq!(prims.len(), 2);
        assert_eq!(prims[0].triangle_count(), 2 * 8, "two octahedra");
        assert_eq!(prims[1].triangle_count(), 3 * 8, "three diamonds");
        assert_eq!(s.info.triangles, 40);
        assert!(s.bounds.min.y < 0.0 && s.bounds.max.y > 2.0);
        // Every face points away from the shape it belongs to.
        let p = &prims[1];
        for (t, n) in p.positions.chunks(3).zip(p.normals.chunks(3)) {
            let centre = (t[0] + t[1] + t[2]) / 3.0;
            let joint = Vec3::new(0.0, (centre.y).round(), 0.0);
            assert!(n[0].dot(centre - joint) > 0.0);
        }
    }
}
