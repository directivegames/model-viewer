//! Platform-independent model loading for the model viewer.
//!
//! [`load_path`] and [`load_slice`] turn a glTF 2.0 file (`.glb` or `.gltf`)
//! into a [`Scene`]: meshes with decoded vertex data, materials, decoded RGBA8
//! images, the flattened node transforms and the world-space bounds.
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
mod data;
mod draco;
mod error;
pub mod extensions;
mod load;
mod scene;
mod uri;

pub use error::{Error, Result};
pub use load::{ImageSelection, LoadOptions, load_path, load_slice};
pub use scene::*;
