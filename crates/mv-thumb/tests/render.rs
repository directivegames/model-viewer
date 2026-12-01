//! Renders the test models and checks the output's basic shape.

use std::path::{Path, PathBuf};

use mv_thumb::{RgbaImage, ThumbOptions, render_bytes, render_file};

fn model(rel: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/models")
        .join(rel)
}

fn pixel(img: &RgbaImage, x: u32, y: u32) -> [u8; 4] {
    let i = ((y * img.width + x) * 4) as usize;
    img.pixels[i..i + 4].try_into().unwrap()
}

/// Fraction of pixels covered by the model (alpha > 0) on a transparent background.
fn coverage(img: &RgbaImage) -> f32 {
    let covered = img
        .pixels
        .as_chunks::<4>()
        .0
        .iter()
        .filter(|p| p[3] > 0)
        .count();
    covered as f32 / (img.width * img.height) as f32
}

#[test]
fn box_is_centred_and_framed() {
    let opts = ThumbOptions {
        size: 64,
        supersample: 2,
        ..Default::default()
    };
    let img = render_file(&model("Box/glTF-Binary/Box.glb"), &opts).unwrap();
    assert_eq!((img.width, img.height), (64, 64));
    assert_eq!(img.pixels.len(), 64 * 64 * 4);
    // Corners are background, the centre is the opaque model.
    assert_eq!(pixel(&img, 0, 0)[3], 0);
    assert_eq!(pixel(&img, 63, 63)[3], 0);
    assert_eq!(pixel(&img, 32, 32)[3], 255);
    // Tight framing: the cube fills a large part of the image.
    let c = coverage(&img);
    assert!(c > 0.45 && c < 0.95, "coverage {c}");
}

#[test]
fn background_is_applied() {
    let opts = ThumbOptions {
        size: 32,
        supersample: 1,
        background: [10, 20, 30, 255],
        ..Default::default()
    };
    let img = render_file(&model("Duck/glTF-Binary/Duck.glb"), &opts).unwrap();
    assert_eq!(pixel(&img, 0, 0), [10, 20, 30, 255]);
}

#[test]
fn every_model_renders_from_memory() {
    for rel in [
        "Box/glTF-Binary/Box.glb",
        "BoxTextured/glTF-Embedded/BoxTextured.gltf",
        "Duck/glTF-Binary/Duck.glb",
        "DamagedHelmet/glTF-Binary/DamagedHelmet.glb",
        "AlphaBlendModeTest/glTF-Binary/AlphaBlendModeTest.glb",
        "Cube/fbx/Cube.fbx",
        "Cube/usda/Cube.usda",
        "Cube/usdz/Cube.usdz",
        "Voxels/vox/Voxels.vox",
        "Voxels/vox/Legacy.vox",
        "Splats/splat/Mushroom.ply",
        "Splats/splat/Mushroom.splat",
        "Splats/splat/Mushroom.spz",
        "Splats/splat/Mushroom.compressed.ply",
        "Splats/ply/Mesh.ply",
        "Splats/ply/Points.ply",
    ] {
        let bytes = std::fs::read(model(rel)).unwrap();
        let img = render_bytes(
            &bytes,
            None,
            &ThumbOptions {
                size: 48,
                supersample: 1,
                ..Default::default()
            },
        )
        .unwrap();
        assert!(coverage(&img) > 0.05, "{rel} is empty");
    }
}
