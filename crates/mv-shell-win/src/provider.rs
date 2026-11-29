//! The COM thumbnail handler and the DLL entry points.
//!
//! Explorer runs the handler in its isolated thumbnail process (`dllhost.exe`)
//! and hands it the file as a stream (`IInitializeWithStream`); the stream
//! does not say which folder the file is in, so a `.gltf` file's external
//! buffers and images cannot be loaded there (embedded ones work).
//!
//! Every method returns an `HRESULT`: errors become failure codes, and the
//! work that parses and renders untrusted files runs under [`guard`], which
//! turns a panic into `E_FAIL` instead of letting it unwind into (and abort)
//! the host process.

use std::cell::RefCell;
use std::ffi::c_void;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicIsize, Ordering};

use windows::Win32::Foundation::{
    CLASS_E_CLASSNOTAVAILABLE, CLASS_E_NOAGGREGATION, E_FAIL, E_OUTOFMEMORY, E_POINTER,
    E_UNEXPECTED, ERROR_ALREADY_INITIALIZED, ERROR_FILE_TOO_LARGE, S_FALSE, S_OK,
};
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CreateDIBSection, DIB_RGB_COLORS, HBITMAP,
};
use windows::Win32::System::Com::{
    CoTaskMemFree, IClassFactory, IClassFactory_Impl, IStream, STATFLAG_DEFAULT, STATSTG,
};
use windows::Win32::UI::Shell::PropertiesSystem::{
    IInitializeWithStream, IInitializeWithStream_Impl,
};
use windows::Win32::UI::Shell::{
    IThumbnailProvider, IThumbnailProvider_Impl, WTS_ALPHATYPE, WTSAT_ARGB,
};
use windows::core::{BOOL, GUID, HRESULT, IUnknown, Interface, Ref, Result, implement};

use crate::log::log;
use crate::thumbnail;

/// Live COM objects plus `LockServer` locks; the DLL may unload at zero.
static REFERENCES: AtomicIsize = AtomicIsize::new(0);

/// Counts one live object for `DllCanUnloadNow`.
struct Live;

impl Live {
    fn new() -> Self {
        REFERENCES.fetch_add(1, Ordering::SeqCst);
        Live
    }
}

impl Drop for Live {
    fn drop(&mut self) {
        REFERENCES.fetch_sub(1, Ordering::SeqCst);
    }
}

/// Runs `f`, turning a panic into `E_FAIL`. Needs `panic = "unwind"`, which
/// the workspace's profiles use.
fn guard<T>(f: impl FnOnce() -> Result<T>) -> Result<T> {
    catch_unwind(AssertUnwindSafe(f)).unwrap_or_else(|_| Err(E_FAIL.into()))
}

const CLSID: GUID = GUID::from_u128(crate::CLSID_THUMBNAIL_PROVIDER);

/// Explorer calls this to get the class factory for a CLSID.
///
/// # Safety
///
/// Called by COM with valid pointers (null pointers are rejected).
#[unsafe(no_mangle)]
pub unsafe extern "system" fn DllGetClassObject(
    clsid: *const GUID,
    iid: *const GUID,
    out: *mut *mut c_void,
) -> HRESULT {
    if clsid.is_null() || iid.is_null() || out.is_null() {
        return E_POINTER;
    }
    unsafe {
        *out = std::ptr::null_mut();
        if *clsid != CLSID {
            return CLASS_E_CLASSNOTAVAILABLE;
        }
        log(|| "DllGetClassObject".into());
        let factory: IClassFactory = Factory { _live: Live::new() }.into();
        factory.query(iid, out)
    }
}

/// Explorer calls this to ask whether the DLL can be unloaded.
#[unsafe(no_mangle)]
pub extern "system" fn DllCanUnloadNow() -> HRESULT {
    if REFERENCES.load(Ordering::SeqCst) == 0 {
        S_OK
    } else {
        S_FALSE
    }
}

#[implement(IClassFactory)]
struct Factory {
    _live: Live,
}

impl IClassFactory_Impl for Factory_Impl {
    fn CreateInstance(
        &self,
        outer: Ref<IUnknown>,
        iid: *const GUID,
        out: *mut *mut c_void,
    ) -> Result<()> {
        if out.is_null() || iid.is_null() {
            return Err(E_POINTER.into());
        }
        unsafe { *out = std::ptr::null_mut() };
        if !outer.is_null() {
            return Err(CLASS_E_NOAGGREGATION.into());
        }
        let provider: IUnknown = ThumbnailProvider {
            input: RefCell::new(None),
            _live: Live::new(),
        }
        .into();
        unsafe { provider.query(iid, out).ok() }
    }

    fn LockServer(&self, lock: BOOL) -> Result<()> {
        if lock.as_bool() {
            REFERENCES.fetch_add(1, Ordering::SeqCst);
        } else {
            REFERENCES.fetch_sub(1, Ordering::SeqCst);
        }
        Ok(())
    }
}

/// The model file, read in `Initialize`.
struct Input {
    bytes: Vec<u8>,
    /// The file's folder, if the stream reports a full path (for `.gltf`
    /// files with external buffers and images).
    base_dir: Option<PathBuf>,
    name: String,
}

#[implement(IInitializeWithStream, IThumbnailProvider)]
struct ThumbnailProvider {
    input: RefCell<Option<Input>>,
    _live: Live,
}

impl IInitializeWithStream_Impl for ThumbnailProvider_Impl {
    fn Initialize(&self, stream: Ref<IStream>, _mode: u32) -> Result<()> {
        let stream = stream.ok()?;
        let mut input = self
            .input
            .try_borrow_mut()
            .map_err(|_| windows::core::Error::from(E_UNEXPECTED))?;
        if input.is_some() {
            return Err(ERROR_ALREADY_INITIALIZED.to_hresult().into());
        }
        let result = guard(|| read_stream(stream));
        log(|| match &result {
            Ok(i) => format!("Initialize {} ({} bytes)", i.name, i.bytes.len()),
            Err(e) => format!("Initialize failed: {e}"),
        });
        *input = Some(result?);
        Ok(())
    }
}

impl IThumbnailProvider_Impl for ThumbnailProvider_Impl {
    fn GetThumbnail(&self, cx: u32, bitmap: *mut HBITMAP, alpha: *mut WTS_ALPHATYPE) -> Result<()> {
        if bitmap.is_null() || alpha.is_null() {
            return Err(E_POINTER.into());
        }
        let input = self
            .input
            .try_borrow()
            .map_err(|_| windows::core::Error::from(E_UNEXPECTED))?;
        let input = input.as_ref().ok_or(E_UNEXPECTED)?;
        let start = std::time::Instant::now();
        let handle = guard(|| {
            let image = thumbnail::render(&input.bytes, input.base_dir.as_deref(), cx)
                .map_err(|_| windows::core::Error::from(E_FAIL))?;
            create_bitmap(image.width, image.height, &thumbnail::to_bgra(&image))
        });
        log(|| {
            let ms = start.elapsed().as_secs_f64() * 1000.0;
            match &handle {
                Ok(_) => format!("GetThumbnail {} at {cx} px: ok in {ms:.0} ms", input.name),
                Err(e) => format!("GetThumbnail {} at {cx} px failed: {e}", input.name),
            }
        });
        let handle = handle?;
        unsafe {
            *bitmap = handle;
            *alpha = WTSAT_ARGB;
        }
        Ok(())
    }
}

/// Reads the whole stream, refusing files over [`thumbnail::MAX_FILE_BYTES`].
fn read_stream(stream: &IStream) -> Result<Input> {
    let mut stat = STATSTG::default();
    let (size, name) = match unsafe { stream.Stat(&mut stat, STATFLAG_DEFAULT) } {
        Ok(()) => {
            let name = if stat.pwcsName.is_null() {
                None
            } else {
                let name = unsafe { stat.pwcsName.to_string() }.ok();
                unsafe { CoTaskMemFree(Some(stat.pwcsName.0 as *const c_void)) };
                name
            };
            (Some(stat.cbSize), name)
        }
        Err(_) => (None, None),
    };
    if size.is_some_and(|s| s > thumbnail::MAX_FILE_BYTES) {
        return Err(ERROR_FILE_TOO_LARGE.to_hresult().into());
    }

    let mut bytes = Vec::new();
    bytes
        .try_reserve_exact(size.unwrap_or(0) as usize)
        .map_err(|_| windows::core::Error::from(E_OUTOFMEMORY))?;
    let mut chunk = vec![0u8; 1 << 20];
    loop {
        let mut read = 0u32;
        let hr = unsafe {
            stream.Read(
                chunk.as_mut_ptr().cast(),
                chunk.len() as u32,
                Some(&mut read),
            )
        };
        hr.ok()?;
        if read == 0 {
            break;
        }
        bytes.extend_from_slice(&chunk[..read as usize]);
        if bytes.len() as u64 > thumbnail::MAX_FILE_BYTES {
            return Err(ERROR_FILE_TOO_LARGE.to_hresult().into());
        }
    }

    // Shell streams name just the file; use the folder only when the name
    // is a full path.
    let name = name.unwrap_or_default();
    let base_dir = Some(PathBuf::from(&name))
        .filter(|p| p.is_absolute())
        .and_then(|p| p.parent().map(Path::to_path_buf));
    Ok(Input {
        bytes,
        base_dir,
        name,
    })
}

/// Creates a top-down 32-bit DIB section holding `bgra`.
fn create_bitmap(width: u32, height: u32, bgra: &[u8]) -> Result<HBITMAP> {
    let info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: width as i32,
            biHeight: -(height as i32),
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut bits: *mut c_void = std::ptr::null_mut();
    let bitmap = unsafe { CreateDIBSection(None, &info, DIB_RGB_COLORS, &mut bits, None, 0)? };
    if bits.is_null() {
        return Err(E_FAIL.into());
    }
    let len = (width * height * 4) as usize;
    unsafe { std::ptr::copy_nonoverlapping(bgra.as_ptr(), bits.cast::<u8>(), len.min(bgra.len())) };
    Ok(bitmap)
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::Graphics::Gdi::{BITMAP, DeleteObject, GetObjectW, HGDIOBJ};
    use windows::Win32::UI::Shell::SHCreateMemStream;

    fn model(rel: &str) -> Vec<u8> {
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../tests/models")
            .join(rel);
        std::fs::read(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
    }

    fn provider() -> IThumbnailProvider {
        let mut factory: Option<IClassFactory> = None;
        let hr = unsafe {
            DllGetClassObject(
                &CLSID,
                &IClassFactory::IID,
                &mut factory as *mut _ as *mut *mut c_void,
            )
        };
        assert_eq!(hr, S_OK);
        unsafe { factory.unwrap().CreateInstance(None) }.expect("CreateInstance")
    }

    fn init(provider: &IThumbnailProvider, bytes: &[u8]) -> Result<()> {
        let init: IInitializeWithStream = provider.cast()?;
        let stream = unsafe { SHCreateMemStream(Some(bytes)) }.expect("memory stream");
        unsafe { init.Initialize(&stream, 0) }
    }

    /// Runs the handler the way Explorer's thumbnail process does and
    /// returns (width, height, count of opaque pixels).
    fn thumbnail(bytes: &[u8], cx: u32) -> Result<(i32, i32, usize)> {
        let provider = provider();
        init(&provider, bytes)?;
        let mut bitmap = HBITMAP::default();
        let mut alpha = WTS_ALPHATYPE::default();
        unsafe { provider.GetThumbnail(cx, &mut bitmap, &mut alpha)? };
        assert_eq!(alpha, WTSAT_ARGB);
        let mut info = BITMAP::default();
        let n = unsafe {
            GetObjectW(
                HGDIOBJ(bitmap.0),
                size_of::<BITMAP>() as i32,
                Some(&mut info as *mut _ as *mut c_void),
            )
        };
        assert!(n > 0);
        assert_eq!(info.bmBitsPixel, 32);
        let len = (info.bmWidthBytes * info.bmHeight) as usize;
        let pixels = unsafe { std::slice::from_raw_parts(info.bmBits as *const u8, len) };
        let opaque = pixels
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|p| p[3] == 255)
            .count();
        unsafe {
            let _ = DeleteObject(HGDIOBJ(bitmap.0));
        }
        Ok((info.bmWidth, info.bmHeight, opaque))
    }

    #[test]
    fn renders_glb_through_com() {
        let (w, h, opaque) = thumbnail(&model("Duck/glTF-Binary/Duck.glb"), 256).unwrap();
        assert_eq!((w, h), (256, 256));
        assert!(opaque > 256 * 256 / 10, "only {opaque} opaque pixels");
    }

    #[test]
    fn caps_large_requests() {
        let (w, _, _) = thumbnail(&model("Box/glTF-Binary/Box.glb"), 2560).unwrap();
        assert_eq!(w, thumbnail::MAX_SIZE as i32);
    }

    #[test]
    fn renders_embedded_gltf() {
        let bytes = model("BoxTextured/glTF-Embedded/BoxTextured.gltf");
        assert!(thumbnail(&bytes, 128).unwrap().2 > 0);
    }

    /// FBX and USD come through the same stream; USDZ textures are read
    /// from inside the package.
    #[test]
    fn renders_fbx_and_usdz() {
        for rel in ["Cube/fbx/Cube.fbx", "Cube/usdz/Cube.usdz"] {
            let bytes = model(rel);
            assert!(thumbnail(&bytes, 128).unwrap().2 > 0, "{rel}");
        }
    }

    #[test]
    fn rejects_garbage() {
        assert!(thumbnail(b"not a model", 256).is_err());
    }

    #[test]
    fn guard_turns_panics_into_errors() {
        let r: Result<()> = guard(|| panic!("boom"));
        assert_eq!(r.unwrap_err().code(), E_FAIL);
    }

    #[test]
    fn rejects_other_classes() {
        let mut out: *mut c_void = std::ptr::null_mut();
        let other = GUID::from_u128(1);
        let hr = unsafe { DllGetClassObject(&other, &IClassFactory::IID, &mut out) };
        assert_eq!(hr, CLASS_E_CLASSNOTAVAILABLE);
        assert!(out.is_null());
    }

    #[test]
    fn initialize_twice_fails() {
        let provider = provider();
        let bytes = model("Box/glTF-Binary/Box.glb");
        init(&provider, &bytes).unwrap();
        assert!(init(&provider, &bytes).is_err());
    }
}
