//! macOS: files opened from Finder, and the default app for glTF files.
//!
//! Finder does not pass a double-clicked document on the command line; it
//! sends the running (or just launched) app an "open documents" event, which
//! AppKit hands to the application delegate's `application:openURLs:`.
//! winit 0.30 does not forward that event, so [`install_open_handler`] adds
//! the method to winit's delegate class at run time (winit itself patches
//! `NSApplication` the same way). Each file arrives as
//! [`UserEvent::Open`].
//!
//! [`default_apps`] and [`make_default`] read and set the app Finder uses for
//! the model types (glTF, FBX, USD; NSWorkspace, macOS 12 and later). Unlike Windows,
//! macOS lets an app make itself the default; it may ask the user first.

use std::ffi::{CStr, CString, OsStr, c_char};
use std::os::unix::ffi::OsStrExt;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use block2::RcBlock;
use objc2::rc::autoreleasepool;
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

// `UTType` lives in UniformTypeIdentifiers, which nothing else links.
#[link(name = "UniformTypeIdentifiers", kind = "framework")]
unsafe extern "C" {}

/// The model types `Info.plist` declares (`LSItemContentTypes`), with the
/// extension shown to the user. `.usd` stands for `.usda` and `.usdc` too
/// (one type).
const CONTENT_TYPES: [(&str, &str); 9] = [
    (".glb", "org.khronos.glb"),
    (".gltf", "org.khronos.gltf"),
    (".fbx", "com.autodesk.fbx"),
    (".usd", "com.pixar.universal-scene-description"),
    (".usdz", "com.pixar.universal-scene-description-mobile"),
    (".vox", "com.ephtracy.magicavoxel.vox"),
    (".ply", "public.polygon-file-format"),
    (".splat", "com.antimatter15.splat"),
    (".spz", "com.nianticlabs.spz"),
];

/// Which app Finder opens one model type with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Handler {
    /// Model Viewer (any copy with this bundle identifier).
    ThisApp,
    /// Another app, by its display name.
    Other(String),
    /// No app is set or able to open the type.
    Nothing,
}

/// The default apps for the model types, as Finder sees them.
pub struct Defaults {
    /// macOS 12 or later: the NSWorkspace calls exist.
    pub supported: bool,
    /// Running from an `.app` bundle; LaunchServices only records bundles,
    /// so the bare `ModelViewer` binary cannot become the default.
    pub bundled: bool,
    /// One entry per type: (extension, handler).
    pub handlers: Vec<(&'static str, Handler)>,
}

/// `NSString` from a Rust string (autoreleased).
unsafe fn ns_string(s: &str) -> *mut AnyObject {
    let c = CString::new(s).unwrap_or_default();
    unsafe { msg_send![class!(NSString), stringWithUTF8String: c.as_ptr()] }
}

/// Rust string from an `NSString`, `None` for nil.
unsafe fn rust_string(s: *mut AnyObject) -> Option<String> {
    let s = unsafe { s.as_ref() }?;
    let p: *const c_char = unsafe { msg_send![s, UTF8String] };
    (!p.is_null()).then(|| unsafe { CStr::from_ptr(p) }.to_string_lossy().into_owned())
}

/// `UTType` for an identifier, or nil (macOS 11+; nil when undeclared).
unsafe fn ut_type(identifier: &str) -> *mut AnyObject {
    match AnyClass::get(c"UTType") {
        Some(cls) => unsafe { msg_send![cls, typeWithIdentifier: ns_string(identifier)] },
        None => std::ptr::null_mut(),
    }
}

unsafe fn workspace() -> *mut AnyObject {
    unsafe { msg_send![class!(NSWorkspace), sharedWorkspace] }
}

unsafe fn supported(ws: *mut AnyObject) -> bool {
    AnyClass::get(c"UTType").is_some()
        && unsafe { msg_send![ws, respondsToSelector: sel!(URLForApplicationToOpenContentType:)] }
}

/// This app's bundle identifier and URL, when it runs from an `.app`.
unsafe fn own_bundle() -> Option<(String, *mut AnyObject)> {
    unsafe {
        let main: *mut AnyObject = msg_send![class!(NSBundle), mainBundle];
        let id = rust_string(msg_send![main, bundleIdentifier])?;
        let path = rust_string(msg_send![main, bundlePath])?;
        path.ends_with(".app")
            .then(|| (id, msg_send![main, bundleURL]))
    }
}

/// Reads which app Finder opens each model type with.
pub fn default_apps() -> Defaults {
    autoreleasepool(|_| {
        // SAFETY: Foundation/AppKit class and instance methods with the
        // argument and return types their headers declare; every object
        // pointer is checked for nil before it is used as a receiver.
        unsafe {
            let ws = workspace();
            let own = own_bundle();
            if !supported(ws) {
                return Defaults {
                    supported: false,
                    bundled: own.is_some(),
                    handlers: Vec::new(),
                };
            }
            let own_id = own.as_ref().map(|(id, _)| id.as_str());
            let handlers = CONTENT_TYPES
                .iter()
                .map(|&(ext, identifier)| {
                    let ty = ut_type(identifier);
                    let app: *mut AnyObject = if ty.is_null() {
                        std::ptr::null_mut()
                    } else {
                        msg_send![ws, URLForApplicationToOpenContentType: ty]
                    };
                    (ext, handler_for(app, own_id))
                })
                .collect();
            Defaults {
                supported: true,
                bundled: own.is_some(),
                handlers,
            }
        }
    })
}

/// Names the app at `url` (an `NSURL`, possibly nil).
unsafe fn handler_for(url: *mut AnyObject, own_id: Option<&str>) -> Handler {
    let Some(url) = (unsafe { url.as_ref() }) else {
        return Handler::Nothing;
    };
    unsafe {
        let bundle: *mut AnyObject = msg_send![class!(NSBundle), bundleWithURL: url];
        let id = match bundle.as_ref() {
            Some(b) => rust_string(msg_send![b, bundleIdentifier]),
            None => None,
        };
        // Without a bundle (the bare binary) there is no identifier to match.
        if id.is_some() && id.as_deref() == own_id {
            return Handler::ThisApp;
        }
        let path: *mut AnyObject = msg_send![url, path];
        let fm: *mut AnyObject = msg_send![class!(NSFileManager), defaultManager];
        let name = rust_string(msg_send![fm, displayNameAtPath: path]).unwrap_or_default();
        Handler::Other(name.trim_end_matches(".app").to_string())
    }
}

/// Called once with the outcome of [`make_default`].
type Done = Box<dyn FnOnce(Result<(), String>) + Send>;

/// What [`make_default`] still waits for, shared with the completion
/// handlers (which run on a queue of the system's choosing).
struct Pending {
    remaining: usize,
    errors: Vec<String>,
    done: Option<Done>,
}

/// Makes this app the default for the model types. macOS may ask the user
/// first; `done` runs once every type has an answer, on another thread.
pub fn make_default(done: impl FnOnce(Result<(), String>) + Send + 'static) {
    autoreleasepool(|_| {
        // SAFETY: as in `default_apps`; the block's signature matches the
        // header's `void (^)(NSError *)`, and NSWorkspace copies the block.
        unsafe {
            let ws = workspace();
            let Some((_, app)) = own_bundle() else {
                return done(Err(
                    "Model Viewer is not running from its .app bundle; macOS can \
                                 only make an app bundle the default."
                        .into(),
                ));
            };
            if !supported(ws) {
                return done(Err(
                    "Changing the default app needs macOS 12 or later.".into()
                ));
            }
            let types: Vec<_> = CONTENT_TYPES
                .iter()
                .map(|&(ext, identifier)| (ext, ut_type(identifier)))
                .collect();
            let pending = Arc::new(Mutex::new(Pending {
                remaining: types.len(),
                errors: Vec::new(),
                done: Some(Box::new(done)),
            }));
            for (ext, ty) in types {
                if ty.is_null() {
                    finish(
                        &pending,
                        Some(format!("{ext}: macOS does not know this file type")),
                    );
                    continue;
                }
                let pending = pending.clone();
                let block = RcBlock::new(move |error: *mut AnyObject| {
                    let error = error.as_ref().map(|e| {
                        let text = rust_string(msg_send![e, localizedDescription]);
                        format!("{ext}: {}", text.unwrap_or_else(|| "failed".into()))
                    });
                    finish(&pending, error);
                });
                let _: () = msg_send![
                    ws,
                    setDefaultApplicationAtURL: app,
                    toOpenContentType: ty,
                    completionHandler: &*block
                ];
            }
        }
    })
}

/// Records one type's answer; the last one calls `done`.
fn finish(pending: &Mutex<Pending>, error: Option<String>) {
    let mut p = pending.lock().unwrap_or_else(|e| e.into_inner());
    p.errors.extend(error);
    p.remaining -= 1;
    if p.remaining == 0
        && let Some(done) = p.done.take()
    {
        let result = if p.errors.is_empty() {
            Ok(())
        } else {
            Err(p.errors.join("\n"))
        };
        drop(p);
        done(result);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Asks LaunchServices for the real handlers; changes nothing. A test
    /// binary is not an app bundle, so it can never be `ThisApp`.
    #[test]
    fn reads_default_apps() {
        let defaults = default_apps();
        assert!(!defaults.bundled);
        if defaults.supported {
            let exts: Vec<_> = defaults.handlers.iter().map(|(ext, _)| *ext).collect();
            assert_eq!(
                exts,
                [
                    ".glb", ".gltf", ".fbx", ".usd", ".usdz", ".vox", ".ply", ".splat", ".spz"
                ]
            );
            for (ext, handler) in &defaults.handlers {
                assert_ne!(*handler, Handler::ThisApp);
                println!("{ext}: {handler:?}");
            }
        }
    }

    #[test]
    fn make_default_needs_a_bundle() {
        let (tx, rx) = std::sync::mpsc::channel();
        make_default(move |r| tx.send(r).unwrap());
        let err = rx.recv().unwrap().unwrap_err();
        assert!(err.contains(".app bundle"), "{err}");
    }
}
