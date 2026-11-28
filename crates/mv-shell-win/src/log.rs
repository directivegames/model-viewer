//! Opt-in diagnostics for the thumbnail handler. Nothing is written unless
//! `%LOCALAPPDATA%\ModelViewer\shell.log` already exists; create that empty
//! file to see which process calls the handler, with which file, and what
//! happened. Delete it to stop logging. Explorer's isolated thumbnail
//! process did not write to it in testing (Windows 11 23H2).

use std::io::Write;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

fn path() -> Option<PathBuf> {
    let path = PathBuf::from(std::env::var_os("LOCALAPPDATA")?)
        .join("ModelViewer")
        .join("shell.log");
    path.is_file().then_some(path)
}

/// Appends a line if logging is on. Never fails or panics.
pub fn log(message: impl FnOnce() -> String) {
    let Some(path) = path() else { return };
    let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let exe = std::env::current_exe()
            .ok()
            .and_then(|p| p.file_name().map(|n| n.to_string_lossy().into_owned()))
            .unwrap_or_default();
        let time = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0.0, |d| d.as_secs_f64());
        if let Ok(mut f) = std::fs::OpenOptions::new().append(true).open(path) {
            let _ = writeln!(f, "{time:.3} {exe}[{}] {}", std::process::id(), message());
        }
    }));
}
