//! Updates from the project's GitHub releases, with `dg-update` from
//! dg-app-kit (shared with grit and periscope).
//!
//! At every start (if enabled) and on request, a worker thread asks GitHub
//! for the latest release. If it is newer, the window offers it; Install
//! downloads the installer for this platform (Windows setup exe, macOS disk
//! image, Linux `.tar.gz`) and checks it against the release's
//! `SHA256SUMS.txt`. A restart checks it again, installs it and starts the
//! new version, with the same model open.
//!
//! Only copies installed from a release update themselves (on Windows, with
//! the installer; on Linux, with `install.sh`), and only builds made by
//! `cargo xtask dist` look by themselves; a development build only checks
//! when asked and links to the release page. The web version only shows the
//! version and links to the releases.

#[cfg(not(target_arch = "wasm32"))]
use std::sync::{Arc, Mutex};

use semver::Version;

#[cfg(not(target_arch = "wasm32"))]
use crate::prefs::Prefs;

/// Model Viewer as the updater knows it (`app-spec.rs`, shared with `cargo
/// xtask dist`).
pub const SPEC: dg_update::AppSpec = include!("../../../../app-spec.rs");

#[cfg(not(target_arch = "wasm32"))]
pub use dg_update::{Install, Release};

/// A newer release (the web version never has one).
#[cfg(target_arch = "wasm32")]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Release {
    pub version: Version,
    pub page_url: String,
}

/// `owner/name` of the GitHub repository.
pub fn repo() -> &'static str {
    SPEC.repo
}

/// The running version. `MODELVIEWER_FAKE_VERSION` overrides it, to test
/// updating against a real release.
pub fn current_version() -> Version {
    #[cfg(not(target_arch = "wasm32"))]
    return SPEC.current_version();
    #[cfg(target_arch = "wasm32")]
    return Version::parse(SPEC.version).expect("crate version");
}

/// Where the updater is.
#[derive(Debug, Clone, PartialEq)]
pub enum Status {
    Idle,
    Checking,
    UpToDate,
    Available(Release),
    /// Bytes received of the total (0 if unknown).
    Downloading(Release, u64, u64),
    /// Downloaded and checked; a restart installs it.
    Ready(Release),
    Failed(String),
}

#[cfg(not(target_arch = "wasm32"))]
struct Shared {
    status: Status,
    prefs: Prefs,
    /// The download a restart installs.
    staged: Option<dg_update::Staged>,
}

/// The window's updater. Work happens on worker threads; `notify` is called
/// whenever the status changes (to redraw the window).
#[cfg(not(target_arch = "wasm32"))]
pub struct Updater {
    shared: Arc<Mutex<Shared>>,
    notify: Arc<dyn Fn() + Send + Sync>,
    /// The copy that would be replaced, or why this one cannot update.
    pub target: Result<Install, String>,
}

#[cfg(not(target_arch = "wasm32"))]
impl Updater {
    pub fn new(notify: impl Fn() + Send + Sync + 'static) -> Self {
        let target = dg_update::locate(&SPEC).map_err(|e| e.to_string());
        if let Ok(t) = &target {
            dg_update::cleanup(&SPEC, t, &dg_update::user_downloads());
        }
        Self {
            shared: Arc::new(Mutex::new(Shared {
                status: Status::Idle,
                prefs: Prefs::load(),
                staged: None,
            })),
            notify: Arc::new(notify),
            target,
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Shared> {
        self.shared.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn status(&self) -> Status {
        self.lock().status.clone()
    }

    pub fn auto_check(&self) -> bool {
        self.lock().prefs.check_for_updates
    }

    /// The automatic check at start: builds made by `cargo xtask dist`
    /// only (or with `MODELVIEWER_CHECK_UPDATES`), when enabled.
    pub fn start(&self) {
        let due = self.lock().prefs.check_for_updates;
        if due && SPEC.checks_enabled() {
            self.spawn_check(true);
        }
    }

    /// A check the user asked for (shows a skipped release too).
    pub fn check(&self) {
        self.spawn_check(false);
    }

    fn spawn_check(&self, automatic: bool) {
        {
            let mut s = self.lock();
            if matches!(s.status, Status::Checking | Status::Downloading(..)) {
                return;
            }
            s.status = Status::Checking;
        }
        (self.notify)();
        let shared = self.shared.clone();
        let notify = self.notify.clone();
        std::thread::spawn(move || {
            let result = dg_update::check(&SPEC);
            let mut s = shared.lock().unwrap_or_else(|e| e.into_inner());
            s.status = match result {
                Ok(Some(r))
                    if automatic
                        && s.prefs.skipped_version.as_deref() == Some(&r.version.to_string()) =>
                {
                    Status::UpToDate
                }
                Ok(Some(r)) => Status::Available(r),
                Ok(None) => Status::UpToDate,
                // A failed automatic check stays quiet: no network is normal.
                Err(_) if automatic => Status::Idle,
                Err(e) => Status::Failed(e.to_string()),
            };
            drop(s);
            notify();
        });
    }

    /// Downloads the available release; a restart installs it.
    pub fn install(&self) {
        let Ok(target) = self.target.clone() else {
            return;
        };
        let release = {
            let mut s = self.lock();
            let Status::Available(r) = &s.status else {
                return;
            };
            let r = r.clone();
            s.status = Status::Downloading(r.clone(), 0, r.asset.size);
            r
        };
        (self.notify)();
        let shared = self.shared.clone();
        let notify = self.notify.clone();
        std::thread::spawn(move || {
            let set = |status: Status, staged: Option<dg_update::Staged>| {
                let mut s = shared.lock().unwrap_or_else(|e| e.into_inner());
                s.status = status;
                s.staged = staged;
                drop(s);
                notify();
            };
            // Report about every 2% (or 1 MB) rather than every read.
            let mut last = 0;
            let result = dg_update::download(
                &SPEC,
                &release,
                &target,
                &dg_update::user_downloads(),
                |done, total| {
                    let step = (total / 50).max(1 << 20);
                    if done - last >= step || done == total {
                        last = done;
                        set(Status::Downloading(release.clone(), done, total), None);
                    }
                },
            );
            match result {
                Ok(staged) => set(Status::Ready(release.clone()), Some(staged)),
                Err(e) => set(Status::Failed(e.to_string()), None),
            }
        });
    }

    /// Installs the downloaded release and starts it with `model` open; the
    /// caller then quits. On Windows the setup installs it after this
    /// program quits, then starts it with `/OPEN=<model>`.
    pub fn restart(&self, model: Option<&std::path::Path>) -> Result<(), String> {
        let target = self.target.as_ref().map_err(Clone::clone)?;
        let staged = self
            .lock()
            .staged
            .clone()
            .ok_or("the update has not been downloaded")?;
        let mut setup = dg_update::Setup::default();
        let mut args = Vec::new();
        if let Some(model) = model {
            // `RelaunchParams` in platform/windows/installer.iss.
            setup
                .params
                .push(("OPEN".into(), model.display().to_string()));
            args.push(model.as_os_str().to_owned());
        }
        dg_update::relaunch(&SPEC, target, &staged, &setup, &args).map_err(|e| e.to_string())
    }

    /// Do not offer the available release again automatically.
    pub fn skip(&self) {
        let mut s = self.lock();
        if let Status::Available(r) = &s.status {
            s.prefs.skipped_version = Some(r.version.to_string());
            s.prefs.save();
            s.status = Status::Idle;
        }
    }

    pub fn set_auto_check(&self, on: bool) {
        let mut s = self.lock();
        s.prefs.check_for_updates = on;
        s.prefs.save();
    }
}

/// Opens a web page in the default browser (a new tab in the web version).
#[cfg(target_arch = "wasm32")]
pub fn open_url(url: &str) {
    if let Some(w) = web_sys::window() {
        let _ = w.open_with_url_and_target(url, "_blank");
    }
}

/// Opens a web page in the default browser.
#[cfg(not(target_arch = "wasm32"))]
pub fn open_url(url: &str) {
    let result = if cfg!(windows) {
        std::process::Command::new("rundll32")
            .args(["url.dll,FileProtocolHandler", url])
            .spawn()
    } else if cfg!(target_os = "macos") {
        std::process::Command::new("open").arg(url).spawn()
    } else {
        std::process::Command::new("xdg-open").arg(url).spawn()
    };
    if let Err(e) = result {
        eprintln!("ModelViewer: cannot open {url}: {e}");
    }
}

/// `--update` on the command line: check, and install if newer.
#[cfg(not(target_arch = "wasm32"))]
pub fn update_cli() -> Result<(), String> {
    dg_update::update_cli(&SPEC).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn repo_comes_from_the_manifest() {
        assert_eq!(repo(), "directivegames/model-viewer");
    }

    /// Installed copies of 0.9.1 and earlier look for these names, and the
    /// first Apple-silicon-only release must still be found by them.
    #[test]
    fn release_names_match_the_published_releases() {
        use dg_update::Platform;
        assert_eq!(
            SPEC.asset_name("0.9.1", Platform::WindowsX64),
            "ModelViewer-0.9.1-windows-x64-setup.exe"
        );
        assert_eq!(
            SPEC.asset_name("0.9.1", Platform::LinuxX64),
            "ModelViewer-0.9.1-linux-x64.tar.gz"
        );
        assert_eq!(
            SPEC.asset_suffixes(Platform::MacosArm64),
            ["-macos-arm64.dmg", "-macos-universal.dmg"]
        );
    }
}
