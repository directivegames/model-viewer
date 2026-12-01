//! CPU thumbnail renderer.
//!
//! Renders a [`mv_core::Scene`] to an RGBA8 image without a GPU, so the same
//! code works inside Explorer's thumbnail process, Quick Look's sandbox and
//! command-line tools. It draws a three-quarter view framed tightly around the
//! model, with base colour and emissive textures, vertex colours, alpha mask
//! and blend, and simple key/fill/ambient lighting. A file with animations
//! but no mesh shows its skeleton. Gaussian splats are drawn as blended
//! ellipses over the meshes.

mod camera;
mod raster;
pub mod shell;
mod skeleton;
mod splat;
mod texture;

use std::path::Path;

use mv_core::{ImageSelection, LoadOptions, Scene};

pub use camera::Camera;

/// Thumbnail settings.
#[derive(Debug, Clone)]
pub struct ThumbOptions {
    /// Output width and height in pixels.
    pub size: u32,
    /// Samples per pixel along each axis (2 → 4 samples per pixel).
    pub supersample: u32,
    /// Background as straight-alpha RGBA8. The default is fully transparent.
    pub background: [u8; 4],
    /// Camera angle around the vertical axis, in degrees. 0 looks at the
    /// model's front (+Z); positive values move the camera to the right.
    pub yaw_degrees: f32,
    /// Camera angle above the horizon, in degrees.
    pub pitch_degrees: f32,
    /// Fraction of the image left empty around the model on its widest side.
    pub margin: f32,
}

impl Default for ThumbOptions {
    fn default() -> Self {
        Self {
            size: 256,
            supersample: 3,
            background: [0, 0, 0, 0],
            yaw_degrees: 35.0,
            pitch_degrees: 20.0,
            margin: 0.06,
        }
    }
}

/// A rendered image: tightly packed RGBA8, straight (not premultiplied) alpha,
/// sRGB colour, rows top to bottom.
#[derive(Debug, Clone)]
pub struct RgbaImage {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
}

/// The load options a thumbnail needs: no normal or occlusion maps;
/// animation-only files too (drawn as their skeleton).
pub fn load_options() -> LoadOptions {
    LoadOptions {
        images: ImageSelection::Shading,
        animation_only: true,
    }
}

/// Loads a model file and renders its thumbnail.
pub fn render_file(path: &Path, options: &ThumbOptions) -> mv_core::Result<RgbaImage> {
    let mut scene = mv_core::load_path(path, &load_options())?;
    mv_core::anim::bake_rest_pose(&mut scene);
    Ok(render(&scene, options))
}

/// Loads a model from memory and renders its thumbnail. `base_dir` resolves
/// external files of a `.gltf`; pass `None` when only the bytes are available.
pub fn render_bytes(
    bytes: &[u8],
    base_dir: Option<&Path>,
    options: &ThumbOptions,
) -> mv_core::Result<RgbaImage> {
    let mut scene = mv_core::load_slice(bytes, base_dir, &load_options())?;
    mv_core::anim::bake_rest_pose(&mut scene);
    Ok(render(&scene, options))
}

/// Renders a loaded scene. Skinned or morphed geometry is drawn as stored;
/// call [`mv_core::anim::bake_rest_pose`] first to show the rest pose. An
/// animation-only scene is drawn as its skeleton.
pub fn render(scene: &Scene, options: &ThumbOptions) -> RgbaImage {
    if scene.is_animation_only() {
        return render(&skeleton::skeleton_scene(scene), options);
    }
    let size = options.size.clamp(1, 4096);
    let ss = options.supersample.clamp(1, 4);
    let camera = Camera::fit(
        scene,
        options.yaw_degrees.to_radians(),
        options.pitch_degrees.to_radians(),
        options.margin,
    );
    let mut target = raster::Target::new(size * ss, size * ss);
    raster::draw_scene(&mut target, scene, &camera);
    if let Some(splats) = &scene.splats {
        splat::draw(&mut target, ss, splats, &camera);
    }
    target.resolve(ss, options.background)
}
