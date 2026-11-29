use std::fmt;

pub type Result<T> = std::result::Result<T, Error>;

/// Reasons a model cannot be loaded at all.
#[derive(Debug)]
pub enum Error {
    /// The file could not be read.
    Io(std::io::Error),
    /// The data is not valid glTF (bad JSON, bad GLB container or failed
    /// validation).
    Gltf(gltf::Error),
    /// The data is not a valid file of another format ("FBX", "USD").
    Parse {
        format: &'static str,
        message: String,
    },
    /// The model loaded but contains no triangles to show.
    Empty,
    /// The file holds animations but no meshes (an animation clip meant to
    /// be applied to a model elsewhere).
    AnimationOnly,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Io(e) => write!(f, "cannot read file: {e}"),
            Error::Gltf(e) => write!(f, "invalid or unsupported glTF: {e}"),
            Error::Parse { format, message } => {
                write!(f, "invalid or unsupported {format}: {message}")
            }
            Error::Empty => f.write_str("the model contains no triangle meshes"),
            Error::AnimationOnly => {
                f.write_str("the file contains animations but no meshes to show")
            }
        }
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Error::Io(e) => Some(e),
            Error::Gltf(e) => Some(e),
            Error::Parse { .. } | Error::Empty | Error::AnimationOnly => None,
        }
    }
}

impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Self {
        Error::Io(e)
    }
}

impl From<gltf::Error> for Error {
    fn from(e: gltf::Error) -> Self {
        Error::Gltf(e)
    }
}
