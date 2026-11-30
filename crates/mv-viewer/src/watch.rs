//! Watches the open model's file and reports when it changes, so a model
//! exported again from a 3D app reloads by itself. It polls the file's
//! modification time and size twice a second (no extra dependency) and
//! reports a change once the file has stopped changing, so a file still
//! being written is not loaded half-done.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};

const POLL: Duration = Duration::from_millis(500);

/// What identifies a version of the file.
type Stamp = (SystemTime, u64);

#[derive(Default)]
struct State {
    path: Option<PathBuf>,
    /// The version last loaded or reported.
    seen: Option<Stamp>,
    /// A newer version seen on the last poll, reported if it is still the
    /// same on the next.
    pending: Option<Stamp>,
}

pub struct Watcher {
    state: Arc<Mutex<State>>,
}

impl Watcher {
    /// Starts the polling thread; `changed` is called (on that thread)
    /// with the watched path when the file has changed.
    pub fn new(changed: impl Fn(PathBuf) + Send + 'static) -> Watcher {
        let state = Arc::new(Mutex::new(State::default()));
        let shared = state.clone();
        std::thread::Builder::new()
            .name("file watcher".into())
            .spawn(move || {
                loop {
                    std::thread::sleep(POLL);
                    let report = {
                        let mut s = shared.lock().unwrap_or_else(|e| e.into_inner());
                        poll(&mut s)
                    };
                    if let Some(path) = report {
                        changed(path);
                    }
                }
            })
            .ok();
        Watcher { state }
    }

    /// Watches `path` from its current version on (`None`: nothing).
    pub fn watch(&self, path: Option<&Path>) {
        let mut s = self.state.lock().unwrap_or_else(|e| e.into_inner());
        s.path = path.map(Path::to_path_buf);
        s.seen = path.and_then(stamp);
        s.pending = None;
    }
}

fn stamp(path: &Path) -> Option<Stamp> {
    let m = std::fs::metadata(path).ok()?;
    Some((m.modified().ok()?, m.len()))
}

/// One poll: the path to report, if its file changed and has settled.
fn poll(s: &mut State) -> Option<PathBuf> {
    let path = s.path.clone()?;
    step(s, stamp(&path)).then_some(path)
}

/// Moves the state on by one observation of the file (`None`: missing,
/// e.g. while an exporter replaces it); whether to report a change.
fn step(s: &mut State, now: Option<Stamp>) -> bool {
    let Some(now) = now else {
        s.pending = None;
        return false;
    };
    if Some(now) == s.seen {
        s.pending = None;
        return false;
    }
    if s.pending == Some(now) {
        s.seen = Some(now);
        s.pending = None;
        return true;
    }
    s.pending = Some(now);
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reports_once_the_file_settles() {
        let t = |s: u64| (SystemTime::UNIX_EPOCH + Duration::from_secs(s), 100);
        let mut s = State {
            path: Some(PathBuf::from("x")),
            seen: Some(t(1)),
            pending: None,
        };
        assert!(!step(&mut s, Some(t(1))));
        // Being written: different on every poll.
        assert!(!step(&mut s, Some(t(2))));
        assert!(!step(&mut s, Some(t(3))));
        // Missing for a moment while it is replaced.
        assert!(!step(&mut s, None));
        assert!(!step(&mut s, Some(t(4))));
        // The same twice: report it once.
        assert!(step(&mut s, Some(t(4))));
        assert!(!step(&mut s, Some(t(4))));
    }

    #[test]
    fn notices_a_real_file_changing() {
        let dir = std::env::temp_dir().join(format!("mv-watch-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("model.glb");
        std::fs::write(&file, b"one").unwrap();
        let mut s = State {
            path: Some(file.clone()),
            seen: stamp(&file),
            pending: None,
        };
        assert_eq!(poll(&mut s), None);
        std::fs::write(&file, b"two, longer").unwrap();
        assert_eq!(poll(&mut s), None);
        assert_eq!(poll(&mut s), Some(file.clone()));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
