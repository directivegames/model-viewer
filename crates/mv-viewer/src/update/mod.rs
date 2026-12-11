//! Updates from the project's GitHub releases, with dg-app-kit's
//! `dg-update`, the same as in grit, periscope and winnow.
//!
//! `dg_update::Updater` checks at start and every 6 hours (builds made by
//! `cargo xtask dist` only), and when the user asks (Help > Check for
//! updates…). It says what to show at each step; the status bar along the
//! bottom of the window draws it (`ui/updates.rs`). Update downloads the installer
//! for this platform and checks it against the release's `SHA256SUMS.txt`;
//! Restart to update checks it again, installs it and starts the new
//! version, with the same model open.
//!
//! Only copies installed from a release update themselves (on Windows, with
//! the installer; on Linux, with `install.sh`); others offer the release
//! page. The web version only shows the version and links to the releases.

use semver::Version;

/// Model Viewer as the updater knows it (`app-spec.rs`, shared with `cargo
/// xtask dist`).
pub const SPEC: dg_update::AppSpec = include!("../../../../app-spec.rs");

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
