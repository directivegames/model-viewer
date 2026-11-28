//! Animation sampling, poses, and CPU skinning / morphing.
//!
//! The viewer skins on the GPU and uses only [`Pose`] and
//! [`joint_matrices`] from here; thumbnails and bounds use the CPU paths.

use glam::{Mat4, Quat, Vec3, Vec4};

use crate::scene::*;

/// Node transforms and morph weights at one moment.
#[derive(Debug, Clone)]
pub struct Pose {
    /// Local translation, rotation and scale per node.
    pub local: Vec<(Vec3, Quat, Vec3)>,
    /// World transform per node.
    pub world: Vec<Mat4>,
    /// Morph weights per node (empty when the node sets none and no
    /// animation does).
    pub weights: Vec<Vec<f32>>,
}

impl Pose {
    /// The pose the file describes without animation.
    pub fn rest(scene: &Scene) -> Pose {
        let local = scene
            .nodes
            .iter()
            .map(|n| (n.translation, n.rotation, n.scale))
            .collect();
        let weights = scene
            .nodes
            .iter()
            .map(|n| n.weights.clone().unwrap_or_default())
            .collect();
        let mut pose = Pose {
            local,
            world: Vec::new(),
            weights,
        };
        pose.update_world(scene);
        pose
    }

    /// The pose of `animation` at `time` seconds (clamped to its range).
    pub fn at(scene: &Scene, animation: usize, time: f32) -> Pose {
        let mut pose = Pose::rest(scene);
        if let Some(anim) = scene.animations.get(animation) {
            for ch in &anim.channels {
                let Some(local) = pose.local.get_mut(ch.node) else {
                    continue;
                };
                let v = sample(ch, time);
                match ch.property {
                    Property::Translation if v.len() >= 3 => local.0 = Vec3::from_slice(&v),
                    Property::Rotation if v.len() >= 4 => {
                        local.1 = Quat::from_slice(&v).normalize();
                    }
                    Property::Scale if v.len() >= 3 => local.2 = Vec3::from_slice(&v),
                    Property::Weights => pose.weights[ch.node] = v,
                    _ => {}
                }
            }
        }
        pose.update_world(scene);
        pose
    }

    fn update_world(&mut self, scene: &Scene) {
        self.world = vec![Mat4::IDENTITY; scene.nodes.len()];
        let mut stack: Vec<(usize, Mat4, usize)> = scene
            .roots
            .iter()
            .map(|&r| (r, Mat4::IDENTITY, 0))
            .collect();
        while let Some((node, parent, depth)) = stack.pop() {
            // Valid glTF node graphs are trees; the limit stops cycles.
            if node >= self.world.len() || depth > 1024 {
                continue;
            }
            let (t, r, s) = self.local[node];
            let world = parent * Mat4::from_scale_rotation_translation(s, r, t);
            self.world[node] = world;
            for &c in &scene.nodes[node].children {
                stack.push((c, world, depth + 1));
            }
        }
    }

    /// Morph weights for an instance: the node's (animated or set), else
    /// the mesh's defaults.
    pub fn morph_weights<'a>(&'a self, scene: &'a Scene, inst: &Instance) -> &'a [f32] {
        match self.weights.get(inst.node) {
            Some(w) if !w.is_empty() => w,
            _ => &scene.meshes[inst.mesh].weights,
        }
    }

    /// World transform of an instance (identity for skinned instances).
    pub fn instance_world(&self, inst: &Instance) -> Mat4 {
        if inst.skin.is_some() {
            Mat4::IDENTITY
        } else {
            self.world.get(inst.node).copied().unwrap_or(Mat4::IDENTITY) * inst.local
        }
    }
}

/// Joint matrices of a skin: joint world transform times inverse bind.
pub fn joint_matrices(skin: &Skin, pose: &Pose) -> Vec<Mat4> {
    skin.joints
        .iter()
        .enumerate()
        .map(|(i, &j)| {
            let world = pose.world.get(j).copied().unwrap_or(Mat4::IDENTITY);
            world * skin.inverse_bind.get(i).copied().unwrap_or(Mat4::IDENTITY)
        })
        .collect()
}

/// Samples a channel at `time`.
pub fn sample(ch: &Channel, time: f32) -> Vec<f32> {
    let n = ch.times.len();
    let w = ch.width;
    let cubic = ch.interpolation == Interpolation::CubicSpline;
    let stride = if cubic { 3 * w } else { w };
    if n == 0 || w == 0 || ch.values.len() < n * stride {
        return Vec::new();
    }
    // Value of key `k` (the middle element for cubic splines).
    let value = |k: usize| {
        let base = k * stride + if cubic { w } else { 0 };
        &ch.values[base..base + w]
    };
    if time <= ch.times[0] || n == 1 {
        return value(0).to_vec();
    }
    if time >= ch.times[n - 1] {
        return value(n - 1).to_vec();
    }
    let k = ch.times.partition_point(|&t| t <= time) - 1;
    let (t0, t1) = (ch.times[k], ch.times[k + 1]);
    let dt = (t1 - t0).max(f32::EPSILON);
    let u = ((time - t0) / dt).clamp(0.0, 1.0);
    let (a, b) = (value(k), value(k + 1));
    let mut out = match ch.interpolation {
        Interpolation::Step => a.to_vec(),
        Interpolation::Linear if ch.property == Property::Rotation && w == 4 => {
            let q = Quat::from_slice(a).slerp(Quat::from_slice(b), u);
            q.to_array().to_vec()
        }
        Interpolation::Linear => a.iter().zip(b).map(|(x, y)| x + (y - x) * u).collect(),
        Interpolation::CubicSpline => {
            let out_tangent = &ch.values[k * stride + 2 * w..k * stride + 3 * w];
            let in_tangent = &ch.values[(k + 1) * stride..(k + 1) * stride + w];
            let (u2, u3) = (u * u, u * u * u);
            let h00 = 2.0 * u3 - 3.0 * u2 + 1.0;
            let h10 = u3 - 2.0 * u2 + u;
            let h01 = -2.0 * u3 + 3.0 * u2;
            let h11 = u3 - u2;
            (0..w)
                .map(|i| {
                    h00 * a[i] + h10 * dt * out_tangent[i] + h01 * b[i] + h11 * dt * in_tangent[i]
                })
                .collect()
        }
    };
    if ch.property == Property::Rotation && out.len() == 4 {
        let q = Quat::from_slice(&out).normalize();
        out = q.to_array().to_vec();
    }
    out
}

/// Positions, normals and tangents after morphing and skinning.
pub struct Deformed {
    pub positions: Vec<Vec3>,
    pub normals: Vec<Vec3>,
    pub tangents: Option<Vec<Vec4>>,
}

/// Applies morph targets with `weights`. Returns `None` when nothing
/// changes.
pub fn morph(p: &Primitive, weights: &[f32]) -> Option<Deformed> {
    if p.targets.is_empty() || weights.iter().all(|w| *w == 0.0) {
        return None;
    }
    let mut d = Deformed {
        positions: p.positions.clone(),
        normals: p.normals.clone(),
        tangents: p.tangents.clone(),
    };
    for (t, &w) in p.targets.iter().zip(weights) {
        if w == 0.0 {
            continue;
        }
        if let Some(dp) = &t.positions {
            for (v, o) in d.positions.iter_mut().zip(dp) {
                *v += *o * w;
            }
        }
        if let Some(dn) = &t.normals {
            for (v, o) in d.normals.iter_mut().zip(dn) {
                *v += *o * w;
            }
        }
        if let (Some(tan), Some(dt)) = (&mut d.tangents, &t.tangents) {
            for (v, o) in tan.iter_mut().zip(dt) {
                *v += o.extend(0.0) * w;
            }
        }
    }
    Some(d)
}

/// Skins vertices with joint matrices (linear blend skinning).
pub fn skin(p: &Primitive, base: Deformed, joints: &[Mat4]) -> Deformed {
    let (Some(ji), Some(jw)) = (&p.joints, &p.weights) else {
        return base;
    };
    let matrix = |v: usize| {
        let mut m = Mat4::ZERO;
        let mut total = 0.0;
        for k in 0..4 {
            let w = jw[v][k];
            if w != 0.0
                && let Some(j) = joints.get(ji[v][k] as usize)
            {
                m += *j * w;
                total += w;
            }
        }
        if total > 0.0 {
            m * (1.0 / total)
        } else {
            Mat4::IDENTITY
        }
    };
    let mut d = base;
    for v in 0..d.positions.len().min(ji.len()).min(jw.len()) {
        let m = matrix(v);
        d.positions[v] = m.transform_point3(d.positions[v]);
        if let Some(n) = d.normals.get_mut(v) {
            *n = m.transform_vector3(*n).normalize_or(Vec3::Y);
        }
        if let Some(t) = d.tangents.as_mut().and_then(|t| t.get_mut(v)) {
            *t = m
                .transform_vector3(t.truncate())
                .normalize_or(Vec3::X)
                .extend(t.w);
        }
    }
    d
}

/// Morphs and skins one instance's primitive for a pose. `None` when the
/// primitive is drawn as stored (no skin, no active morph).
pub fn deform(scene: &Scene, inst: &Instance, p: &Primitive, pose: &Pose) -> Option<Deformed> {
    let morphed = morph(p, pose.morph_weights(scene, inst));
    match inst.skin.and_then(|s| scene.skins.get(s)) {
        Some(s) if p.joints.is_some() => {
            let base = morphed.unwrap_or_else(|| Deformed {
                positions: p.positions.clone(),
                normals: p.normals.clone(),
                tangents: p.tangents.clone(),
            });
            Some(skin(p, base, &joint_matrices(s, pose)))
        }
        _ => morphed,
    }
}

/// Replaces skinned and morphed geometry by its shape in the rest pose, so
/// code that draws `Scene::draws` (thumbnails) shows the posed model. Each
/// affected instance gets its own copy of the mesh.
pub fn bake_rest_pose(scene: &mut Scene) {
    let pose = Pose::rest(scene);
    for i in 0..scene.instances.len() {
        let inst = scene.instances[i].clone();
        let mesh = &scene.meshes[inst.mesh];
        let deformed: Vec<Option<Deformed>> = mesh
            .primitives
            .iter()
            .map(|p| deform(scene, &inst, p, &pose))
            .collect();
        if deformed.iter().all(Option::is_none) {
            continue;
        }
        let mut copy = mesh.clone();
        for (p, d) in copy.primitives.iter_mut().zip(deformed) {
            if let Some(d) = d {
                p.positions = d.positions;
                p.normals = d.normals;
                p.tangents = d.tangents;
                p.bounds = Aabb::EMPTY;
                for &v in &p.positions {
                    p.bounds.extend(v);
                }
            }
            p.targets.clear();
        }
        copy.weights.clear();
        scene.meshes.push(copy);
        let new = &mut scene.instances[i];
        new.mesh = scene.meshes.len() - 1;
        new.skin = None;
        new.world = if inst.skin.is_some() {
            Mat4::IDENTITY
        } else {
            inst.world
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn channel(
        interp: Interpolation,
        property: Property,
        values: Vec<f32>,
        width: usize,
    ) -> Channel {
        Channel {
            node: 0,
            property,
            interpolation: interp,
            times: vec![0.0, 1.0],
            values,
            width,
        }
    }

    #[test]
    fn linear_and_step() {
        let ch = channel(
            Interpolation::Linear,
            Property::Translation,
            vec![0., 0., 0., 2., 4., 6.],
            3,
        );
        assert_eq!(sample(&ch, 0.5), vec![1.0, 2.0, 3.0]);
        assert_eq!(sample(&ch, -1.0), vec![0.0, 0.0, 0.0]);
        assert_eq!(sample(&ch, 5.0), vec![2.0, 4.0, 6.0]);
        let step = Channel {
            interpolation: Interpolation::Step,
            ..ch
        };
        assert_eq!(sample(&step, 0.99), vec![0.0, 0.0, 0.0]);
    }

    #[test]
    fn rotation_slerps() {
        let a = Quat::IDENTITY;
        let b = Quat::from_rotation_y(std::f32::consts::FRAC_PI_2);
        let ch = channel(
            Interpolation::Linear,
            Property::Rotation,
            [a.to_array(), b.to_array()].concat(),
            4,
        );
        let q = Quat::from_slice(&sample(&ch, 0.5));
        assert!(q.angle_between(Quat::from_rotation_y(std::f32::consts::FRAC_PI_4)) < 1e-4);
    }

    #[test]
    fn cubic_spline_hits_keys_and_follows_tangents() {
        // in, value, out per key; scalar morph weight.
        let ch = channel(
            Interpolation::CubicSpline,
            Property::Weights,
            vec![0.0, 0.0, 0.0, 0.0, 1.0, 0.0],
            1,
        );
        assert_eq!(sample(&ch, 0.0), vec![0.0]);
        assert_eq!(sample(&ch, 1.0), vec![1.0]);
        // Zero tangents: smoothstep.
        assert!((sample(&ch, 0.5)[0] - 0.5).abs() < 1e-6);
        assert!((sample(&ch, 0.25)[0] - 0.15625).abs() < 1e-6);
    }

    #[test]
    fn skinning_moves_vertices_with_their_joint() {
        let p = Primitive {
            positions: vec![Vec3::new(1.0, 0.0, 0.0)],
            normals: vec![Vec3::Y],
            joints: Some(vec![[1, 0, 0, 0]]),
            weights: Some(vec![Vec4::new(1.0, 0.0, 0.0, 0.0)]),
            ..Default::default()
        };
        let joints = [
            Mat4::IDENTITY,
            Mat4::from_translation(Vec3::new(0.0, 2.0, 0.0)),
        ];
        let base = Deformed {
            positions: p.positions.clone(),
            normals: p.normals.clone(),
            tangents: None,
        };
        let d = skin(&p, base, &joints);
        assert_eq!(d.positions[0], Vec3::new(1.0, 2.0, 0.0));
    }

    #[test]
    fn morph_adds_weighted_offsets() {
        let p = Primitive {
            positions: vec![Vec3::ZERO],
            normals: vec![Vec3::Y],
            targets: vec![MorphTarget {
                positions: Some(vec![Vec3::X]),
                ..Default::default()
            }],
            ..Default::default()
        };
        assert!(morph(&p, &[0.0]).is_none());
        assert_eq!(
            morph(&p, &[0.5]).unwrap().positions[0],
            Vec3::new(0.5, 0.0, 0.0)
        );
    }
}
