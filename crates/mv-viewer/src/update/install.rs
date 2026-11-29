//! Installing a downloaded release zip over the running copy.
//!
//! - Windows: the zip holds one folder with `ModelViewer.exe`,
//!   `ModelViewerShell.dll` and text files. Each file is written next to the
//!   running one as `<name>.new`; the current file is renamed to
//!   `<name>.old` (Windows allows renaming a running exe, and a DLL that
//!   Explorer has loaded) and the new one takes its name. The `.old` files
//!   are deleted on the next start.
//! - macOS: the zip holds `ModelViewer.app`. It is extracted next to the
//!   running bundle, which is renamed aside and replaced in one rename; the
//!   old bundle is deleted on the next start.
//!
//! Any failure puts back what was already replaced.

use std::fs;
use std::io::{Cursor, Read};
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

/// The installed copy that an update replaces.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Install {
    /// Windows: the folder of `ModelViewer.exe` (with the thumbnail DLL).
    Folder(PathBuf),
    /// macOS: the `.app` bundle.
    Bundle(PathBuf),
}

const EXE: &str = "ModelViewer.exe";
const DLL: &str = "ModelViewerShell.dll";
/// Next to the bundle while it is being replaced (macOS).
const STAGING: &str = ".ModelViewer-update";
const OLD_BUNDLE: &str = ".ModelViewer-old.app";

/// Finds the installed copy this process runs from. An error says why it
/// cannot update itself (a development build, or a bare binary).
pub fn locate() -> Result<Install, String> {
    let exe = std::env::current_exe().map_err(|e| format!("cannot find the program: {e}"))?;
    let exe = exe.canonicalize().unwrap_or(exe);
    locate_from(&exe)
}

fn locate_from(exe: &Path) -> Result<Install, String> {
    let not_packaged = "this copy was not installed from a release zip; download the new \
                        version from the release page instead";
    if cfg!(target_os = "macos") {
        // …/ModelViewer.app/Contents/MacOS/ModelViewer
        let bundle = exe
            .parent()
            .and_then(Path::parent)
            .and_then(Path::parent)
            .filter(|b| b.extension().is_some_and(|e| e == "app"))
            .ok_or(not_packaged)?;
        Ok(Install::Bundle(bundle.to_path_buf()))
    } else {
        let dir = exe.parent().ok_or(not_packaged)?;
        // A development build (target/release has the DLL too) must not
        // replace itself with a release.
        if dir.join(DLL).is_file() && !dir.ends_with("target/release") {
            Ok(Install::Folder(dir.to_path_buf()))
        } else {
            Err(not_packaged.into())
        }
    }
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

/// Replaces the installed copy with the release in `zip`.
pub fn install(target: &Install, zip: &[u8]) -> Result<(), String> {
    match target {
        Install::Folder(dir) => install_folder(dir, zip),
        Install::Bundle(bundle) => install_bundle(bundle, zip),
    }
}

/// Deletes what a previous update left behind (`.old` files, the old bundle,
/// an interrupted staging folder). Errors are ignored: a file may still be
/// in use (the thumbnail DLL in Explorer's process) and goes next time.
pub fn cleanup(target: &Install) {
    match target {
        Install::Folder(dir) => {
            for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
                let name = entry.file_name().to_string_lossy().into_owned();
                if name.ends_with(".new") || name.contains(".old") {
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
    }
}

/// Starts the installed copy (the new version, after `install`), opening
/// `model` if given. The caller then exits.
pub fn relaunch(target: &Install, model: Option<&Path>) -> Result<(), String> {
    let mut cmd = match target {
        Install::Folder(dir) => std::process::Command::new(dir.join(EXE)),
        Install::Bundle(bundle) => {
            let mut c = std::process::Command::new("open");
            c.arg("-n").arg(bundle).arg("--args");
            c
        }
    };
    if let Some(m) = model {
        cmd.arg(m);
    }
    cmd.spawn()
        .map(drop)
        .map_err(|e| format!("cannot start the new version: {e}"))
}

/// The files of a release zip, below its single top-level folder.
/// A file from the release zip: path below the top folder, contents, Unix
/// mode.
type ZipFile = (PathBuf, Vec<u8>, Option<u32>);

fn read_zip(zip: &[u8]) -> Result<Vec<ZipFile>, String> {
    let mut archive = zip::ZipArchive::new(Cursor::new(zip))
        .map_err(|e| format!("the download is not a zip file: {e}"))?;
    let mut files = Vec::new();
    for i in 0..archive.len() {
        let mut entry = archive.by_index(i).map_err(|e| e.to_string())?;
        if entry.is_dir() {
            continue;
        }
        if entry.is_symlink() {
            return Err("the release zip contains a symbolic link".into());
        }
        // `enclosed_name` rejects absolute paths and `..` (zip slip).
        let path = entry
            .enclosed_name()
            .ok_or_else(|| "the release zip contains an unsafe path".to_string())?;
        let rel: PathBuf = path.components().skip(1).collect();
        if rel.as_os_str().is_empty() {
            return Err("the release zip has files outside its folder".into());
        }
        let mut bytes = Vec::with_capacity(entry.size() as usize);
        entry.read_to_end(&mut bytes).map_err(|e| e.to_string())?;
        files.push((rel, bytes, entry.unix_mode()));
    }
    Ok(files)
}

fn install_folder(dir: &Path, zip: &[u8]) -> Result<(), String> {
    let files = read_zip(zip)?;
    if !files.iter().any(|(p, _, _)| p == Path::new(EXE)) {
        return Err(format!("the release zip has no {EXE}"));
    }
    if let Some((p, _, _)) = files.iter().find(|(p, _, _)| p.components().count() != 1) {
        return Err(format!(
            "unexpected folder in the release zip: {}",
            p.display()
        ));
    }
    // 1. Write everything as .new; nothing is replaced until all are written.
    let mut written = Vec::new();
    for (name, bytes, _) in &files {
        let new = dir.join(with_suffix(name, ".new"));
        if let Err(e) = fs::write(&new, bytes) {
            for w in &written {
                let _ = fs::remove_file(w);
            }
            return Err(format!("cannot write to {}: {e}", dir.display()));
        }
        written.push(new);
    }
    // 2. Swap each file: current -> .old, .new -> current.
    let mut swapped: Vec<(PathBuf, Option<PathBuf>)> = Vec::new();
    for (name, _, _) in &files {
        let current = dir.join(name);
        let new = dir.join(with_suffix(name, ".new"));
        let result = (|| {
            let old = if current.exists() {
                let old = free_old_name(dir, name);
                fs::rename(&current, &old)
                    .map_err(|e| format!("cannot replace {}: {e}", current.display()))?;
                Some(old)
            } else {
                None
            };
            if let Err(e) = fs::rename(&new, &current) {
                if let Some(old) = &old {
                    let _ = fs::rename(old, &current);
                }
                return Err(format!("cannot replace {}: {e}", current.display()));
            }
            Ok(old)
        })();
        match result {
            Ok(old) => swapped.push((current, old)),
            Err(e) => {
                // Put back what was already replaced and drop the rest.
                for (current, old) in swapped.into_iter().rev() {
                    let _ = fs::remove_file(&current);
                    if let Some(old) = old {
                        let _ = fs::rename(old, &current);
                    }
                }
                for w in &written {
                    let _ = fs::remove_file(w);
                }
                return Err(e);
            }
        }
    }
    Ok(())
}

/// `<name>.old`, or `<name>.old-2`, … when an older one is still in use.
fn free_old_name(dir: &Path, name: &Path) -> PathBuf {
    let first = dir.join(with_suffix(name, ".old"));
    if !first.exists() || fs::remove_file(&first).is_ok() {
        return first;
    }
    (2..)
        .map(|n| dir.join(with_suffix(name, &format!(".old-{n}"))))
        .find(|p| !p.exists() || fs::remove_file(p).is_ok())
        .expect("an unused name")
}

fn with_suffix(name: &Path, suffix: &str) -> PathBuf {
    let mut s = name.as_os_str().to_owned();
    s.push(suffix);
    PathBuf::from(s)
}

fn install_bundle(bundle: &Path, zip: &[u8]) -> Result<(), String> {
    let parent = bundle.parent().ok_or("the app has no parent folder")?;
    let app_name = bundle.file_name().ok_or("the app has no name")?.to_owned();
    let files = read_zip(zip)?;
    let staging = parent.join(STAGING);
    let _ = fs::remove_dir_all(&staging);
    let fail = |e: String| {
        let _ = fs::remove_dir_all(&staging);
        e
    };
    // The zip's ModelViewer.app/… lands in staging/ModelViewer.app/….
    for (rel, bytes, mode) in &files {
        let Some(inside) = rel.strip_prefix("ModelViewer.app").ok() else {
            continue; // README.txt and the other files next to the app
        };
        let dest = staging.join("ModelViewer.app").join(inside);
        if let Some(d) = dest.parent() {
            fs::create_dir_all(d)
                .map_err(|e| fail(format!("cannot write to {}: {e}", parent.display())))?;
        }
        fs::write(&dest, bytes)
            .map_err(|e| fail(format!("cannot write to {}: {e}", parent.display())))?;
        set_mode(&dest, *mode).map_err(fail)?;
    }
    let new_app = staging.join("ModelViewer.app");
    if !new_app.join("Contents/Info.plist").is_file() {
        return Err(fail("the release zip has no ModelViewer.app".into()));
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

#[cfg(unix)]
fn set_mode(path: &Path, mode: Option<u32>) -> Result<(), String> {
    use std::os::unix::fs::PermissionsExt;
    if let Some(mode) = mode {
        fs::set_permissions(path, fs::Permissions::from_mode(mode & 0o777))
            .map_err(|e| format!("{}: {e}", path.display()))?;
    }
    Ok(())
}

#[cfg(not(unix))]
fn set_mode(_: &Path, _: Option<u32>) -> Result<(), String> {
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn temp_dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("mv-update-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    fn make_zip(files: &[(&str, &[u8])]) -> Vec<u8> {
        let mut out = Cursor::new(Vec::new());
        let mut z = zip::ZipWriter::new(&mut out);
        let opts = zip::write::SimpleFileOptions::default().unix_permissions(0o755);
        for (name, bytes) in files {
            z.start_file(*name, opts).unwrap();
            z.write_all(bytes).unwrap();
        }
        z.finish().unwrap();
        out.into_inner()
    }

    #[test]
    fn verifies_sha256() {
        let empty = "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855";
        assert!(verify(b"", empty).is_ok());
        assert!(verify(b"", &empty.to_uppercase()).is_ok());
        assert!(verify(b"x", empty).unwrap_err().contains("damaged"));
    }

    #[test]
    fn replaces_folder_files_and_cleans_up() {
        let dir = temp_dir("folder");
        fs::write(dir.join(EXE), b"old exe").unwrap();
        fs::write(dir.join(DLL), b"old dll").unwrap();
        fs::write(dir.join("README.txt"), b"old readme").unwrap();
        let zip = make_zip(&[
            ("ModelViewer-0.2.0-windows-x64/ModelViewer.exe", b"new exe"),
            (
                "ModelViewer-0.2.0-windows-x64/ModelViewerShell.dll",
                b"new dll",
            ),
            ("ModelViewer-0.2.0-windows-x64/README.txt", b"new readme"),
            ("ModelViewer-0.2.0-windows-x64/LICENSE-MIT.txt", b"mit"),
        ]);
        install(&Install::Folder(dir.clone()), &zip).unwrap();
        assert_eq!(fs::read(dir.join(EXE)).unwrap(), b"new exe");
        assert_eq!(fs::read(dir.join(DLL)).unwrap(), b"new dll");
        assert_eq!(fs::read(dir.join("LICENSE-MIT.txt")).unwrap(), b"mit");
        assert_eq!(
            fs::read(dir.join("ModelViewer.exe.old")).unwrap(),
            b"old exe"
        );
        cleanup(&Install::Folder(dir.clone()));
        let mut left: Vec<_> = fs::read_dir(&dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        left.sort();
        assert_eq!(
            left,
            [
                "LICENSE-MIT.txt",
                "ModelViewer.exe",
                "ModelViewerShell.dll",
                "README.txt"
            ]
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn bad_zips_change_nothing() {
        let dir = temp_dir("bad");
        fs::write(dir.join(EXE), b"old exe").unwrap();
        let target = Install::Folder(dir.clone());
        assert!(install(&target, b"not a zip").is_err());
        let no_exe = make_zip(&[("top/README.txt", b"x")]);
        assert!(
            install(&target, &no_exe)
                .unwrap_err()
                .contains("no ModelViewer.exe")
        );
        let nested = make_zip(&[("top/ModelViewer.exe", b"x"), ("top/sub/a.txt", b"y")]);
        assert!(
            install(&target, &nested)
                .unwrap_err()
                .contains("unexpected folder")
        );
        assert_eq!(fs::read(dir.join(EXE)).unwrap(), b"old exe");
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 1);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn replaces_bundle() {
        let dir = temp_dir("bundle");
        let bundle = dir.join("ModelViewer.app");
        fs::create_dir_all(bundle.join("Contents/MacOS")).unwrap();
        fs::write(bundle.join("Contents/Info.plist"), b"old").unwrap();
        fs::write(bundle.join("Contents/MacOS/ModelViewer"), b"old bin").unwrap();
        let zip = make_zip(&[
            (
                "ModelViewer-0.2.0-macos-universal/ModelViewer.app/Contents/Info.plist",
                b"new",
            ),
            (
                "ModelViewer-0.2.0-macos-universal/ModelViewer.app/Contents/MacOS/ModelViewer",
                b"new bin",
            ),
            ("ModelViewer-0.2.0-macos-universal/README.txt", b"readme"),
        ]);
        let target = Install::Bundle(bundle.clone());
        install(&target, &zip).unwrap();
        assert_eq!(
            fs::read(bundle.join("Contents/MacOS/ModelViewer")).unwrap(),
            b"new bin"
        );
        assert!(dir.join(OLD_BUNDLE).is_dir());
        assert!(!dir.join(STAGING).exists());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(bundle.join("Contents/MacOS/ModelViewer"))
                .unwrap()
                .permissions()
                .mode();
            assert_eq!(mode & 0o111, 0o111, "executable bit");
        }
        cleanup(&target);
        assert!(!dir.join(OLD_BUNDLE).exists());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn locating() {
        if cfg!(target_os = "macos") {
            let exe = Path::new("/Applications/ModelViewer.app/Contents/MacOS/ModelViewer");
            assert_eq!(
                locate_from(exe),
                Ok(Install::Bundle("/Applications/ModelViewer.app".into()))
            );
            assert!(locate_from(Path::new("/usr/local/bin/ModelViewer")).is_err());
        } else {
            let dir = temp_dir("locate");
            assert!(locate_from(&dir.join(EXE)).is_err(), "no DLL next to it");
            fs::write(dir.join(DLL), b"").unwrap();
            assert_eq!(
                locate_from(&dir.join(EXE)),
                Ok(Install::Folder(dir.clone()))
            );
            let _ = fs::remove_dir_all(&dir);
        }
    }
}
