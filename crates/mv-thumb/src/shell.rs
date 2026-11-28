//! Settings shared by the file-browser thumbnail handlers (Windows Explorer
//! and macOS Quick Look): request size in pixels → render options.

use std::path::Path;

use crate::{RgbaImage, ThumbOptions};

/// Largest thumbnail rendered. Explorer asks for up to 2560 px on high-DPI
/// screens and Finder for up to 1024 pt at 2×; both scale a smaller bitmap
/// up, and rendering beyond this costs time without visible gain for a model.
pub const MAX_SIZE: u32 = 1024;

/// Largest file read into memory, in bytes.
/// The handlers run inside system processes, so keep this modest.
pub const MAX_FILE_BYTES: u64 = 256 * 1024 * 1024;

/// The size and supersampling used for a request of `cx` pixels.
pub fn options(cx: u32) -> ThumbOptions {
    let size = cx.clamp(16, MAX_SIZE);
    ThumbOptions {
        size,
        // 3×3 samples per pixel up to 512 px; 2×2 above keeps 1024 px fast.
        supersample: if size <= 512 { 3 } else { 2 },
        ..ThumbOptions::default()
    }
}

/// Renders a thumbnail of at most `cx` × `cx` pixels from a model file's
/// bytes. `base_dir` resolves a `.gltf` file's external buffers and images.
pub fn render(bytes: &[u8], base_dir: Option<&Path>, cx: u32) -> mv_core::Result<RgbaImage> {
    crate::render_bytes(bytes, base_dir, &options(cx))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_are_clamped() {
        assert_eq!(options(8).size, 16);
        assert_eq!(options(256).size, 256);
        assert_eq!(options(256).supersample, 3);
        assert_eq!(options(2560).size, MAX_SIZE);
        assert_eq!(options(2560).supersample, 2);
    }
}
