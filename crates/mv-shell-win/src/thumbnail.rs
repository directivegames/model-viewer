//! Platform-independent part of the thumbnail handler: bytes in, pixels out.
//! The size rules are shared with the macOS Quick Look extension.

pub use mv_thumb::shell::{MAX_FILE_BYTES, MAX_SIZE, options, render};

use mv_thumb::RgbaImage;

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
    fn bgra_swaps_red_and_blue() {
        let image = RgbaImage {
            width: 1,
            height: 1,
            pixels: vec![1, 2, 3, 4],
        };
        assert_eq!(to_bgra(&image), vec![3, 2, 1, 4]);
    }
}
