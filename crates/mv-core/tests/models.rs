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
