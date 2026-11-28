//! macOS: files opened from Finder.
//!
//! Finder does not pass a double-clicked document on the command line; it
//! sends the running (or just launched) app an "open documents" event, which
//! AppKit hands to the application delegate's `application:openURLs:`.
//! winit 0.30 does not forward that event, so [`install_open_handler`] adds
//! the method to winit's delegate class at run time (winit itself patches
//! `NSApplication` the same way). Each file arrives as
//! [`UserEvent::Open`].

use std::ffi::{CStr, OsStr, c_char};
use std::os::unix::ffi::OsStrExt;
use std::path::PathBuf;
use std::sync::Mutex;

use objc2::runtime::{AnyClass, AnyObject, Imp, Sel};
use objc2::{class, ffi, msg_send, sel};
use winit::event_loop::EventLoopProxy;

use crate::app::UserEvent;

static PROXY: Mutex<Option<EventLoopProxy<UserEvent>>> = Mutex::new(None);

/// Adds `application:openURLs:` to the application delegate. Call after the
/// event loop is built (which creates the delegate) and before it runs
/// (`finishLaunching` delivers the documents of a Finder launch).
pub fn install_open_handler(proxy: EventLoopProxy<UserEvent>) {
    *PROXY.lock().unwrap_or_else(|e| e.into_inner()) = Some(proxy);
    // SAFETY: plain Objective-C runtime calls on the main thread; the method
    // signature matches the type encoding "v@:@@" (void, self, _cmd, two
    // objects).
    unsafe {
        let app: *mut AnyObject = msg_send![class!(NSApplication), sharedApplication];
        let delegate: *mut AnyObject = msg_send![app, delegate];
        let Some(delegate) = delegate.as_ref() else {
            eprintln!("ModelViewer: no application delegate; Finder open events are ignored");
            return;
        };
        let cls: *const AnyClass = delegate.class();
        let imp: Imp = std::mem::transmute::<
            unsafe extern "C-unwind" fn(*mut AnyObject, Sel, *mut AnyObject, *mut AnyObject),
            Imp,
        >(open_urls);
        let added = ffi::class_addMethod(
            cls.cast_mut(),
            sel!(application:openURLs:),
            imp,
            c"v@:@@".as_ptr(),
        );
        if !added.as_bool() {
            eprintln!("ModelViewer: the delegate already handles open events");
        }
    }
}

/// `-[delegate application:(NSApplication *)app openURLs:(NSArray<NSURL *> *)urls]`
unsafe extern "C-unwind" fn open_urls(
    _this: *mut AnyObject,
    _cmd: Sel,
    _app: *mut AnyObject,
    urls: *mut AnyObject,
) {
    let Some(urls) = (unsafe { urls.as_ref() }) else {
        return;
    };
    let mut paths = Vec::new();
    // SAFETY: `urls` is an NSArray of NSURL, as the method signature says.
    unsafe {
        let count: usize = msg_send![urls, count];
        for i in 0..count {
            let url: *mut AnyObject = msg_send![urls, objectAtIndex: i];
            let Some(url) = url.as_ref() else { continue };
            let is_file: bool = msg_send![url, isFileURL];
            if !is_file {
                continue;
            }
            let repr: *const c_char = msg_send![url, fileSystemRepresentation];
            if repr.is_null() {
                continue;
            }
            let bytes = CStr::from_ptr(repr).to_bytes();
            paths.push(PathBuf::from(OsStr::from_bytes(bytes)));
        }
    }
    let proxy = PROXY.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(proxy) = proxy.as_ref() {
        // One window: of several files, the last one stays open.
        for path in paths {
            let _ = proxy.send_event(UserEvent::Open(path));
        }
    }
}
