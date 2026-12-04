//! Loads every model in `tests/models/`.

use std::path::{Path, PathBuf};

use mv_core::{
    AlphaMode, Error, ImageSelection, LoadOptions, load_path, load_slice, load_slice_with_files,
    referenced_files,
};

fn model(rel: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/models")
        .join(rel)
}

#[test]
fn box_glb() {
    let s = load_path(&model("Box/glTF-Binary/Box.glb"), &LoadOptions::default()).unwrap();
    assert_eq!(s.info.triangles, 12);
    assert!(s.warnings.is_empty(), "{:?}", s.warnings);
    // Box is a unit cube, rotated by the root node's matrix.
    let size = s.bounds.size();
    assert!((size.max_element() - 1.0).abs() < 1e-4, "{size:?}");
}

#[test]
fn box_textured_external_and_embedded() {
    for rel in [
        "BoxTextured/glTF/BoxTextured.gltf",
        "BoxTextured/glTF-Embedded/BoxTextured.gltf",
    ] {
        let s = load_path(&model(rel), &LoadOptions::default()).unwrap();
        assert_eq!(s.info.triangles, 12, "{rel}");
        assert!(s.warnings.is_empty(), "{rel}: {:?}", s.warnings);
        let prim = s.draws().next().unwrap().0;
        let tex = s.material(prim).base_color_texture.unwrap();
        let (img, _) = s.image(&tex).expect("texture decoded");
        assert_eq!(img.rgba.len(), (img.width * img.height * 4) as usize);
    }
}

#[test]
fn external_gltf_without_base_dir_has_no_geometry() {
    let bytes = std::fs::read(model("BoxTextured/glTF/BoxTextured.gltf")).unwrap();
    let err = load_slice(&bytes, None, &LoadOptions::default()).unwrap_err();
    assert!(matches!(err, Error::Empty), "{err}");
}

/// Two nodes and an animation moving the child, no meshes.
const ANIMATION_ONLY: &str = r#"{
    "asset": {"version": "2.0"},
    "scene": 0,
    "scenes": [{"nodes": [0]}],
    "nodes": [{"name": "hips", "children": [1]}, {"name": "spine"}],
    "buffers": [{"byteLength": 32,
        "uri": "data:application/octet-stream;base64,AAAAAAAAgD8AAAAAAAAAAAAAAAAAAAAAAAAAQAAAAAA="}],
    "bufferViews": [{"buffer": 0, "byteLength": 8}, {"buffer": 0, "byteOffset": 8, "byteLength": 24}],
    "accessors": [
        {"bufferView": 0, "componentType": 5126, "count": 2, "type": "SCALAR", "min": [0], "max": [1]},
        {"bufferView": 1, "componentType": 5126, "count": 2, "type": "VEC3"}
    ],
    "animations": [{"samplers": [{"input": 0, "output": 1}],
        "channels": [{"sampler": 0, "target": {"node": 1, "path": "translation"}}]}]
}"#;

#[test]
fn animation_only_needs_the_option() {
    let bytes = ANIMATION_ONLY.as_bytes();
    let err = load_slice(bytes, None, &LoadOptions::default()).unwrap_err();
    assert!(matches!(err, Error::AnimationOnly), "{err}");
    let options = LoadOptions {
        animation_only: true,
        ..Default::default()
    };
    let s = load_slice(bytes, None, &options).unwrap();
    assert!(s.is_animation_only());
    assert_eq!(s.info.triangles, 0);
    // The child moves from the origin up to y = 2: the bounds cover the
    // motion, padded.
    assert!(
        s.bounds.min.y < 0.0 && s.bounds.max.y > 2.0,
        "{:?}",
        s.bounds
    );
}

/// One triangle in the second scene; the first has no `nodes` (valid glTF,
/// written by Blender for an empty scene).
const SCENE_WITHOUT_NODES: &str = r#"{
    "asset": {"version": "2.0"},
    "scene": 1,
    "scenes": [{"name": "empty"}, {"nodes": [0]}],
    "nodes": [{"mesh": 0}],
    "meshes": [{"primitives": [{"attributes": {"POSITION": 0}}]}],
    "buffers": [{"byteLength": 36,
        "uri": "data:application/octet-stream;base64,AAAAAAAAAAAAAAAAAACAPwAAAAAAAAAAAAAAAAAAgD8AAAAA"}],
    "bufferViews": [{"buffer": 0, "byteLength": 36}],
    "accessors": [{"bufferView": 0, "componentType": 5126, "count": 3, "type": "VEC3",
        "min": [0, 0, 0], "max": [1, 1, 0]}]
}"#;

#[test]
fn scene_without_nodes() {
    let bytes = SCENE_WITHOUT_NODES.as_bytes();
    let s = load_slice(bytes, None, &LoadOptions::default()).unwrap();
    assert_eq!(s.info.triangles, 1);
    assert!(referenced_files(bytes).is_empty());
}

#[test]
fn glb_from_memory() {
    let bytes = std::fs::read(model("Duck/glTF-Binary/Duck.glb")).unwrap();
    let s = load_slice(&bytes, None, &LoadOptions::default()).unwrap();
    assert!(s.info.triangles > 4000);
    assert!(s.images.iter().all(Option::is_some));
}

#[test]
fn damaged_helmet_color_only() {
    let opts = LoadOptions {
        images: ImageSelection::Shading,
        ..Default::default()
    };
    let s = load_path(&model("DamagedHelmet/glTF-Binary/DamagedHelmet.glb"), &opts).unwrap();
    assert_eq!(s.info.triangles, 15452);
    let m = &s.materials[0];
    assert!(s.image(&m.base_color_texture.unwrap()).is_some());
    assert!(s.image(&m.emissive_texture.unwrap()).is_some());
    assert!(s.image(&m.normal_texture.unwrap()).is_none());
}

#[test]
fn alpha_modes() {
    let s = load_path(
        &model("AlphaBlendModeTest/glTF-Binary/AlphaBlendModeTest.glb"),
        &LoadOptions {
            images: ImageSelection::None,
            ..Default::default()
        },
    )
    .unwrap();
    let modes: Vec<AlphaMode> = s.materials.iter().map(|m| m.alpha_mode).collect();
    for want in [AlphaMode::Opaque, AlphaMode::Mask, AlphaMode::Blend] {
        assert!(modes.contains(&want), "{modes:?}");
    }
}

#[test]
fn not_gltf_is_an_error() {
    let err = load_slice(b"hello", None, &LoadOptions::default()).unwrap_err();
    assert!(matches!(err, Error::Gltf(_)));
}

/// The cube is 1 m on every side, resting on the ground (y from 0 to 1),
/// whatever the file's units and up axis.
fn assert_metre_cube_on_ground(s: &mv_core::Scene, what: &str) {
    let size = s.bounds.size();
    assert!(
        (size - glam::Vec3::ONE).abs().max_element() < 1e-3,
        "{what}: {size:?}"
    );
    assert!(s.bounds.min.y.abs() < 1e-3, "{what}: {:?}", s.bounds);
}

#[test]
fn usd_cube_with_subset_material_and_texture() {
    let s = load_path(&model("Cube/usda/Cube.usda"), &LoadOptions::default()).unwrap();
    assert!(s.warnings.is_empty(), "{:?}", s.warnings);
    assert_eq!(s.info.triangles, 12);
    assert_metre_cube_on_ground(&s, "usda");
    // The red top (a `materialBind` subset) and the textured rest.
    let prims: Vec<_> = s.draws().map(|(p, _)| p).collect();
    assert_eq!(prims.len(), 2);
    let red = prims
        .iter()
        .map(|p| s.material(p))
        .find(|m| m.base_color_texture.is_none())
        .expect("untextured material");
    assert!(
        red.base_color.x > 0.5 && red.base_color.y < 0.1,
        "{:?}",
        red.base_color
    );
    let textured = prims
        .iter()
        .find_map(|p| s.material(p).base_color_texture)
        .expect("textured material");
    let (img, _) = s.image(&textured).expect("texture decoded");
    assert_eq!((img.width, img.height), (8, 8));
}

#[test]
fn usdz_from_file_and_memory() {
    let path = model("Cube/usdz/Cube.usdz");
    let bytes = std::fs::read(&path).unwrap();
    for (what, s) in [
        ("file", load_path(&path, &LoadOptions::default()).unwrap()),
        (
            "memory",
            load_slice(&bytes, None, &LoadOptions::default()).unwrap(),
        ),
    ] {
        assert!(s.warnings.is_empty(), "{what}: {:?}", s.warnings);
        assert_metre_cube_on_ground(&s, what);
        // The texture is read from inside the package.
        assert_eq!(s.images.iter().flatten().count(), 1, "{what}");
    }
}

#[test]
fn fbx_cube_with_texture_and_animation() {
    let s = load_path(&model("Cube/fbx/Cube.fbx"), &LoadOptions::default()).unwrap();
    assert!(s.warnings.is_empty(), "{:?}", s.warnings);
    assert_eq!(s.info.triangles, 12);
    assert_metre_cube_on_ground(&s, "fbx");
    let prim = s.draws().next().unwrap().0;
    let tex = s.material(prim).base_color_texture.expect("textured");
    assert!(s.image(&tex).is_some(), "texture decoded");
    // One clip sliding the cube 1 m along X over a second.
    assert_eq!(s.animations.len(), 1);
    let clip = &s.animations[0];
    assert!((clip.duration - 1.0).abs() < 0.05, "{}", clip.duration);
    let start = mv_core::anim::Pose::at(&s, 0, 0.0);
    let end = mv_core::anim::Pose::at(&s, 0, clip.duration);
    let inst = &s.instances[0];
    let moved = end.instance_world(inst).w_axis - start.instance_world(inst).w_axis;
    assert!(
        (moved.x - 1.0).abs() < 0.01 && moved.y.abs() < 0.01,
        "{moved:?}"
    );
}

#[test]
fn usd_skinned_and_animated() {
    let s = load_path(
        &model("CesiumMan/usdz/CesiumMan.usdz"),
        &LoadOptions::default(),
    )
    .unwrap();
    assert_eq!(s.skins.len(), 1);
    assert!(s.skins[0].joints.len() > 10);
    assert_eq!(s.animations.len(), 1);
    assert!(s.animations[0].duration > 1.0);
    let inst = &s.instances[0];
    assert_eq!(inst.skin, Some(0));
    let p = &s.meshes[inst.mesh].primitives[0];
    let weights = p.weights.as_ref().expect("joint weights");
    assert!(
        weights
            .iter()
            .all(|w| (w.x + w.y + w.z + w.w - 1.0).abs() < 1e-3)
    );
    // The walk moves the joints: two times give different poses.
    let a = mv_core::anim::Pose::at(&s, 0, 0.0);
    let b = mv_core::anim::Pose::at(&s, 0, 0.7);
    let j = s.skins[0].joints[3];
    assert_ne!(a.world[j], b.world[j]);
}

#[test]
fn fbx_from_memory() {
    let bytes = std::fs::read(model("Cube/fbx/Cube.fbx")).unwrap();
    // Without a folder the external texture is missing, but the cube loads.
    let s = load_slice(&bytes, None, &LoadOptions::default()).unwrap();
    assert_eq!(s.info.triangles, 12);
    assert_eq!(s.warnings.len(), 1, "{:?}", s.warnings);
}

/// The web version: a model and the files beside it, all in memory.
#[test]
fn files_in_memory() {
    let file = |rel: &str| std::fs::read(model(rel)).unwrap();
    let gltf = file("BoxTextured/glTF/BoxTextured.gltf");
    assert_eq!(
        referenced_files(&gltf),
        ["BoxTextured0.bin", "CesiumLogoFlat.png"]
    );
    let files = [
        (
            "BoxTextured0.bin".to_string(),
            file("BoxTextured/glTF/BoxTextured0.bin"),
        ),
        // A file given without its folder is found by its name.
        (
            "x/CesiumLogoFlat.png".to_string(),
            file("BoxTextured/glTF/CesiumLogoFlat.png"),
        ),
    ];
    let s = load_slice_with_files(&gltf, &files, &LoadOptions::default()).unwrap();
    assert_eq!(s.info.triangles, 12);
    assert!(s.warnings.is_empty(), "{:?}", s.warnings);
    assert!(s.missing_files.is_empty());
    // Without the image: listed as missing.
    let s = load_slice_with_files(&gltf, &files[..1], &LoadOptions::default()).unwrap();
    assert_eq!(s.missing_files, ["CesiumLogoFlat.png"]);

    for (rel, texture) in [
        ("Cube/fbx/Cube.fbx", "Cube/fbx/checker.png"),
        ("Cube/usda/Cube.usda", "Cube/usda/checker.png"),
    ] {
        let bytes = file(rel);
        assert!(referenced_files(&bytes).is_empty());
        let s = load_slice_with_files(&bytes, &[], &LoadOptions::default()).unwrap();
        assert_eq!(s.missing_files, ["checker.png"], "{rel}");
        let files = [("checker.png".to_string(), file(texture))];
        let s = load_slice_with_files(&bytes, &files, &LoadOptions::default()).unwrap();
        assert!(s.missing_files.is_empty(), "{rel}: {:?}", s.missing_files);
        assert!(s.images.iter().any(Option::is_some), "{rel}");
    }
}

#[test]
fn formats_from_content_and_extension() {
    use mv_core::Format;
    let read = |rel: &str| std::fs::read(model(rel)).unwrap();
    assert_eq!(Format::sniff(&read("Cube/fbx/Cube.fbx")), Format::Fbx);
    assert_eq!(Format::sniff(&read("Cube/usda/Cube.usda")), Format::Usd);
    assert_eq!(Format::sniff(&read("Cube/usdz/Cube.usdz")), Format::Usd);
    assert_eq!(
        Format::sniff(&read("Box/glTF-Binary/Box.glb")),
        Format::Gltf
    );
    assert_eq!(Format::sniff(b"Kaydara FBX Binary  \0"), Format::Fbx);
    assert_eq!(Format::sniff(b"PXR-USDC"), Format::Usd);
    assert_eq!(Format::from_extension("USDZ"), Some(Format::Usd));
    assert_eq!(Format::sniff(&read("Voxels/vox/Voxels.vox")), Format::Vox);
    assert_eq!(Format::from_extension("VOX"), Some(Format::Vox));
    assert_eq!(
        Format::sniff(&read("Splats/splat/Mushroom.ply")),
        Format::Ply
    );
    assert_eq!(Format::sniff(&read("Splats/ply/Points.ply")), Format::Ply);
    assert_eq!(
        Format::sniff(&read("Splats/splat/Mushroom.spz")),
        Format::Spz
    );
    assert_eq!(
        Format::sniff(&read("Splats/splat/Mushroom.splat")),
        Format::Splat
    );
    assert_eq!(Format::from_extension("SPLAT"), Some(Format::Splat));
    assert_eq!(Format::from_extension("obj"), None);
}

fn assert_bounds(s: &mv_core::Scene, min: [f32; 3], max: [f32; 3], what: &str) {
    let close = |a: glam::Vec3, b: [f32; 3]| (a - glam::Vec3::from(b)).abs().max_element() < 1e-4;
    assert!(
        close(s.bounds.min, min) && close(s.bounds.max, max),
        "{what}: bounds {:?}",
        s.bounds
    );
}

/// MagicaVoxel: the scene graph (placement, a quarter turn, a model used
/// twice, hidden nodes and layers), materials and greedy meshing.
#[test]
fn vox_scene() {
    let s = load_path(&model("Voxels/vox/Voxels.vox"), &LoadOptions::default()).unwrap();
    assert!(s.warnings.is_empty(), "{:?}", s.warnings);
    // The slab and the pillar twice; not the hidden ones.
    assert_eq!(s.instances.len(), 3);
    assert_eq!(s.meshes.len(), 2);
    assert_eq!(s.instances[1].mesh, s.instances[2].mesh);
    assert_eq!(s.instances[0].node_name.as_deref(), Some("slab"));
    assert_bounds(&s, [-4.0, 0.0, -2.0], [4.0, 4.0, 2.0], "Voxels.vox");
    // A pillar is three voxels in a row: one box after merging.
    let pillar = &s.meshes[s.instances[1].mesh];
    assert_eq!(
        pillar
            .primitives
            .iter()
            .map(|p| p.triangle_count())
            .sum::<usize>(),
        12
    );
    // Diffuse, metal, emissive and glass.
    assert_eq!(s.materials.len(), 4);
    let find = |prefix: &str| {
        s.materials
            .iter()
            .find(|m| m.name.as_deref().unwrap_or("").starts_with(prefix))
            .unwrap()
    };
    assert_eq!(find("metal").metallic, 1.0);
    assert!(find("emissive").emissive.max_element() > 0.5);
    let glass = find("glass");
    assert_eq!(glass.alpha_mode, AlphaMode::Blend);
    assert!((glass.base_color.w - 0.4).abs() < 1e-5);
    // Every face has its palette colour.
    let red = s.meshes[s.instances[0].mesh]
        .primitives
        .iter()
        .find(|p| {
            p.material
                == s.materials
                    .iter()
                    .position(|m| m.name.as_deref() == Some("voxel"))
        })
        .unwrap();
    let c = red.colors.as_ref().unwrap()[0];
    assert!(c.x > 0.5 && c.y < 0.05 && c.z < 0.05, "{c:?}");
}

/// An old file: no scene graph and no palette chunk.
#[test]
fn vox_legacy() {
    let bytes = std::fs::read(model("Voxels/vox/Legacy.vox")).unwrap();
    let s = load_slice(&bytes, None, &LoadOptions::default()).unwrap();
    assert_eq!(s.info.triangles, 12);
    assert_bounds(&s, [-1.0, -1.0, -1.0], [1.0, 1.0, 1.0], "Legacy.vox");
    // Palette index 2 of the default palette: 0xffccffff, a pale yellow.
    let c = s.meshes[0].primitives[0].colors.as_ref().unwrap()[0];
    assert!(
        c.x > 0.99 && c.y > 0.99 && (c.z - 0.6038).abs() < 0.01,
        "{c:?}"
    );
}

/// Cut-short and malformed files are errors, not panics.
#[test]
fn vox_rejects_garbage() {
    let full = std::fs::read(model("Voxels/vox/Voxels.vox")).unwrap();
    for len in 0..full.len() {
        let _ = load_slice(&full[..len], None, &LoadOptions::default());
    }
    let header = [b"VOX ".as_slice(), &150u32.to_le_bytes(), b"MAIN"].concat();
    assert!(load_slice(&header, None, &LoadOptions::default()).is_err());
    // A model claiming to be larger than any voxel editor makes.
    let mut huge = header.clone();
    huge.extend(0u32.to_le_bytes());
    huge.extend(24u32.to_le_bytes());
    huge.extend(b"SIZE");
    huge.extend(12u32.to_le_bytes());
    huge.extend(0u32.to_le_bytes());
    for side in [100_000u32, 100_000, 100_000] {
        huge.extend(side.to_le_bytes());
    }
    huge.extend(b"XYZI");
    huge.extend(4u32.to_le_bytes());
    huge.extend(0u32.to_le_bytes());
    huge.extend(0u32.to_le_bytes());
    assert!(load_slice(&huge, None, &LoadOptions::default()).is_err());
}

/// Gaussian splats: the same mushroom as Gaussian splatting's PLY,
/// antimatter15's `.splat` and Niantic's `.spz`.
#[test]
fn splat_formats_agree() {
    let load = |rel: &str| {
        let s = load_path(&model(rel), &LoadOptions::default()).unwrap();
        assert!(s.warnings.is_empty(), "{rel}: {:?}", s.warnings);
        assert_eq!(s.info.triangles, 0);
        assert_eq!(s.info.splats, 2400, "{rel}");
        // Standing on the ground, Y up, about 1.6 high.
        let b = s.bounds;
        assert!(
            b.min.y > -0.1 && b.min.y < 0.2 && b.max.y > 1.4 && b.max.y < 1.7,
            "{rel}: {b:?}"
        );
        s.splats.unwrap()
    };
    let ply = load("Splats/splat/Mushroom.ply");
    let splat = load("Splats/splat/Mushroom.splat");
    let spz = load("Splats/splat/Mushroom.spz");
    assert_eq!((ply.sh_degree, splat.sh_degree, spz.sh_degree), (1, 0, 1));
    let dir = glam::Vec3::new(0.6, -0.3, 0.74).normalize();
    for i in (0..2400).step_by(7) {
        for (other, what, color) in [(&splat, ".splat", 0.02), (&spz, ".spz", 0.03)] {
            let close = |a: glam::Vec3, b: glam::Vec3, tolerance: f32| {
                (a - b).abs().max_element() <= tolerance
            };
            assert!(
                close(ply.positions[i], other.positions[i], 1e-3),
                "{what} {i} position"
            );
            assert!(
                close(ply.scales[i] / other.scales[i], glam::Vec3::ONE, 0.04),
                "{what} {i} scale {} {}",
                ply.scales[i],
                other.scales[i]
            );
            assert!(
                ply.rotations[i].dot(other.rotations[i]).abs() > 0.99,
                "{what} {i} rotation"
            );
            assert!(
                (ply.colors[i] - other.colors[i]).abs().max_element() <= color,
                "{what} {i} colour {} {}",
                ply.colors[i],
                other.colors[i]
            );
        }
        // The view-dependent colour too.
        let (a, b) = (ply.color(i, dir), spz.color(i, dir));
        assert!((a - b).abs().max_element() < 0.03, "{i}: {a} {b}");
    }
    // Brighter seen from +X than from -X.
    let from_plus_x = ply.color(0, glam::Vec3::NEG_X);
    let from_minus_x = ply.color(0, glam::Vec3::X);
    assert!(
        from_plus_x.x > from_minus_x.x + 0.2,
        "{from_plus_x} {from_minus_x}"
    );
}

/// SuperSplat's compressed PLY: the same mushroom, packed per 256 splats.
#[test]
fn compressed_ply_matches_plain_ply() {
    let load = |rel: &str| {
        let s = load_path(&model(rel), &LoadOptions::default()).unwrap();
        assert!(s.warnings.is_empty(), "{rel}: {:?}", s.warnings);
        s.splats.unwrap()
    };
    let plain = load("Splats/splat/Mushroom.ply");
    let packed = load("Splats/splat/Mushroom.compressed.ply");
    assert_eq!(packed.len(), plain.len());
    assert_eq!(packed.sh_degree, 1);
    let dir = glam::Vec3::new(-0.5, 0.2, 0.84).normalize();
    for i in 0..plain.len() {
        let what = format!("splat {i}");
        assert!(
            (plain.positions[i] - packed.positions[i])
                .abs()
                .max_element()
                < 2e-3,
            "{what} position {} {}",
            plain.positions[i],
            packed.positions[i]
        );
        assert!(
            (plain.scales[i] / packed.scales[i] - glam::Vec3::ONE)
                .abs()
                .max_element()
                < 0.01,
            "{what} scale"
        );
        assert!(
            plain.rotations[i].dot(packed.rotations[i]).abs() > 0.999,
            "{what} rotation {} {}",
            plain.rotations[i],
            packed.rotations[i]
        );
        let (a, b) = (plain.color(i, dir), packed.color(i, dir));
        assert!((a - b).abs().max_element() < 0.02, "{what} colour {a} {b}");
    }
}

/// A PLY mesh (quads, vertex colours) and a point cloud.
#[test]
fn ply_mesh_and_point_cloud() {
    let mesh = load_path(&model("Splats/ply/Mesh.ply"), &LoadOptions::default()).unwrap();
    assert_eq!(mesh.info.triangles, 12);
    assert!(mesh.splats.is_none());
    assert_bounds(&mesh, [-1.0, -1.0, -1.0], [1.0, 1.0, 1.0], "Mesh.ply");
    assert!(mesh.meshes[0].primitives[0].colors.is_some());

    let points = load_path(&model("Splats/ply/Points.ply"), &LoadOptions::default()).unwrap();
    let splats = points.splats.as_ref().unwrap();
    assert_eq!(splats.len(), 2000);
    assert!(
        points.bounds.min.y < 0.2 && points.bounds.max.y > 1.8,
        "{:?}",
        points.bounds
    );
    // About as wide as the gaps between the points (~0.08).
    let size = splats.scales[0].x;
    assert!(size > 0.01 && size < 0.15, "{size}");
}

/// Cut-short splat and PLY files are errors, not panics.
#[test]
fn splat_files_reject_garbage() {
    for rel in [
        "Splats/splat/Mushroom.ply",
        "Splats/splat/Mushroom.spz",
        "Splats/splat/Mushroom.compressed.ply",
        "Splats/splat/Mushroom.splat",
        "Splats/ply/Mesh.ply",
        "Splats/ply/Points.ply",
    ] {
        let full = std::fs::read(model(rel)).unwrap();
        let step = (full.len() / 400).max(1);
        for len in (0..full.len()).step_by(step).chain(0..600.min(full.len())) {
            let _ = load_slice(&full[..len], None, &LoadOptions::default());
        }
    }
    // A header promising far more than is there.
    let ply = b"ply
format binary_little_endian 1.0
element vertex 4000000000
property float x
property float y
property float z
end_header
";
    assert!(load_slice(ply, None, &LoadOptions::default()).is_err());
}
