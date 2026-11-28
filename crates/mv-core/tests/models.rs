//! Loads every model in `tests/models/`.

use std::path::{Path, PathBuf};

use mv_core::{AlphaMode, Error, ImageSelection, LoadOptions, load_path, load_slice};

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
