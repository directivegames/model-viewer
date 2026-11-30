//! Drag and drop onto the window on Windows: files, as winit handles them,
//! and also links dragged from a browser (winit only takes files). Replaces
//! winit's drop target on the window; OLE is already initialised by winit.

use std::cell::Cell;
use std::path::PathBuf;

use windows::Win32::Foundation::{HGLOBAL, HWND, POINTL};
use windows::Win32::System::Com::{DVASPECT_CONTENT, FORMATETC, IDataObject, TYMED_HGLOBAL};
use windows::Win32::System::DataExchange::RegisterClipboardFormatW;
use windows::Win32::System::Memory::{GlobalLock, GlobalSize, GlobalUnlock};
use windows::Win32::System::Ole::{
    CF_HDROP, CF_UNICODETEXT, DROPEFFECT, DROPEFFECT_COPY, DROPEFFECT_LINK, DROPEFFECT_NONE,
    IDropTarget, IDropTarget_Impl, RegisterDragDrop, ReleaseStgMedium, RevokeDragDrop,
};
use windows::Win32::System::SystemServices::MODIFIERKEYS_FLAGS;
use windows::Win32::UI::Shell::{DragQueryFileW, HDROP};
use windows::core::{Ref, Result, w};
use windows_core::implement;

/// Something dropped on the window.
enum Dropped {
    File(PathBuf),
    Link(String),
}

#[implement(IDropTarget)]
struct DropTarget {
    open: Box<dyn Fn(PathBuf)>,
    /// What the drag being hovered would drop, from `DragEnter`.
    accepts: Cell<DROPEFFECT>,
}

/// Takes over drops on `hwnd`; `open` gets each dropped file or link (as
/// a path, which may be a URL).
pub fn install(hwnd: isize, open: impl Fn(PathBuf) + 'static) {
    let target: IDropTarget = DropTarget {
        open: Box::new(open),
        accepts: Cell::new(DROPEFFECT_NONE),
    }
    .into();
    let hwnd = HWND(hwnd as *mut _);
    // SAFETY: a live window of this thread, whose OLE winit initialised.
    unsafe {
        let _ = RevokeDragDrop(hwnd);
        if let Err(e) = RegisterDragDrop(hwnd, &target) {
            eprintln!("ModelViewer: cannot take dropped links: {e}");
        }
    }
}

impl IDropTarget_Impl for DropTarget_Impl {
    fn DragEnter(
        &self,
        data: Ref<IDataObject>,
        _keys: MODIFIERKEYS_FLAGS,
        _pt: &POINTL,
        effect: *mut DROPEFFECT,
    ) -> Result<()> {
        let accepts = match data.ok().ok().and_then(read) {
            Some(Dropped::File(_)) => DROPEFFECT_COPY,
            Some(Dropped::Link(_)) => DROPEFFECT_LINK,
            None => DROPEFFECT_NONE,
        };
        self.accepts.set(accepts);
        set_effect(effect, accepts);
        Ok(())
    }

    fn DragOver(
        &self,
        _keys: MODIFIERKEYS_FLAGS,
        _pt: &POINTL,
        effect: *mut DROPEFFECT,
    ) -> Result<()> {
        set_effect(effect, self.accepts.get());
        Ok(())
    }

    fn DragLeave(&self) -> Result<()> {
        self.accepts.set(DROPEFFECT_NONE);
        Ok(())
    }

    fn Drop(
        &self,
        data: Ref<IDataObject>,
        _keys: MODIFIERKEYS_FLAGS,
        _pt: &POINTL,
        effect: *mut DROPEFFECT,
    ) -> Result<()> {
        let dropped = data.ok().ok().and_then(read);
        set_effect(effect, self.accepts.get());
        match dropped {
            Some(Dropped::File(path)) => (self.open)(path),
            Some(Dropped::Link(url)) => (self.open)(PathBuf::from(url)),
            None => {}
        }
        Ok(())
    }
}

/// Answers with `wanted` if the source allows it, else with what it allows
/// of copy and link.
fn set_effect(effect: *mut DROPEFFECT, wanted: DROPEFFECT) {
    if effect.is_null() {
        return;
    }
    // SAFETY: OLE passes a valid in/out pointer.
    unsafe {
        let allowed = *effect;
        *effect = if wanted == DROPEFFECT_NONE {
            DROPEFFECT_NONE
        } else if allowed.0 & wanted.0 != 0 {
            wanted
        } else if allowed.0 & DROPEFFECT_COPY.0 != 0 {
            DROPEFFECT_COPY
        } else if allowed.0 & DROPEFFECT_LINK.0 != 0 {
            DROPEFFECT_LINK
        } else {
            DROPEFFECT_NONE
        };
    }
}

/// The first file of a file drop, or the link of a URL or text drop.
fn read(data: &IDataObject) -> Option<Dropped> {
    if let Some(path) = first_file(data) {
        return Some(Dropped::File(path));
    }
    // SAFETY: registering a clipboard format name has no preconditions.
    let url_format = unsafe { RegisterClipboardFormatW(w!("UniformResourceLocatorW")) } as u16;
    [url_format, CF_UNICODETEXT.0]
        .into_iter()
        .filter_map(|f| global_bytes(data, f))
        .find_map(|bytes| link(&utf16(&bytes)))
        .map(Dropped::Link)
}

/// An http(s) link on the first line of `text`.
fn link(text: &str) -> Option<String> {
    let line = text.lines().next()?.trim();
    let lower = line.to_ascii_lowercase();
    ((lower.starts_with("https://") || lower.starts_with("http://"))
        && !line.contains(char::is_whitespace))
    .then(|| line.to_string())
}

fn utf16(bytes: &[u8]) -> String {
    let units: Vec<u16> = bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|b| u16::from_le_bytes(*b))
        .take_while(|&u| u != 0)
        .collect();
    String::from_utf16_lossy(&units)
}

fn format(cf: u16) -> FORMATETC {
    FORMATETC {
        cfFormat: cf,
        ptd: std::ptr::null_mut(),
        dwAspect: DVASPECT_CONTENT.0,
        lindex: -1,
        tymed: TYMED_HGLOBAL.0 as u32,
    }
}

/// The bytes of a format the data offers in global memory.
fn global_bytes(data: &IDataObject, cf: u16) -> Option<Vec<u8>> {
    // SAFETY: standard IDataObject use; the medium is released below.
    unsafe {
        let mut medium = data.GetData(&format(cf)).ok()?;
        let global: HGLOBAL = medium.u.hGlobal;
        let ptr = GlobalLock(global) as *const u8;
        let bytes = (!ptr.is_null()).then(|| {
            let size = GlobalSize(global);
            std::slice::from_raw_parts(ptr, size).to_vec()
        });
        let _ = GlobalUnlock(global);
        ReleaseStgMedium(&mut medium);
        bytes
    }
}

/// The first file of a file drop.
fn first_file(data: &IDataObject) -> Option<PathBuf> {
    // SAFETY: standard IDataObject use; the medium is released below.
    unsafe {
        let mut medium = data.GetData(&format(CF_HDROP.0)).ok()?;
        let drop = HDROP(medium.u.hGlobal.0);
        let len = DragQueryFileW(drop, 0, None);
        let path = (len > 0).then(|| {
            let mut buf = vec![0u16; len as usize + 1];
            let n = DragQueryFileW(drop, 0, Some(&mut buf));
            PathBuf::from(String::from_utf16_lossy(&buf[..n as usize]))
        });
        ReleaseStgMedium(&mut medium);
        path
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn links_from_text() {
        assert_eq!(
            link("https://example.com/a.glb\r\nTitle").as_deref(),
            Some("https://example.com/a.glb")
        );
        assert_eq!(link("not a link"), None);
        assert_eq!(link("https://a b"), None);
        let bytes: Vec<u8> = "hi\0junk"
            .encode_utf16()
            .flat_map(u16::to_le_bytes)
            .collect();
        assert_eq!(utf16(&bytes), "hi");
    }
}
