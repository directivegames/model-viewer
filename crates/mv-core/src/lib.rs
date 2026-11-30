//! Platform-independent model loading for the model viewer.
//!
//! [`load_path`] and [`load_slice`] turn a glTF 2.0 file (`.glb` or `.gltf`),
//! an FBX file, or a USD file (`.usd`, `.usda`, `.usdc`, `.usdz`) into a
//! [`Scene`]: meshes with decoded vertex data, materials, decoded RGBA8
//! images, the flattened node transforms and the world-space bounds. FBX and
//! USD are converted to glTF's conventions (Y up, metres, metallic-roughness
//! materials); see the `fbx` and `usd` modules for what is kept.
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
#[cfg(not(target_arch = "wasm32"))]
mod fbx;
#[cfg(target_arch = "wasm32")]
#[path = "fbx_web.rs"]
mod fbx;
mod load;
mod scene;
mod uri;
mod usd;

pub use error::{Error, Result};
pub use load::{FILE_EXTENSIONS, Format, ImageSelection, LoadOptions, load_path, load_slice};
pub use scene::*;
