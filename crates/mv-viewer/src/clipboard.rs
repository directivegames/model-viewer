//! The system clipboard: copying an image (Copy View), reading text (a
//! link for Open URL).

/// Puts an RGBA8 image on the clipboard.
#[cfg(any(windows, target_os = "macos"))]
pub fn copy_image(width: u32, height: u32, rgba: Vec<u8>) -> Result<(), String> {
    let mut clipboard = arboard::Clipboard::new().map_err(|e| e.to_string())?;
    clipboard
        .set_image(arboard::ImageData {
            width: width as usize,
            height: height as usize,
            bytes: rgba.into(),
        })
        .map_err(|e| e.to_string())
}

/// The clipboard's text, if it holds any.
#[cfg(any(windows, target_os = "macos"))]
pub fn text() -> Option<String> {
    arboard::Clipboard::new().ok()?.get_text().ok()
}

#[cfg(not(any(windows, target_os = "macos")))]
pub fn text() -> Option<String> {
    None
}

#[cfg(not(any(windows, target_os = "macos")))]
pub fn copy_image(_width: u32, _height: u32, _rgba: Vec<u8>) -> Result<(), String> {
    Err("copying images is only available on Windows and macOS".into())
}
