//! The system clipboard: copying an image (Copy View), reading text (a
//! link for Open URL).

use std::sync::Mutex;

/// One clipboard for the app's life: on X11 and Wayland the app itself
/// serves what it copied, so the clipboard must outlive the copy.
static CLIPBOARD: Mutex<Option<arboard::Clipboard>> = Mutex::new(None);

fn with<T>(
    f: impl FnOnce(&mut arboard::Clipboard) -> Result<T, arboard::Error>,
) -> Result<T, String> {
    let mut slot = CLIPBOARD.lock().unwrap_or_else(|e| e.into_inner());
    if slot.is_none() {
        *slot = Some(arboard::Clipboard::new().map_err(|e| e.to_string())?);
    }
    let clipboard = slot.as_mut().expect("set above");
    f(clipboard).map_err(|e| e.to_string())
}

/// Puts an RGBA8 image on the clipboard.
pub fn copy_image(width: u32, height: u32, rgba: Vec<u8>) -> Result<(), String> {
    with(|c| {
        c.set_image(arboard::ImageData {
            width: width as usize,
            height: height as usize,
            bytes: rgba.into(),
        })
    })
}

/// The clipboard's text, if it holds any.
pub fn text() -> Option<String> {
    with(|c| c.get_text()).ok()
}
