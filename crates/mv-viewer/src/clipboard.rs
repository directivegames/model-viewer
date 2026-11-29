//! Copying an image to the system clipboard (Copy View).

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

#[cfg(not(any(windows, target_os = "macos")))]
pub fn copy_image(_width: u32, _height: u32, _rgba: Vec<u8>) -> Result<(), String> {
    Err("copying images is only available on Windows and macOS".into())
}
