//! Platform-independent model loading for the model viewer.
//!
//! [`load_path`] and [`load_slice`] turn a glTF 2.0 file (`.glb` or `.gltf`),
//! an FBX file, a USD file (`.usd`, `.usda`, `.usdc`, `.usdz`) or a
//! MagicaVoxel `.vox` file into a [`Scene`]: meshes with decoded vertex
//! data, materials, decoded RGBA8 images, the flattened node transforms and
//! the world-space bounds. FBX, USD and `.vox` are converted to glTF's
//! conventions (Y up, metres, metallic-roughness materials); see the `fbx`,
//! `usd` and `vox` modules for what is kept.
//!
//! Gaussian splats (`.ply`, `.splat`, `.spz`) load into [`Scene::splats`]
//! ([`splat::Splats`]); a `.ply` can also hold a mesh or a point cloud (drawn
//! as small splats).
//!
//! Loading is tolerant: a texture that cannot be decoded or an external file
//! that cannot be read is skipped with a [`Warning`] instead of failing the
//! whole model, so thumbnails can still show the geometry.
//!
//! Supported extensions are listed in [`extensions::EXTENSIONS`]: Draco and
//! meshopt compression, mesh quantization, GPU instancing, KTX2 (Basis
//! Universal) and WebP textures, and the common material extensions.
//!
//! [`anim`] samples animations into poses and morphs and skins vertices on
//! the CPU (for thumbnails and bounds).

pub mod anim;
pub mod check;
mod data;
mod draco;
mod error;
pub mod extensions;
mod fbx;
mod load;
mod ply;
mod scene;
pub mod splat;
mod spz;
#[cfg(target_arch = "wasm32")]
mod ufbx_libc;
mod uri;
mod usd;
mod vox;

pub use error::{Error, Result};
pub use load::{
    FILE_EXTENSIONS, Format, ImageSelection, LoadOptions, load_path, load_slice,
    load_slice_with_files, referenced_files,
};
pub use scene::*;
