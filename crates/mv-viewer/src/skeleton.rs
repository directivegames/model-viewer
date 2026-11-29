//! The model's skeleton for the debug overlay (B): every joint of its skins,
//! its name and the joint it hangs from, posed like the mesh. A file with
//! animations but no mesh has no skin: its node hierarchy is the skeleton.

use glam::Vec3;
use mv_core::Scene;
use mv_core::anim::Pose;

/// Joints and bones of all of a scene's skins.
#[derive(Debug, Clone, PartialEq)]
pub struct Skeleton {
    /// Node index of each joint, each node once.
    joints: Vec<usize>,
    /// For each joint, the nearest ancestor that is a joint too (an index
    /// into `joints`); `None` for a root joint.
    pub parents: Vec<Option<usize>>,
    /// Each joint's node name, or "Joint <node>" when it has none.
    pub names: Vec<String>,
}

impl Skeleton {
    /// `None` when the scene has no skin (or only empty ones) and is not
    /// animation-only.
    pub fn new(scene: &Scene) -> Option<Skeleton> {
        let mut candidates: Vec<usize> =
            scene.skins.iter().flat_map(|s| s.joints.clone()).collect();
        if candidates.is_empty() && scene.is_animation_only() {
            candidates = shown_nodes(scene);
        }
        let mut joints: Vec<usize> = Vec::new();
        let mut index = vec![None; scene.nodes.len()];
        for &j in &candidates {
            if j < scene.nodes.len() && index[j].is_none() {
                index[j] = Some(joints.len());
                joints.push(j);
            }
        }
        if joints.is_empty() {
            return None;
        }
        let parents = joints
            .iter()
            .map(|&j| {
                // Skip nodes between joints (helpers, offsets); the limit
                // stops a cycle in a broken file.
                let mut node = scene.nodes[j].parent;
                for _ in 0..scene.nodes.len() {
                    let n = node.filter(|&n| n < scene.nodes.len())?;
                    if let Some(i) = index[n] {
                        return Some(i);
                    }
                    node = scene.nodes[n].parent;
                }
                None
            })
            .collect::<Vec<_>>();
        let names = joints
            .iter()
            .map(|&j| match &scene.nodes[j].name {
                Some(n) if !n.trim().is_empty() => n.clone(),
                _ => format!("Joint {j}"),
            })
            .collect();
        Some(Skeleton {
            joints,
            parents,
            names,
        })
    }

    /// World positions of the joints in `pose`.
    pub fn positions(&self, pose: &Pose) -> Vec<Vec3> {
        self.joints
            .iter()
            .map(|&j| {
                pose.world
                    .get(j)
                    .map_or(Vec3::ZERO, |m| m.w_axis.truncate())
            })
            .collect()
    }
}

/// The nodes under the scene's roots, parents before children, children
/// in order.
fn shown_nodes(scene: &Scene) -> Vec<usize> {
    let mut out = Vec::new();
    let mut seen = vec![false; scene.nodes.len()];
    let mut stack: Vec<usize> = scene.roots.iter().rev().copied().collect();
    while let Some(n) = stack.pop() {
        if n < seen.len() && !seen[n] {
            seen[n] = true;
            out.push(n);
            stack.extend(scene.nodes[n].children.iter().rev());
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::{Mat4, Quat};
    use mv_core::{Node, Skin};

    fn node(parent: Option<usize>, children: Vec<usize>, y: f32) -> Node {
        Node {
            name: None,
            parent,
            children,
            translation: Vec3::new(0.0, y, 0.0),
            rotation: Quat::IDENTITY,
            scale: Vec3::ONE,
            weights: None,
        }
    }

    #[test]
    fn bones_skip_helper_nodes() {
        // 0 root (not a joint) -> 1 hips -> 2 helper -> 3 spine; 4 lone joint.
        let scene = Scene {
            nodes: vec![
                node(None, vec![1, 4], 0.0),
                node(Some(0), vec![2], 1.0),
                node(Some(1), vec![3], 0.5),
                Node {
                    name: Some("spine".into()),
                    ..node(Some(2), vec![], 0.5)
                },
                node(Some(0), vec![], 3.0),
            ],
            roots: vec![0],
            skins: vec![
                Skin {
                    joints: vec![1, 3],
                    inverse_bind: vec![Mat4::IDENTITY; 2],
                },
                Skin {
                    joints: vec![3, 4],
                    inverse_bind: vec![Mat4::IDENTITY; 2],
                },
            ],
            ..Default::default()
        };
        let s = Skeleton::new(&scene).unwrap();
        assert_eq!(s.joints, [1, 3, 4]);
        assert_eq!(s.parents, [None, Some(0), None]);
        assert_eq!(s.names, ["Joint 1", "spine", "Joint 4"]);
        let p = s.positions(&Pose::rest(&scene));
        assert_eq!(p, [Vec3::Y, Vec3::Y * 2.0, Vec3::Y * 3.0]);
    }

    #[test]
    fn animation_only_uses_the_nodes() {
        use mv_core::{Animation, ModelInfo};
        // 0 root -> 1, 2; 1 -> 3. Node 4 is outside the scene.
        let scene = Scene {
            nodes: vec![
                node(None, vec![1, 2], 0.0),
                node(Some(0), vec![3], 1.0),
                node(Some(0), vec![], 1.0),
                node(Some(1), vec![], 1.0),
                node(None, vec![], 0.0),
            ],
            roots: vec![0],
            animations: vec![Animation {
                name: None,
                channels: Vec::new(),
                duration: 1.0,
            }],
            info: ModelInfo::default(),
            ..Default::default()
        };
        let s = Skeleton::new(&scene).unwrap();
        assert_eq!(s.joints, [0, 1, 3, 2]);
        assert_eq!(s.parents, [None, Some(0), Some(1), Some(0)]);
    }

    #[test]
    fn no_skin_no_skeleton() {
        let mut scene = Scene {
            nodes: vec![node(None, vec![], 0.0)],
            ..Default::default()
        };
        assert_eq!(Skeleton::new(&scene), None);
        scene.skins = vec![Skin {
            joints: vec![7],
            inverse_bind: vec![],
        }];
        assert_eq!(Skeleton::new(&scene), None);
    }
}
