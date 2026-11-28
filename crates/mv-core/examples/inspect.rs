//! Prints a model's instances, skins and animations, with rest-pose bounds
//! per instance. For debugging the loader:
//!
//! ```text
//! cargo run --release -p mv-core --example inspect -- <model>
//! ```

use mv_core::Aabb;
use mv_core::anim::{self, Pose};

fn main() {
    let path = std::env::args().nth(1).expect("usage: inspect <model>");
    let scene = mv_core::load_path(path.as_ref(), &Default::default()).unwrap();
    let pose = Pose::rest(&scene);
    println!("bounds {:?}", scene.bounds);
    for (i, inst) in scene.instances.iter().enumerate() {
        let mut b = Aabb::EMPTY;
        for p in &scene.meshes[inst.mesh].primitives {
            let world = pose.instance_world(inst);
            match anim::deform(&scene, inst, p, &pose) {
                Some(d) => d
                    .positions
                    .iter()
                    .for_each(|&v| b.extend(world.transform_point3(v))),
                None => p
                    .positions
                    .iter()
                    .for_each(|&v| b.extend(inst.world.transform_point3(v))),
            }
        }
        println!(
            "instance {i}: node {} {:?} mesh {} skin {:?} size {:.3?} center {:.3?}",
            inst.node,
            inst.node_name,
            inst.mesh,
            inst.skin,
            b.size(),
            b.center()
        );
    }
    for (i, s) in scene.skins.iter().enumerate() {
        println!("skin {i}: {} joints", s.joints.len());
    }
    for a in &scene.animations {
        println!(
            "animation {:?}: {:.2} s, {} channels",
            a.name,
            a.duration,
            a.channels.len()
        );
    }
}
