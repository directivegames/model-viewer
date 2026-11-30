//! KTX2 texture decoding for `KHR_texture_basisu`: ETC1S (BasisLZ) and
//! UASTC, optionally zstd-supercompressed, transcoded to RGBA8 by the
//! official Basis Universal transcoder (vendored, Apache-2.0; see
//! `vendor/NOTICE.md`). The web version (wasm32, no C++ library) uses the
//! pure-Rust port of the same transcoder, the `basisu` crate, instead. HDR
//! KTX2 files are not supported.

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
    /// The official transcoder failed, with its status code.
    Transcode(i32),
    /// The pure-Rust transcoder (web version) failed.
    Port(String),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::NotKtx2 => write!(f, "not a KTX2 file the Basis transcoder can read"),
            Error::Hdr => write!(f, "HDR KTX2 textures are not supported"),
            Error::TooLarge(w, h) => write!(f, "KTX2 texture is too large ({w}x{h})"),
            Error::Transcode(code) => write!(f, "KTX2 transcoding failed (code {code})"),
            Error::Port(e) => write!(f, "KTX2 transcoding failed ({e})"),
        }
    }
}

impl std::error::Error for Error {}

fn check_size(width: u32, height: u32) -> Result<(), Error> {
    if width == 0 || height == 0 || width > MAX_SIDE || height > MAX_SIDE {
        return Err(Error::TooLarge(width, height));
    }
    Ok(())
}

/// Decodes mip level 0 of a KTX2 file to RGBA8.
pub fn decode(data: &[u8]) -> Result<Rgba, Error> {
    if !is_ktx2(data) {
        return Err(Error::NotKtx2);
    }
    #[cfg(not(target_arch = "wasm32"))]
    return official::decode(data);
    #[cfg(target_arch = "wasm32")]
    return port::decode(data);
}

/// The vendored C++ transcoder, through `src/shim.cpp`.
#[cfg(not(target_arch = "wasm32"))]
mod official {
    use super::*;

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

    pub fn decode(data: &[u8]) -> Result<Rgba, Error> {
        let size = u32::try_from(data.len()).map_err(|_| Error::NotKtx2)?;
        let (mut width, mut height) = (0u32, 0u32);
        status(unsafe { mv_ktx2_info(data.as_ptr(), size, &mut width, &mut height) })?;
        check_size(width, height)?;
        let len = width as usize * height as usize * 4;
        let mut pixels = vec![0u8; len];
        status(unsafe { mv_ktx2_rgba(data.as_ptr(), size, pixels.as_mut_ptr(), len as u64) })?;
        Ok(Rgba {
            width,
            height,
            pixels,
        })
    }
}

/// The pure-Rust port (`basisu` crate): the web version's decoder, and
/// checked against the official one by the tests.
#[cfg(any(target_arch = "wasm32", test))]
mod port {
    use super::*;
    use basisu::{DecodeFlags, SourceFormat, TargetFormat, Transcoder};

    pub fn decode(data: &[u8]) -> Result<Rgba, Error> {
        let t = Transcoder::new(data).map_err(|_| Error::NotKtx2)?;
        // HDR sources transcode only to HDR targets.
        let hdr = matches!(
            t.source_format(),
            SourceFormat::UastcHdr4x4 | SourceFormat::AstcHdr6x6 | SourceFormat::UastcHdr6x6
        );
        if hdr || !t.supports(TargetFormat::Rgba32) {
            return Err(Error::Hdr);
        }
        let (width, height) = t.base_dimensions();
        check_size(width, height)?;
        let pixels = t
            .transcode_image(0, 0, 0, TargetFormat::Rgba32, DecodeFlags::NONE)
            .map_err(|e| Error::Port(format!("{e:?}")))?;
        if pixels.len() != width as usize * height as usize * 4 {
            return Err(Error::Port("unexpected output size".into()));
        }
        Ok(Rgba {
            width,
            height,
            pixels,
        })
    }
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
        assert!(port::decode(&KTX2_MAGIC).is_err());
    }

    /// The web version's decoder gives the same pixels as the official
    /// transcoder, for every `.ktx2` file under `MV_KTX2_DIR` (no KTX2
    /// files are checked in; skipped when it is not set).
    #[test]
    fn port_matches_official() {
        let Some(dir) = std::env::var_os("MV_KTX2_DIR") else {
            return;
        };
        let mut stack = vec![std::path::PathBuf::from(dir)];
        let mut checked = 0;
        while let Some(path) = stack.pop() {
            if path.is_dir() {
                stack.extend(std::fs::read_dir(&path).unwrap().map(|e| e.unwrap().path()));
                continue;
            }
            let Ok(data) = std::fs::read(&path) else {
                continue;
            };
            if !is_ktx2(&data) {
                continue;
            }
            let (a, b) = (official::decode(&data), port::decode(&data));
            match (a, b) {
                (Ok(a), Ok(b)) => {
                    assert_eq!((a.width, a.height), (b.width, b.height), "{path:?}");
                    assert!(a.pixels == b.pixels, "{path:?}: pixels differ");
                }
                (Err(a), Err(b)) => eprintln!("{path:?}: both fail: {a} / {b}"),
                (a, b) => panic!("{path:?}: {:?} vs {:?}", a.err(), b.err()),
            }
            checked += 1;
        }
        eprintln!("{checked} KTX2 files match");
    }
}
