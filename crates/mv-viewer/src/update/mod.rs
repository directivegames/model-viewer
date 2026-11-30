//! Updates from the project's GitHub releases.
//!
//! At every start (if enabled) and on request, a worker thread
//! asks GitHub for the latest release. If it is newer, the window offers it;
//! installing downloads the installer for this platform (Windows setup exe,
//! macOS disk image, Linux `.tar.gz`), checks it against the release's
//! `SHA256SUMS.txt`, and installs it (see [`install`]). The new version runs
//! after a restart.
//!
//! Only copies installed from a release update themselves (on Windows, with
//! the installer; on Linux, with `install.sh`); a development build only
//! checks and links to the release page.

pub mod github;
pub mod install;

#[cfg(not(target_arch = "wasm32"))]
use std::io::Read;
use std::sync::{Arc, Mutex};
#[cfg(not(target_arch = "wasm32"))]
use std::time::Duration;

use semver::Version;

use crate::prefs::Prefs;
use github::Release;
use install::Install;

/// Largest download accepted (the installers are about 12 and 40 MB).
const MAX_DOWNLOAD: u64 = 200 * 1024 * 1024;

/// `owner/name` of the GitHub repository, from the crate's `repository`.
pub fn repo() -> &'static str {
    env!("CARGO_PKG_REPOSITORY")
        .trim_start_matches("https://github.com/")
        .trim_end_matches('/')
}

/// The running version. `MODELVIEWER_FAKE_VERSION` overrides it, to test
/// updating against a real release.
pub fn current_version() -> Version {
    std::env::var("MODELVIEWER_FAKE_VERSION")
        .ok()
        .and_then(|v| Version::parse(&v).ok())
        .unwrap_or_else(|| Version::parse(env!("CARGO_PKG_VERSION")).expect("crate version"))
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
    Installing(Release),
    /// Installed (Windows: downloaded, the setup runs at the restart); the
    /// new version starts after a restart.
    Installed(Release),
    Failed(String),
}

struct Shared {
    status: Status,
    prefs: Prefs,
}

/// The window's updater. Work happens on worker threads; `notify` is called
/// whenever the status changes (to redraw the window).
pub struct Updater {
    shared: Arc<Mutex<Shared>>,
    notify: Arc<dyn Fn() + Send + Sync>,
    /// The copy that would be replaced, or why this one cannot update.
    pub target: Result<Install, String>,
}

impl Updater {
    pub fn new(notify: impl Fn() + Send + Sync + 'static) -> Self {
        let target = install::locate();
        if let Ok(t) = &target {
            install::cleanup(t);
        }
        Self {
            shared: Arc::new(Mutex::new(Shared {
                status: Status::Idle,
                prefs: Prefs::load(),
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

    /// The automatic check at start: release builds only, when enabled.
    pub fn start(&self) {
        let due = self.lock().prefs.check_for_updates;
        if due && !cfg!(debug_assertions) {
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
            if matches!(
                s.status,
                Status::Checking | Status::Downloading(..) | Status::Installing(_)
            ) {
                return;
            }
            s.status = Status::Checking;
        }
        (self.notify)();
        let shared = self.shared.clone();
        let notify = self.notify.clone();
        std::thread::spawn(move || {
            let result = check_now(&current_version());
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
                Err(e) => Status::Failed(e),
            };
            drop(s);
            notify();
        });
    }

    /// Downloads and installs the available release.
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
            let set = |status: Status| {
                shared.lock().unwrap_or_else(|e| e.into_inner()).status = status;
                notify();
            };
            let result = download_and_install(
                &release,
                &target,
                |done, total| {
                    set(Status::Downloading(release.clone(), done, total));
                },
                || set(Status::Installing(release.clone())),
            );
            set(match result {
                Ok(()) => Status::Installed(release.clone()),
                Err(e) => Status::Failed(e),
            });
        });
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

#[cfg(not(target_arch = "wasm32"))]
fn agent() -> ureq::Agent {
    // The operating system's certificate store, so that company proxies
    // with their own certificate authority work.
    let tls = ureq::tls::TlsConfig::builder()
        .root_certs(ureq::tls::RootCerts::PlatformVerifier)
        .build();
    ureq::Agent::config_builder()
        .tls_config(tls)
        .timeout_connect(Some(Duration::from_secs(15)))
        .timeout_global(Some(Duration::from_secs(300)))
        .user_agent(concat!("ModelViewer/", env!("CARGO_PKG_VERSION")))
        .build()
        .into()
}

/// Asks GitHub for the latest release; `Some` if it is newer than `current`.
#[cfg(not(target_arch = "wasm32"))]
pub fn check_now(current: &Version) -> Result<Option<Release>, String> {
    let url = format!("https://api.github.com/repos/{}/releases/latest", repo());
    let mut response = agent()
        .get(&url)
        .header("Accept", "application/vnd.github+json")
        .call()
        .map_err(|e| match e {
            ureq::Error::StatusCode(404) => "no release has been published yet".to_string(),
            ureq::Error::StatusCode(403 | 429) => {
                "GitHub refused the request (rate limit); try again later".to_string()
            }
            e => format!("cannot reach GitHub: {e}"),
        })?;
    let body = response
        .body_mut()
        .read_to_string()
        .map_err(|e| format!("cannot read GitHub's reply: {e}"))?;
    github::parse_latest(&body, current, github::asset_suffixes())
}

/// Downloads `release`'s installer and checksums, verifies, and installs
/// over `target`. `progress(done, total)` reports the download;
/// `installing()` is called before the files are swapped.
#[cfg(not(target_arch = "wasm32"))]
pub fn download_and_install(
    release: &Release,
    target: &Install,
    mut progress: impl FnMut(u64, u64),
    installing: impl FnOnce(),
) -> Result<(), String> {
    let agent = agent();
    let sums = agent
        .get(&release.sums_url)
        .call()
        .and_then(|mut r| r.body_mut().read_to_string())
        .map_err(|e| format!("cannot download SHA256SUMS.txt: {e}"))?;
    let expected = github::checksum_for(&sums, &release.asset.name)
        .ok_or_else(|| format!("SHA256SUMS.txt does not list {}", release.asset.name))?;

    let mut response = agent
        .get(&release.asset.url)
        .call()
        .map_err(|e| format!("cannot download {}: {e}", release.asset.name))?;
    let total = response
        .body()
        .content_length()
        .unwrap_or(release.asset.size);
    if total > MAX_DOWNLOAD {
        return Err(format!(
            "{} is too large ({total} bytes)",
            release.asset.name
        ));
    }
    let mut reader = response
        .body_mut()
        .with_config()
        .limit(MAX_DOWNLOAD)
        .reader();
    let mut bytes = Vec::with_capacity(total as usize);
    let mut buf = vec![0u8; 256 * 1024];
    let mut last = 0;
    loop {
        let n = reader
            .read(&mut buf)
            .map_err(|e| format!("download of {} failed: {e}", release.asset.name))?;
        if n == 0 {
            break;
        }
        bytes.extend_from_slice(&buf[..n]);
        // Report about every 2% (or 1 MB) rather than every read.
        let step = (total / 50).max(1 << 20);
        if bytes.len() as u64 - last >= step {
            last = bytes.len() as u64;
            progress(last, total);
        }
    }
    progress(bytes.len() as u64, total);

    install::verify(&bytes, &expected)?;
    installing();
    install::install(target, &release.version.to_string(), &bytes)
}

/// The web version does not update itself (the page is the latest).
#[cfg(target_arch = "wasm32")]
pub fn check_now(_: &Version) -> Result<Option<Release>, String> {
    Err("not available in the web version".into())
}

#[cfg(target_arch = "wasm32")]
pub fn download_and_install(
    _: &Release,
    _: &Install,
    _: impl FnMut(u64, u64),
    _: impl FnOnce(),
) -> Result<(), String> {
    Err("not available in the web version".into())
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
pub fn update_cli() -> Result<(), String> {
    let current = current_version();
    println!("Model Viewer {current}: checking {} …", repo());
    let Some(release) = check_now(&current)? else {
        println!("Up to date.");
        return Ok(());
    };
    println!(
        "Version {} is available: {}",
        release.version, release.page_url
    );
    let target = install::locate()?;
    install::cleanup(&target);
    let mut shown = 0;
    download_and_install(
        &release,
        &target,
        |done, total| {
            let pct = (done * 100).checked_div(total).unwrap_or(0);
            if pct >= shown + 10 || done == total {
                shown = pct;
                println!("  downloaded {:.1} MB ({pct}%)", done as f64 / 1e6);
            }
        },
        || println!("  checksum OK; installing"),
    )?;
    if let Install::Setup { all_users, .. } = target {
        // The setup replaces this program, so it runs after we exit.
        install::start_setup(&release.version.to_string(), all_users, None)?;
        println!("The installer is installing {}.", release.version);
    } else {
        println!(
            "Installed {}. Start Model Viewer again to use it.",
            release.version
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn repo_comes_from_the_manifest() {
        assert_eq!(repo(), "directivegames/model-viewer");
    }
}
