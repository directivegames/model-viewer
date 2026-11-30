//! FBX in the web version: ufbx is a C library, not built for wasm32, so
//! FBX files are refused with a message.

use std::path::Path;

use crate::{Error, LoadOptions, Result, Scene};

fn unsupported() -> Error {
    Error::Parse {
        format: "FBX",
        message: "FBX files cannot be opened in the web version".into(),
    }
}

pub fn load_path(_: &Path, _: &LoadOptions) -> Result<Scene> {
    Err(unsupported())
}

pub fn load_slice(_: &[u8], _: Option<&Path>, _: &LoadOptions) -> Result<Scene> {
    Err(unsupported())
}
