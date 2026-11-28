//! Platform-independent part of the thumbnail handler: bytes in, pixels out.

use std::path::Path;

use mv_thumb::{RgbaImage, ThumbOptions};

/// Largest thumbnail rendered. Explorer asks for up to 2560 px on high-DPI
/// screens; it scales a smaller bitmap up, and rendering beyond this costs
/// time without visible gain for a model.
pub const MAX_SIZE: u32 = 1024;

/// Largest file read into memory, in bytes.
/// The handler runs inside Explorer, so keep this modest.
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
    mv_thumb::render_bytes(bytes, base_dir, &options(cx))
}

/// Converts RGBA to the BGRA byte order of a 32-bit Windows DIB, keeping
/// straight (not premultiplied) alpha as `WTSAT_ARGB` expects.
pub fn to_bgra(image: &RgbaImage) -> Vec<u8> {
    let mut out = image.pixels.clone();
    for px in out.as_chunks_mut::<4>().0 {
        px.swap(0, 2);
    }
    out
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

    #[test]
    fn bgra_swaps_red_and_blue() {
        let image = RgbaImage {
            width: 1,
            height: 1,
            pixels: vec![1, 2, 3, 4],
        };
        assert_eq!(to_bgra(&image), vec![3, 2, 1, 4]);
    }
}
