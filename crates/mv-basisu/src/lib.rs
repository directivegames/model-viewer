//! KTX2 texture decoding for `KHR_texture_basisu`: ETC1S (BasisLZ) and
//! UASTC, optionally zstd-supercompressed, transcoded to RGBA8 by the
//! official Basis Universal transcoder (vendored, Apache-2.0; see
//! `vendor/NOTICE.md`). HDR KTX2 files are not supported.

use std::fmt;

/// The 12-byte KTX2 file identifier.
const KTX2_MAGIC: [u8; 12] = [
    0xAB, 0x4B, 0x54, 0x58, 0x20, 0x32, 0x30, 0xBB, 0x0D, 0x0A, 0x1A, 0x0A,
];

/// Largest image decoded, in pixels per side.
const MAX_SIDE: u32 = 16384;

/// Whether `data` starts like a KTX2 file.
pub fn is_ktx2(data: &[u8]) -> bool {
    data.starts_with(&KTX2_MAGIC)
}

/// A decoded image: RGBA8 in raster order, rows top to bottom, colour
/// values as stored (sRGB for colour textures).
pub struct Rgba {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    NotKtx2,
    Hdr,
    TooLarge(u32, u32),
    Transcode(i32),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::NotKtx2 => write!(f, "not a KTX2 file the Basis transcoder can read"),
            Error::Hdr => write!(f, "HDR KTX2 textures are not supported"),
            Error::TooLarge(w, h) => write!(f, "KTX2 texture is too large ({w}x{h})"),
            Error::Transcode(code) => write!(f, "KTX2 transcoding failed (code {code})"),
        }
    }
}

impl std::error::Error for Error {}

unsafe extern "C" {
    fn mv_ktx2_info(data: *const u8, size: u32, width: *mut u32, height: *mut u32) -> i32;
    fn mv_ktx2_rgba(data: *const u8, size: u32, out: *mut u8, out_size: u64) -> i32;
}

fn status(code: i32) -> Result<(), Error> {
    match code {
        0 => Ok(()),
        1 => Err(Error::NotKtx2),
        2 => Err(Error::Hdr),
        c => Err(Error::Transcode(c)),
    }
}

/// Decodes mip level 0 of a KTX2 file to RGBA8.
pub fn decode(data: &[u8]) -> Result<Rgba, Error> {
    if !is_ktx2(data) {
        return Err(Error::NotKtx2);
    }
    let size = u32::try_from(data.len()).map_err(|_| Error::NotKtx2)?;
    let (mut width, mut height) = (0u32, 0u32);
    status(unsafe { mv_ktx2_info(data.as_ptr(), size, &mut width, &mut height) })?;
    if width == 0 || height == 0 || width > MAX_SIDE || height > MAX_SIDE {
        return Err(Error::TooLarge(width, height));
    }
    let len = width as usize * height as usize * 4;
    let mut pixels = vec![0u8; len];
    status(unsafe { mv_ktx2_rgba(data.as_ptr(), size, pixels.as_mut_ptr(), len as u64) })?;
    Ok(Rgba {
        width,
        height,
        pixels,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_non_ktx2() {
        assert!(!is_ktx2(b"\x89PNG\r\n\x1a\n"));
        assert_eq!(decode(b"not ktx2").err(), Some(Error::NotKtx2));
        // Right magic, truncated header.
        assert!(decode(&KTX2_MAGIC).is_err());
    }
}
