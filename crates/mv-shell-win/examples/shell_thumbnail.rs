//! Asks the Windows shell for a file's thumbnail, exactly as Explorer does
//! (thumbnail cache, isolated `dllhost.exe`, registered handler), and saves
//! it as a PNG. Use it to check a registration end to end.
//!
//! ```text
//! cargo run -p mv-shell-win --example shell_thumbnail -- <model.glb> <out.png> [size]
//! ```

#[cfg(not(windows))]
fn main() {
    eprintln!("shell_thumbnail runs on Windows only");
}

#[cfg(windows)]
fn main() -> std::process::ExitCode {
    match run() {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("shell_thumbnail: {e}");
            std::process::ExitCode::FAILURE
        }
    }
}

#[cfg(windows)]
fn run() -> Result<(), String> {
    use std::ffi::c_void;
    use windows::Win32::Foundation::SIZE;
    use windows::Win32::Graphics::Gdi::{DIBSECTION, DeleteObject, GetObjectW, HGDIOBJ};
    use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};
    use windows::Win32::UI::Shell::{
        BHID_ThumbnailHandler, IShellItem, IShellItemImageFactory, IThumbnailProvider,
        SHCreateItemFromParsingName, SIIGBF_BIGGERSIZEOK, SIIGBF_THUMBNAILONLY,
    };
    use windows::core::{HSTRING, Interface};

    let args: Vec<String> = std::env::args().skip(1).collect();
    let (model, out) = match args.as_slice() {
        [m, o] | [m, o, _] | [m, o, _, _] => (m, o),
        _ => return Err("usage: shell_thumbnail <model> <out.png> [size]".into()),
    };
    let size: i32 = args
        .get(2)
        .map_or(Ok(256), |s| s.parse())
        .map_err(|_| "bad size")?;
    let path = std::path::absolute(model).map_err(|e| e.to_string())?;

    unsafe {
        CoInitializeEx(None, COINIT_APARTMENTTHREADED)
            .ok()
            .map_err(|e| e.to_string())?;
        let factory: IShellItemImageFactory =
            SHCreateItemFromParsingName(&HSTRING::from(path.as_os_str()), None)
                .map_err(|e| format!("{}: {e}", path.display()))?;
        let start = std::time::Instant::now();
        // THUMBNAILONLY: fail instead of falling back to the file type icon.
        let bitmap = factory
            .GetImage(
                SIZE { cx: size, cy: size },
                if args.get(3).is_some_and(|a| a == "--any") {
                    // What a folder view asks for: thumbnail if the type has one, else icon.
                    SIIGBF_BIGGERSIZEOK
                } else {
                    SIIGBF_THUMBNAILONLY | SIIGBF_BIGGERSIZEOK
                },
            )
            .map_err(|e| {
                // Tell a missing association apart from a failing handler.
                let lookup = factory.cast::<IShellItem>().and_then(|item| {
                    item.BindToHandler::<_, IThumbnailProvider>(None, &BHID_ThumbnailHandler)
                });
                let lookup = match lookup {
                    Ok(_) => "handler found and created in this process".to_string(),
                    Err(e) => format!("handler lookup failed: {e}"),
                };
                format!("no thumbnail: {e} ({lookup})")
            })?;
        let elapsed = start.elapsed();

        let mut section = DIBSECTION::default();
        let n = GetObjectW(
            HGDIOBJ(bitmap.0),
            size_of::<DIBSECTION>() as i32,
            Some(&mut section as *mut _ as *mut c_void),
        );
        let info = section.dsBm;
        if n == 0 || info.bmBits.is_null() || info.bmBitsPixel != 32 {
            return Err("unexpected bitmap format".into());
        }
        let (w, h) = (info.bmWidth as u32, info.bmHeight.unsigned_abs());
        let src = std::slice::from_raw_parts(
            info.bmBits as *const u8,
            (info.bmWidthBytes as u32 * h) as usize,
        );
        // The shell returns premultiplied BGRA. Its header says bottom-up, but`n        // the rows come top first (checked with the system PNG handler on`n        // Windows 11), so copy them in order and un-premultiply.
        let mut rgba = Vec::with_capacity((w * h * 4) as usize);
        for y in 0..h {
            let start = (y * info.bmWidthBytes as u32) as usize;
            for px in src[start..start + (w * 4) as usize].as_chunks::<4>().0 {
                let a = px[3];
                let un = |c: u8| {
                    if a == 0 {
                        0
                    } else {
                        ((c as u32 * 255 + a as u32 / 2) / a as u32).min(255) as u8
                    }
                };
                rgba.extend_from_slice(&[un(px[2]), un(px[1]), un(px[0]), a]);
            }
        }
        let _ = DeleteObject(HGDIOBJ(bitmap.0));
        image::save_buffer(out, &rgba, w, h, image::ExtendedColorType::Rgba8)
            .map_err(|e| format!("{out}: {e}"))?;
        println!(
            "{w}x{h} in {:.0} ms -> {out}",
            elapsed.as_secs_f64() * 1000.0
        );
    }
    Ok(())
}
