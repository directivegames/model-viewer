//! C interface to the thumbnail renderer for the macOS Quick Look thumbnail
//! extension (`platform/macos/quicklook/`). The extension is a small Swift
//! `QLThumbnailProvider` that links this crate's static library and calls
//! [`mv_quicklook_render`]; see `include/mv_quicklook.h`.
//!
//! Nothing here is macOS-specific, so it builds and is tested on every
//! platform.

use std::ffi::{CStr, c_char};
use std::path::Path;
use std::ptr;

use mv_thumb::shell::{self, MAX_FILE_BYTES};

/// An image handed to C: RGBA8, premultiplied alpha, rows top to bottom.
#[repr(C)]
#[derive(Debug)]
pub struct MvImage {
    pub width: u32,
    pub height: u32,
    pub pixels: *mut u8,
    pub len: usize,
}

impl MvImage {
    const EMPTY: MvImage = MvImage {
        width: 0,
        height: 0,
        pixels: ptr::null_mut(),
        len: 0,
    };
}

pub const MV_OK: i32 = 0;
pub const MV_BAD_ARGUMENT: i32 = 1;
pub const MV_READ_FAILED: i32 = 2;
pub const MV_TOO_LARGE: i32 = 3;
pub const MV_LOAD_FAILED: i32 = 4;
pub const MV_PANIC: i32 = 5;

/// Renders a thumbnail of the model file at `path`, at most `max_size`
/// pixels square. See `mv_quicklook.h`.
///
/// # Safety
/// `path` must be null or a NUL-terminated string; `out` must be null or
/// point to writable memory for an `MvImage`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn mv_quicklook_render(
    path: *const c_char,
    max_size: u32,
    out: *mut MvImage,
) -> i32 {
    if path.is_null() || out.is_null() {
        return MV_BAD_ARGUMENT;
    }
    // SAFETY: checked for null above; the caller promises valid memory.
    unsafe { out.write(MvImage::EMPTY) };
    let Ok(path) = unsafe { CStr::from_ptr(path) }.to_str() else {
        return MV_BAD_ARGUMENT;
    };
    let path = Path::new(path);
    // A panic must not cross into Swift (it would abort the extension).
    let result = std::panic::catch_unwind(|| render(path, max_size));
    match result {
        Ok(Ok(image)) => {
            unsafe { out.write(image) };
            MV_OK
        }
        Ok(Err(code)) => code,
        Err(_) => MV_PANIC,
    }
}

/// Releases an image from [`mv_quicklook_render`].
///
/// # Safety
/// `image` must be null or point to an `MvImage` that is empty or was filled
/// by `mv_quicklook_render` and not freed since.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn mv_quicklook_free(image: *mut MvImage) {
    if image.is_null() {
        return;
    }
    let image = unsafe { &mut *image };
    if !image.pixels.is_null() {
        // SAFETY: made by `Box::<[u8]>::into_raw` in `render` with this length.
        drop(unsafe { Box::from_raw(ptr::slice_from_raw_parts_mut(image.pixels, image.len)) });
    }
    *image = MvImage::EMPTY;
}

fn render(path: &Path, max_size: u32) -> Result<MvImage, i32> {
    let size = std::fs::metadata(path).map_err(|_| MV_READ_FAILED)?.len();
    if size > MAX_FILE_BYTES {
        return Err(MV_TOO_LARGE);
    }
    let bytes = std::fs::read(path).map_err(|_| MV_READ_FAILED)?;
    // A .gltf's buffers and images sit next to it. Quick Look's sandbox may
    // only allow reading the file itself, in which case the load fails.
    let image = shell::render(&bytes, path.parent(), max_size).map_err(|_| MV_LOAD_FAILED)?;
    let mut pixels = image.pixels;
    premultiply(&mut pixels);
    let pixels = pixels.into_boxed_slice();
    let len = pixels.len();
    Ok(MvImage {
        width: image.width,
        height: image.height,
        pixels: Box::into_raw(pixels).cast::<u8>(),
        len,
    })
}

/// Straight to premultiplied alpha, which Core Graphics expects for RGBA8.
fn premultiply(pixels: &mut [u8]) {
    for px in pixels.as_chunks_mut::<4>().0 {
        let a = u32::from(px[3]);
        if a < 255 {
            for c in &mut px[..3] {
                *c = ((u32::from(*c) * a + 127) / 255) as u8;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::CString;

    fn fixture() -> std::path::PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/models/Duck/glTF-Binary/Duck.glb")
    }

    #[test]
    fn renders_and_frees() {
        let path = CString::new(fixture().to_str().unwrap()).unwrap();
        let mut image = MvImage::EMPTY;
        let code = unsafe { mv_quicklook_render(path.as_ptr(), 128, &mut image) };
        assert_eq!(code, MV_OK);
        assert_eq!((image.width, image.height), (128, 128));
        assert_eq!(image.len, 128 * 128 * 4);
        let px = unsafe { std::slice::from_raw_parts(image.pixels, image.len) };
        assert!(
            px.as_chunks::<4>().0.iter().any(|p| p[3] == 255),
            "no opaque pixels"
        );
        assert!(
            px.as_chunks::<4>()
                .0
                .iter()
                .all(|p| p[..3].iter().all(|&c| c <= p[3])),
            "not premultiplied"
        );
        unsafe { mv_quicklook_free(&mut image) };
        assert!(image.pixels.is_null());
        unsafe { mv_quicklook_free(&mut image) };
    }

    #[test]
    fn reports_errors() {
        let mut image = MvImage::EMPTY;
        let missing = CString::new("/no/such/file.glb").unwrap();
        let code = unsafe { mv_quicklook_render(missing.as_ptr(), 128, &mut image) };
        assert_eq!(code, MV_READ_FAILED);
        assert!(image.pixels.is_null());
        assert_eq!(
            unsafe { mv_quicklook_render(ptr::null(), 128, &mut image) },
            MV_BAD_ARGUMENT
        );

        let dir = std::env::temp_dir().join(format!("mv-quicklook-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let junk = dir.join("junk.glb");
        std::fs::write(&junk, b"not a model").unwrap();
        let junk = CString::new(junk.to_str().unwrap()).unwrap();
        let code = unsafe { mv_quicklook_render(junk.as_ptr(), 128, &mut image) };
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(code, MV_LOAD_FAILED);
    }

    #[test]
    fn premultiplies() {
        let mut px = [200, 100, 50, 128, 10, 20, 30, 255, 99, 99, 99, 0];
        premultiply(&mut px);
        assert_eq!(px, [100, 50, 25, 128, 10, 20, 30, 255, 0, 0, 0, 0]);
    }
}
