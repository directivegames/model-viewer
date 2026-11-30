//! Installing a downloaded release over the running copy.
//!
//! - Windows: the release's setup exe (Inno Setup,
//!   `platform/windows/installer.iss`). Only copies the installer put in
//!   place update themselves: the downloaded setup runs silently in the
//!   same mode (just me, or all users, which asks for administrator rights)
//!   and folder, after the app quits. With `/RELAUNCH=yes` it starts the
//!   app again, opening `/OPEN=<model>`.
//! - macOS: the release's disk image. It is mounted, `ModelViewer.app` is
//!   copied next to the running bundle with `ditto`, and the running bundle
//!   is renamed aside and replaced in one rename; the old bundle is deleted
//!   on the next start. Any failure puts it back.
//! - Linux: the release's `.tar.gz`. It is unpacked into a temporary
//!   folder and its `install.sh` installs it into the same place as the
//!   running copy (`<prefix>/lib/model-viewer`), which replaces files by
//!   renaming, so the running program is not disturbed.

use std::fs;
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

/// The installed copy that an update replaces.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Install {
    /// Windows: the folder the installer put `ModelViewer.exe` in, and
    /// whether it installed for all users.
    Setup { dir: PathBuf, all_users: bool },
    /// macOS: the `.app` bundle.
    Bundle(PathBuf),
    /// Linux: the folder `install.sh` put `ModelViewer` in,
    /// `<prefix>/lib/model-viewer`.
    Folder(PathBuf),
}

/// What `install.sh` leaves next to the program (Linux): how an installed
/// copy is told from a bare binary.
const UNINSTALLER: &str = "uninstall.sh";

/// Next to the bundle while it is being replaced (macOS).
const STAGING: &str = ".ModelViewer-update";
const OLD_BUNDLE: &str = ".ModelViewer-old.app";

/// Finds the installed copy this process runs from. An error says why it
/// cannot update itself (a development build, a bare binary, a copy from an
/// old release zip).
pub fn locate() -> Result<Install, String> {
    let exe = std::env::current_exe().map_err(|e| format!("cannot find the program: {e}"))?;
    let exe = exe.canonicalize().unwrap_or(exe);
    locate_from(&exe, installed_for_all_users)
}

/// `all_users(dir)`: `Some(all users?)` when the installer installed the
/// copy in `dir` (Windows).
fn locate_from(exe: &Path, all_users: impl Fn(&Path) -> Option<bool>) -> Result<Install, String> {
    if cfg!(target_os = "macos") {
        // …/ModelViewer.app/Contents/MacOS/ModelViewer
        let bundle = exe
            .parent()
            .and_then(Path::parent)
            .and_then(Path::parent)
            .filter(|b| b.extension().is_some_and(|e| e == "app"))
            .ok_or(
                "this copy is not an app bundle; download the new version from the \
                 release page instead",
            )?;
        Ok(Install::Bundle(bundle.to_path_buf()))
    } else if cfg!(target_os = "linux") {
        let dir = exe
            .parent()
            .filter(|d| d.join(UNINSTALLER).is_file())
            .ok_or(
                "this copy was not installed with install.sh; download the new version \
                 from the release page instead",
            )?;
        if !writable(dir) {
            return Err(format!(
                "Model Viewer is installed for all users in {}: download the new version \
                 from the release page and run its install.sh with sudo",
                dir.display()
            ));
        }
        Ok(Install::Folder(dir.to_path_buf()))
    } else {
        let not_installed = "this copy was not installed with the installer; download the \
                             new version from the release page instead";
        let dir = exe.parent().ok_or(not_installed)?;
        let all_users = all_users(dir).ok_or(not_installed)?;
        Ok(Install::Setup {
            dir: dir.to_path_buf(),
            all_users,
        })
    }
}

/// Whether this process can create files in `dir`.
fn writable(dir: &Path) -> bool {
    let probe = dir.join(format!(".ModelViewer-probe-{}", std::process::id()));
    let ok = fs::write(&probe, b"").is_ok();
    let _ = fs::remove_file(&probe);
    ok
}

#[cfg(windows)]
fn installed_for_all_users(dir: &Path) -> Option<bool> {
    use shell::register::{Scope, installer_scope};
    installer_scope(dir).map(|scope| scope == Scope::Machine)
}

#[cfg(not(windows))]
fn installed_for_all_users(_: &Path) -> Option<bool> {
    None
}

/// Checks the download against the SHA-256 from `SHA256SUMS.txt`.
pub fn verify(bytes: &[u8], expected_hex: &str) -> Result<(), String> {
    let actual: String = Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    if actual.eq_ignore_ascii_case(expected_hex) {
        Ok(())
    } else {
        Err(format!(
            "the download is damaged (SHA-256 {actual}, expected {expected_hex})"
        ))
    }
}

/// Where the downloaded setup for `version` waits for the restart.
fn setup_path(version: &str) -> PathBuf {
    std::env::temp_dir().join(format!("ModelViewer-{version}-setup.exe"))
}

/// Installs the release `version` from its downloaded installer: on
/// Windows, saves the setup for [`relaunch`] (or [`start_setup`]) to run;
/// on macOS, replaces the bundle from the disk image.
pub fn install(target: &Install, version: &str, download: &[u8]) -> Result<(), String> {
    match target {
        Install::Setup { .. } => {
            let path = setup_path(version);
            fs::write(&path, download).map_err(|e| format!("cannot save {}: {e}", path.display()))
        }
        Install::Bundle(bundle) => install_bundle(bundle, download),
        Install::Folder(dir) => install_folder(dir, download),
    }
}

/// Whether the update takes effect only when the app restarts through
/// [`relaunch`] (Windows: the setup runs then), rather than at any next
/// start.
pub fn installs_on_restart(target: &Install) -> bool {
    matches!(target, Install::Setup { .. })
}

/// Deletes what a previous update left behind. Errors are ignored: a file
/// may still be in use (the thumbnail DLL in Explorer's process, the setup
/// that started this process) or not writable (Program Files).
pub fn cleanup(target: &Install) {
    match target {
        Install::Setup { dir, .. } => {
            // Thumbnail DLLs the installer renamed (and zip-update leftovers).
            for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
                if entry.file_name().to_string_lossy().contains(".old") {
                    let _ = fs::remove_file(entry.path());
                }
            }
            for entry in fs::read_dir(std::env::temp_dir())
                .into_iter()
                .flatten()
                .flatten()
            {
                let name = entry.file_name().to_string_lossy().into_owned();
                if name.starts_with("ModelViewer-") && name.ends_with("-setup.exe") {
                    let _ = fs::remove_file(entry.path());
                }
            }
        }
        Install::Bundle(bundle) => {
            if let Some(parent) = bundle.parent() {
                let _ = fs::remove_dir_all(parent.join(OLD_BUNDLE));
                let _ = fs::remove_dir_all(parent.join(STAGING));
            }
        }
        Install::Folder(_) => {}
    }
}

/// Starts the new version `version` (after [`install`]), opening `model` if
/// given; the caller then exits. On Windows this runs the setup, which
/// installs and then starts the app.
pub fn relaunch(target: &Install, version: &str, model: Option<&Path>) -> Result<(), String> {
    match target {
        Install::Setup { all_users, .. } => start_setup(version, *all_users, Some(model)),
        Install::Bundle(bundle) => {
            let mut cmd = std::process::Command::new("open");
            cmd.arg("-n").arg(bundle).arg("--args");
            if let Some(m) = model {
                cmd.arg(m);
            }
            cmd.spawn()
                .map(drop)
                .map_err(|e| format!("cannot start the new version: {e}"))
        }
        Install::Folder(dir) => {
            let mut cmd = std::process::Command::new(dir.join("ModelViewer"));
            if let Some(m) = model {
                cmd.arg(m);
            }
            cmd.spawn()
                .map(drop)
                .map_err(|e| format!("cannot start the new version: {e}"))
        }
    }
}

/// Runs the downloaded setup for `version` without waiting for it (it
/// replaces this program, so the caller exits). `relaunch`: start the app
/// afterwards, opening the model.
pub fn start_setup(
    version: &str,
    all_users: bool,
    relaunch: Option<Option<&Path>>,
) -> Result<(), String> {
    std::process::Command::new(setup_path(version))
        .args(setup_args(all_users, relaunch))
        .spawn()
        .map(drop)
        .map_err(|e| format!("cannot start the installer: {e}"))
}

/// The setup's command line. It keeps the folder and tasks of the
/// installed copy (Inno Setup reads them from the uninstall entry).
fn setup_args(all_users: bool, relaunch: Option<Option<&Path>>) -> Vec<String> {
    let mut args: Vec<String> = [
        "/SILENT",
        "/SUPPRESSMSGBOXES",
        "/NORESTART",
        "/SP-",
        if all_users {
            "/ALLUSERS"
        } else {
            "/CURRENTUSER"
        },
    ]
    .map(String::from)
    .into();
    if let Some(model) = relaunch {
        args.push("/RELAUNCH=yes".into());
        if let Some(m) = model {
            args.push(format!("/OPEN={}", m.display()));
        }
    }
    args
}

/// Mounts the disk image, copies its app next to `bundle` and swaps it in.
#[cfg(target_os = "macos")]
fn install_bundle(bundle: &Path, dmg: &[u8]) -> Result<(), String> {
    use std::process::Command;

    let parent = bundle.parent().ok_or("the app has no parent folder")?;
    let app_name = bundle.file_name().ok_or("the app has no name")?.to_owned();
    let staging = parent.join(STAGING);
    let _ = fs::remove_dir_all(&staging);
    fs::create_dir_all(&staging)
        .map_err(|e| format!("cannot write to {}: {e}", parent.display()))?;
    let fail = |e: String| {
        let _ = fs::remove_dir_all(&staging);
        e
    };
    let scratch = std::env::temp_dir().join(format!("ModelViewer-update-{}", std::process::id()));
    let _ = fs::remove_dir_all(&scratch);
    let mount = scratch.join("mount");
    fs::create_dir_all(&mount).map_err(|e| fail(format!("{}: {e}", scratch.display())))?;
    let image = scratch.join("update.dmg");
    let result = (|| {
        fs::write(&image, dmg).map_err(|e| format!("cannot save the disk image: {e}"))?;
        run(Command::new("hdiutil")
            .args([
                "attach",
                "-nobrowse",
                "-readonly",
                "-noautoopen",
                "-mountpoint",
            ])
            .arg(&mount)
            .arg(&image))?;
        // ditto keeps permissions, symbolic links and the code signature.
        let copied = run(Command::new("ditto")
            .arg(mount.join("ModelViewer.app"))
            .arg(staging.join("ModelViewer.app")));
        if run(Command::new("hdiutil").arg("detach").arg(&mount)).is_err() {
            let _ = run(Command::new("hdiutil")
                .args(["detach", "-force"])
                .arg(&mount));
        }
        copied
    })();
    let _ = fs::remove_dir_all(&scratch);
    result.map_err(fail)?;

    let new_app = staging.join("ModelViewer.app");
    if !new_app.join("Contents/Info.plist").is_file() {
        return Err(fail("the disk image has no ModelViewer.app".into()));
    }
    let old = parent.join(OLD_BUNDLE);
    let _ = fs::remove_dir_all(&old);
    fs::rename(bundle, &old)
        .map_err(|e| fail(format!("cannot replace {}: {e}", bundle.display())))?;
    if let Err(e) = fs::rename(&new_app, parent.join(&app_name)) {
        let _ = fs::rename(&old, bundle);
        return Err(fail(format!("cannot replace {}: {e}", bundle.display())));
    }
    let _ = fs::remove_dir_all(&staging);
    Ok(())
}

#[cfg(not(target_os = "macos"))]
fn install_bundle(_: &Path, _: &[u8]) -> Result<(), String> {
    Err("app bundles update only on macOS".into())
}

/// Unpacks the release archive and runs its `install.sh` for the prefix
/// `dir` was installed under (`<prefix>/lib/model-viewer`).
fn install_folder(dir: &Path, archive: &[u8]) -> Result<(), String> {
    use std::process::Command;

    let prefix = dir
        .parent()
        .and_then(Path::parent)
        .ok_or("cannot tell where Model Viewer is installed")?;
    let scratch = std::env::temp_dir().join(format!("ModelViewer-update-{}", std::process::id()));
    let _ = fs::remove_dir_all(&scratch);
    let unpacked = scratch.join("unpacked");
    fs::create_dir_all(&unpacked).map_err(|e| format!("{}: {e}", scratch.display()))?;
    let result = (|| {
        let file = scratch.join("update.tar.gz");
        fs::write(&file, archive).map_err(|e| format!("cannot save the download: {e}"))?;
        run(Command::new("tar")
            .arg("-xzf")
            .arg(&file)
            .arg("-C")
            .arg(&unpacked))?;
        // One folder, ModelViewer-<version>-linux-<arch>, holding install.sh.
        let script = fs::read_dir(&unpacked)
            .map_err(|e| e.to_string())?
            .flatten()
            .map(|e| e.path().join("install.sh"))
            .find(|p| p.is_file())
            .ok_or("the download has no install.sh")?;
        run(Command::new("sh").arg(&script).arg("--prefix").arg(prefix))
    })();
    let _ = fs::remove_dir_all(&scratch);
    result
}

/// Runs a command; its error output becomes the error.
fn run(cmd: &mut std::process::Command) -> Result<(), String> {
    let program = cmd.get_program().to_string_lossy().into_owned();
    let out = cmd
        .output()
        .map_err(|e| format!("cannot run {program}: {e}"))?;
    if out.status.success() {
        Ok(())
    } else {
        Err(format!(
            "{program} failed: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("mv-update-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn verifies_sha256() {
        let empty = "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855";
        assert!(verify(b"", empty).is_ok());
        assert!(verify(b"", &empty.to_uppercase()).is_ok());
        assert!(verify(b"x", empty).unwrap_err().contains("damaged"));
    }

    #[test]
    fn setup_command_line() {
        assert_eq!(
            setup_args(false, None),
            [
                "/SILENT",
                "/SUPPRESSMSGBOXES",
                "/NORESTART",
                "/SP-",
                "/CURRENTUSER"
            ]
        );
        let model = Path::new(r"C:\Models\A duck.glb");
        let args = setup_args(true, Some(Some(model)));
        assert_eq!(
            args[4..],
            ["/ALLUSERS", "/RELAUNCH=yes", r"/OPEN=C:\Models\A duck.glb"]
        );
        assert_eq!(setup_args(true, Some(None))[5..], ["/RELAUNCH=yes"]);
    }

    #[test]
    fn locating() {
        if cfg!(target_os = "macos") {
            let exe = Path::new("/Applications/ModelViewer.app/Contents/MacOS/ModelViewer");
            assert_eq!(
                locate_from(exe, |_| None),
                Ok(Install::Bundle("/Applications/ModelViewer.app".into()))
            );
            assert!(locate_from(Path::new("/usr/local/bin/ModelViewer"), |_| None).is_err());
        } else if cfg!(target_os = "linux") {
            let exe = Path::new("/usr/local/bin/ModelViewer");
            assert!(
                locate_from(exe, |_| None)
                    .unwrap_err()
                    .contains("not installed with install.sh")
            );
            let dir = temp_dir("folder");
            fs::write(dir.join(UNINSTALLER), b"").unwrap();
            assert_eq!(
                locate_from(&dir.join("ModelViewer"), |_| None),
                Ok(Install::Folder(dir.clone()))
            );
            let _ = fs::remove_dir_all(&dir);
        } else {
            let exe = Path::new(r"C:\Program Files\Model Viewer\ModelViewer.exe");
            assert!(
                locate_from(exe, |_| None)
                    .unwrap_err()
                    .contains("not installed with the installer")
            );
            assert_eq!(
                locate_from(exe, |_| Some(true)),
                Ok(Install::Setup {
                    dir: r"C:\Program Files\Model Viewer".into(),
                    all_users: true
                })
            );
        }
    }

    #[test]
    fn saves_the_setup_and_cleans_up() {
        let dir = temp_dir("setup");
        fs::write(dir.join("ModelViewerShell.dll.20261129.old"), b"").unwrap();
        fs::write(dir.join("ModelViewer.exe"), b"exe").unwrap();
        let target = Install::Setup {
            dir: dir.clone(),
            all_users: false,
        };
        let version = format!("0.0.0-test.{}", std::process::id());
        install(&target, &version, b"setup").unwrap();
        assert_eq!(fs::read(setup_path(&version)).unwrap(), b"setup");
        cleanup(&target);
        assert!(!setup_path(&version).exists());
        let left: Vec<_> = fs::read_dir(&dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        assert_eq!(left, ["ModelViewer.exe"]);
        let _ = fs::remove_dir_all(&dir);
    }

    /// A disk image like the release's, made with hdiutil.
    #[cfg(target_os = "macos")]
    #[test]
    fn replaces_bundle_from_disk_image() {
        use std::os::unix::fs::PermissionsExt;
        use std::process::Command;

        let dir = temp_dir("bundle");
        let bundle = dir.join("ModelViewer.app");
        fs::create_dir_all(bundle.join("Contents/MacOS")).unwrap();
        fs::write(bundle.join("Contents/Info.plist"), b"old").unwrap();
        fs::write(bundle.join("Contents/MacOS/ModelViewer"), b"old bin").unwrap();

        let content = dir.join("image");
        let new_app = content.join("ModelViewer.app/Contents/MacOS");
        fs::create_dir_all(&new_app).unwrap();
        fs::write(content.join("ModelViewer.app/Contents/Info.plist"), b"new").unwrap();
        fs::write(new_app.join("ModelViewer"), b"new bin").unwrap();
        fs::set_permissions(
            new_app.join("ModelViewer"),
            fs::Permissions::from_mode(0o755),
        )
        .unwrap();
        fs::write(content.join("README.txt"), b"readme").unwrap();
        let dmg = dir.join("test.dmg");
        run(Command::new("hdiutil")
            .args([
                "create",
                "-volname",
                "MV test",
                "-fs",
                "HFS+",
                "-format",
                "UDZO",
                "-srcfolder",
            ])
            .arg(&content)
            .arg(&dmg))
        .unwrap();

        let target = Install::Bundle(bundle.clone());
        assert!(install(&target, "9.9.9", b"not a disk image").is_err());
        assert_eq!(
            fs::read(bundle.join("Contents/Info.plist")).unwrap(),
            b"old"
        );

        install(&target, "9.9.9", &fs::read(&dmg).unwrap()).unwrap();
        let bin = bundle.join("Contents/MacOS/ModelViewer");
        assert_eq!(fs::read(&bin).unwrap(), b"new bin");
        let mode = fs::metadata(&bin).unwrap().permissions().mode();
        assert_eq!(mode & 0o111, 0o111, "executable bit");
        assert!(dir.join(OLD_BUNDLE).is_dir());
        assert!(!dir.join(STAGING).exists());
        cleanup(&target);
        assert!(!dir.join(OLD_BUNDLE).exists());
        let _ = fs::remove_dir_all(&dir);
    }
}
