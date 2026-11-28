//! Windows Explorer integration for Model Viewer.
//!
//! Built as `ModelViewerShell.dll`, an in-process COM server with one class:
//! a thumbnail handler (`IInitializeWithStream` + `IThumbnailProvider`) that
//! renders `.glb` / `.gltf` files with the CPU renderer in `mv-thumb`.
//! Explorer runs it in its isolated thumbnail process (`dllhost.exe`).
//!
//! The viewer links this crate as a library for [`register`]: the file
//! association and "Default apps" entry (per user, or for all users), and
//! the thumbnail handler (all users only; see [`register`] for why).
//!
//! On other platforms the crate is empty apart from [`thumbnail`].

// The library name gives the DLL its file name.
#![allow(non_snake_case)]
// link.exe suggests marking the COM entry points PRIVATE (left out of the
// import library); harmless, and Rust writes the export list itself.
#![allow(linker_messages)]

pub mod thumbnail;

#[cfg(windows)]
mod log;
#[cfg(windows)]
mod provider;
#[cfg(windows)]
pub mod register;

#[cfg(windows)]
pub use provider::{DllCanUnloadNow, DllGetClassObject};

/// CLSID of the thumbnail handler, `{6ACE45E0-837A-43A9-AA4B-58BF7BF3E323}`.
pub const CLSID_THUMBNAIL_PROVIDER: u128 = 0x6ACE45E0_837A_43A9_AA4B_58BF7BF3E323;

/// File name of the DLL, expected next to `ModelViewer.exe`.
pub const DLL_NAME: &str = "ModelViewerShell.dll";
