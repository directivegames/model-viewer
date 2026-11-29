//! Packaging commands, run as `cargo xtask <command>` (alias in
//! `.cargo/config.toml`).
//!
//! ```text
//! cargo xtask dist [--universal] [--zip-only]
//!                                  release zip and installer in target/dist/
//! cargo xtask notices [-o <file>] [--target <triple>]...
//! ```

mod check_image;
mod notices;

use std::fs::File;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::Command;

use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

const PRODUCT: &str = "Model Viewer";

const USAGE: &str = "\
Usage:
  cargo xtask dist [--universal] [--zip-only]
      Build the release zip for this platform in target/dist/:
      Windows: ModelViewer.exe + ModelViewerShell.dll; macOS: ModelViewer.app
      (via platform/macos/bundle.sh; --universal for Apple silicon + Intel).
      Both with README.txt, THIRD-PARTY-NOTICES.txt and the licence texts.
      Then the installer, unless --zip-only: Windows <name>-setup.exe (Inno
      Setup 6, platform/windows/installer.iss), macOS <name>.dmg (hdiutil).
  cargo xtask notices [-o <file>] [--target <triple>]...
      Write the third-party notices (default: target/dist/THIRD-PARTY-NOTICES.txt
      for this platform's targets).

  cargo xtask check-image <png>... [--min-coverage <percent>] [--colour R,G,B]
      Fail unless each image shows a rendered model on a uniform background
      (default: at least 5% of the pixels covered; with --colour, 10% of
      them near that colour, e.g. the Duck's yellow); for CI smoke tests.

Environment (dist):
  ISCC                 Windows: path of Inno Setup's ISCC.exe (default: found
                       in the usual install folders or on PATH)
  MV_SIGN              Windows: command that signs one file, run on the exe
                       and the DLL before zipping and on the installer, with
                       the file appended, e.g.
                       signtool sign /fd SHA256 /sha1 <thumbprint> /tr <url> /td SHA256
  SIGN_IDENTITY        macOS: codesign identity (default ad hoc), see bundle.sh
  MV_NOTARY_PROFILE    macOS: notarytool keychain profile; notarizes and
                       staples the app (needs a Developer ID SIGN_IDENTITY)";

/// Cargo target directory of release builds for packaging. Separate from
/// `target/`, so that a running `target/release/ModelViewer.exe` (or the
/// thumbnail DLL loaded by Explorer) does not block the build.
fn dist_target_dir(root: &Path) -> PathBuf {
    root.join("target").join("dist").join("build")
}

/// The project's licence files and their names in the package.
const LICENSES: [(&str, &str); 2] = [
    ("LICENSE-MIT", "LICENSE-MIT.txt"),
    ("LICENSE-APACHE", "LICENSE-APACHE.txt"),
];

/// Files to stage: (source, path inside the package folder).
type Staged = Vec<(PathBuf, PathBuf)>;

/// What a platform build produced: package name, Rust targets, files.
struct Build {
    name: String,
    targets: Vec<String>,
    files: Staged,
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let result = match args.first().map(String::as_str) {
        Some("dist") => dist(&args[1..]),
        Some("notices") => notices_cmd(&args[1..]),
        Some("check-image") => check_image_cmd(&args[1..]),
        Some("-h" | "--help") | None => {
            println!("{USAGE}");
            Ok(())
        }
        Some(other) => Err(format!("unknown command `{other}`\n\n{USAGE}")),
    };
    if let Err(e) = result {
        eprintln!("xtask: {e}");
        std::process::exit(1);
    }
}

/// The cargo that runs us.
pub fn cargo() -> String {
    std::env::var("CARGO").unwrap_or_else(|_| "cargo".into())
}

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("xtask lives in the workspace root")
        .to_path_buf()
}

/// `version` from `[workspace.package]` in the root Cargo.toml.
fn version(root: &Path) -> Result<String, String> {
    let toml = std::fs::read_to_string(root.join("Cargo.toml")).map_err(|e| e.to_string())?;
    toml.lines()
        .skip_while(|l| l.trim() != "[workspace.package]")
        .find_map(|l| {
            let v = l.trim().strip_prefix("version")?.trim().strip_prefix('=')?;
            Some(v.trim().trim_matches('"').to_string())
        })
        .ok_or_else(|| "no version in [workspace.package]".into())
}

fn host_target() -> Result<String, String> {
    let out = Command::new("rustc")
        .arg("-vV")
        .output()
        .map_err(|e| format!("rustc -vV: {e}"))?;
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .find_map(|l| l.strip_prefix("host: ").map(str::to_string))
        .ok_or_else(|| "rustc -vV printed no host".into())
}

fn run(cmd: &mut Command) -> Result<(), String> {
    let shown = format!("{cmd:?}");
    let status = cmd.status().map_err(|e| format!("{shown}: {e}"))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("{shown} failed ({status})"))
    }
}

fn check_image_cmd(args: &[String]) -> Result<(), String> {
    let mut min_coverage = 5.0;
    let mut colour = None;
    let mut files = Vec::new();
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--min-coverage" => {
                let v = it.next().ok_or("--min-coverage needs a number")?;
                min_coverage = v
                    .parse()
                    .map_err(|_| format!("--min-coverage: bad number `{v}`"))?;
            }
            "--colour" => {
                let v = it.next().ok_or("--colour needs R,G,B")?;
                let parts: Vec<u8> = v.split(',').filter_map(|c| c.trim().parse().ok()).collect();
                let [r, g, b] = parts[..] else {
                    return Err(format!("--colour: expected R,G,B, got `{v}`"));
                };
                colour = Some([r, g, b]);
            }
            _ => files.push(PathBuf::from(a)),
        }
    }
    if files.is_empty() {
        return Err(format!(
            "check-image needs at least one image

{USAGE}"
        ));
    }
    for f in files {
        let r = check_image::check(&f, min_coverage, colour)?;
        println!(
            "{}: {}x{}, {:.1}% covered, {} colours: ok",
            f.display(),
            r.width,
            r.height,
            r.coverage,
            r.colours
        );
    }
    Ok(())
}

fn notices_cmd(args: &[String]) -> Result<(), String> {
    let root = root();
    let mut out = root.join("target/dist/THIRD-PARTY-NOTICES.txt");
    let mut targets = Vec::new();
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "-o" => out = PathBuf::from(it.next().ok_or("-o needs a file")?),
            "--target" => targets.push(it.next().ok_or("--target needs a triple")?.clone()),
            other => return Err(format!("unknown option {other}\n\n{USAGE}")),
        }
    }
    if targets.is_empty() {
        targets.push(host_target()?);
    }
    let text = write_notices(&root, &targets, &out)?;
    println!("wrote {} ({} lines)", out.display(), text.lines().count());
    Ok(())
}

fn write_notices(root: &Path, targets: &[String], out: &Path) -> Result<String, String> {
    let packages = notices::packages(root, targets)?;
    let text = notices::render(root, PRODUCT, &packages)?;
    if let Some(dir) = out.parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    write_text(out, &text)?;
    Ok(text)
}

fn dist(args: &[String]) -> Result<(), String> {
    let mut universal = false;
    let mut zip_only = false;
    for a in args {
        match a.as_str() {
            "--universal" => universal = true,
            "--zip-only" => zip_only = true,
            other => return Err(format!("unknown option {other}\n\n{USAGE}")),
        }
    }
    let root = root();
    let version = version(&root)?;
    let dist = root.join("target").join("dist");

    let build = if cfg!(windows) {
        if universal {
            return Err("--universal is for macOS".into());
        }
        build_windows(&root, &version)?
    } else if cfg!(target_os = "macos") {
        build_macos(&root, &version, universal)?
    } else {
        return Err("dist supports Windows and macOS".into());
    };

    // Stage: target/dist/<name>/ holds everything that goes in the zip.
    let stage = dist.join(&build.name);
    if stage.exists() {
        std::fs::remove_dir_all(&stage).map_err(|e| format!("{}: {e}", stage.display()))?;
    }
    std::fs::create_dir_all(&stage).map_err(|e| e.to_string())?;
    for (from, to) in &build.files {
        copy_tree(from, &stage.join(to))?;
    }
    let readme = if cfg!(windows) {
        "platform/windows/README.txt"
    } else {
        "platform/macos/README.txt"
    };
    let text = std::fs::read_to_string(root.join(readme)).map_err(|e| format!("{readme}: {e}"))?;
    write_text(
        &stage.join("README.txt"),
        &text.replace("@VERSION@", &version),
    )?;
    write_notices(
        &root,
        &build.targets,
        &stage.join("THIRD-PARTY-NOTICES.txt"),
    )?;
    // Model Viewer's own licence: MIT OR Apache-2.0, both texts.
    for (file, staged) in LICENSES {
        let text = std::fs::read_to_string(root.join(file)).map_err(|e| format!("{file}: {e}"))?;
        write_text(&stage.join(staged), &text)?;
    }

    if cfg!(windows) {
        for f in ["ModelViewer.exe", "ModelViewerShell.dll"] {
            sign_windows(&stage.join(f))?;
        }
    }

    let zip_path = dist.join(format!("{}.zip", build.name));
    zip_dir(&stage, &zip_path)?;
    if cfg!(target_os = "macos")
        && let Ok(profile) = std::env::var("MV_NOTARY_PROFILE")
    {
        notarize(&stage, &zip_path, &profile)?;
    }
    verify_zip(&zip_path, &build.name)?;

    if zip_only {
        return Ok(());
    }
    let installer = if cfg!(windows) {
        windows_installer(&root, &version, &stage, &dist)?
    } else {
        macos_dmg(&version, &stage, &dist)?
    };
    let size = std::fs::metadata(&installer).map(|m| m.len()).unwrap_or(0);
    println!(
        "
{}: {:.1} MB",
        installer.display(),
        size as f64 / 1e6
    );
    Ok(())
}

/// Compiles the Inno Setup installer from the staged (and signed) files:
/// `target/dist/<name>-setup.exe`.
fn windows_installer(
    root: &Path,
    version: &str,
    stage: &Path,
    dist: &Path,
) -> Result<PathBuf, String> {
    let iscc = find_iscc().ok_or(
        "Inno Setup 6 (ISCC.exe) not found: install it (winget install JRSoftware.InnoSetup),          set ISCC to its path, or pass --zip-only",
    )?;
    let name = format!("{}-setup", file_name(stage)?);
    // Windows file versions are numbers only: 0.3.0-beta.1 -> 0.3.0.
    let file_version = version.split(['-', '+']).next().unwrap_or(version);
    run(Command::new(&iscc)
        .arg("/Q")
        .arg(format!("/DVersion={version}"))
        .arg(format!("/DFileVersion={file_version}"))
        .arg(format!("/DSource={}", stage.display()))
        .arg(format!("/DOutputDir={}", dist.display()))
        .arg(format!("/DOutputName={name}"))
        .arg(root.join("platform/windows/installer.iss")))?;
    let setup = dist.join(format!("{name}.exe"));
    sign_windows(&setup)?;
    Ok(setup)
}

/// `ISCC.exe` from `$ISCC`, the usual install folders or `PATH`.
fn find_iscc() -> Option<PathBuf> {
    if let Some(p) = std::env::var_os("ISCC") {
        return Some(p.into());
    }
    let installed = ["ProgramFiles(x86)", "ProgramFiles"]
        .into_iter()
        .filter_map(|v| std::env::var_os(v).map(PathBuf::from))
        .chain(std::env::var_os("LOCALAPPDATA").map(|d| PathBuf::from(d).join("Programs")))
        .map(|d| d.join("Inno Setup 6"));
    let on_path = std::env::var_os("PATH")
        .map(|p| std::env::split_paths(&p).collect::<Vec<_>>())
        .unwrap_or_default();
    installed
        .chain(on_path)
        .map(|d| d.join("ISCC.exe"))
        .find(|p| p.is_file())
}

/// Makes `target/dist/<name>.dmg`: the staged files plus a link to
/// /Applications to drag the app onto. Signed with `$SIGN_IDENTITY` and
/// notarized with `$MV_NOTARY_PROFILE` when they are set.
#[cfg(unix)]
fn macos_dmg(version: &str, stage: &Path, dist: &Path) -> Result<PathBuf, String> {
    let name = file_name(stage)?;
    let folder = dist.join(format!("{name}-dmg"));
    if folder.exists() {
        std::fs::remove_dir_all(&folder).map_err(|e| format!("{}: {e}", folder.display()))?;
    }
    copy_tree(stage, &folder)?;
    std::os::unix::fs::symlink("/Applications", folder.join("Applications"))
        .map_err(|e| format!("Applications link: {e}"))?;
    let dmg = dist.join(format!("{name}.dmg"));
    run(Command::new("hdiutil")
        .args(["create", "-volname"])
        .arg(format!("{PRODUCT} {version}"))
        .arg("-srcfolder")
        .arg(&folder)
        .args(["-fs", "HFS+", "-format", "UDZO", "-ov"])
        .arg(&dmg))?;
    if let Ok(identity) = std::env::var("SIGN_IDENTITY")
        && !identity.is_empty()
        && identity != "-"
    {
        run(Command::new("codesign")
            .args(["--sign", &identity, "--timestamp"])
            .arg(&dmg))?;
    }
    if let Ok(profile) = std::env::var("MV_NOTARY_PROFILE") {
        run(Command::new("xcrun")
            .args(["notarytool", "submit"])
            .arg(&dmg)
            .args(["--keychain-profile", &profile, "--wait"]))?;
        run(Command::new("xcrun").args(["stapler", "staple"]).arg(&dmg))?;
    }
    run(Command::new("hdiutil").arg("verify").arg(&dmg))?;
    Ok(dmg)
}

#[cfg(not(unix))]
fn macos_dmg(_: &str, _: &Path, _: &Path) -> Result<PathBuf, String> {
    Err("a disk image needs macOS".into())
}

fn file_name(path: &Path) -> Result<&str, String> {
    path.file_name()
        .and_then(|n| n.to_str())
        .ok_or_else(|| format!("{}: bad file name", path.display()))
}

/// Builds the Windows exe and DLL.
fn build_windows(root: &Path, version: &str) -> Result<Build, String> {
    run(Command::new(cargo()).current_dir(root).args([
        "build",
        "--release",
        "--locked",
        "-p",
        "mv-viewer",
        "-p",
        "mv-shell-win",
        "--target-dir",
        &dist_target_dir(root).to_string_lossy(),
    ]))?;
    let release = dist_target_dir(root).join("release");
    let arch = match std::env::consts::ARCH {
        "x86_64" => "x64",
        "aarch64" => "arm64",
        other => other,
    };
    Ok(Build {
        name: format!("ModelViewer-{version}-windows-{arch}"),
        targets: vec![host_target()?],
        files: ["ModelViewer.exe", "ModelViewerShell.dll"]
            .into_iter()
            .map(|f| (release.join(f), PathBuf::from(f)))
            .collect(),
    })
}

/// Builds ModelViewer.app with platform/macos/bundle.sh.
fn build_macos(root: &Path, version: &str, universal: bool) -> Result<Build, String> {
    let mut cmd = Command::new(root.join("platform/macos/bundle.sh"));
    if universal {
        cmd.arg("--universal");
    }
    run(&mut cmd)?;
    let (arch, targets) = if universal {
        (
            "universal",
            vec!["aarch64-apple-darwin".into(), "x86_64-apple-darwin".into()],
        )
    } else {
        let host = host_target()?;
        let arch = if host.starts_with("aarch64") {
            "arm64"
        } else {
            "x86_64"
        };
        (arch, vec![host])
    };
    Ok(Build {
        name: format!("ModelViewer-{version}-macos-{arch}"),
        targets,
        files: vec![(
            root.join("target/macos/ModelViewer.app"),
            PathBuf::from("ModelViewer.app"),
        )],
    })
}

/// Runs `$MV_SIGN <file>`, if set.
fn sign_windows(file: &Path) -> Result<(), String> {
    let Ok(sign) = std::env::var("MV_SIGN") else {
        eprintln!("xtask: MV_SIGN not set; {} is not signed", file.display());
        return Ok(());
    };
    let mut parts = sign.split_whitespace();
    let program = parts.next().ok_or("MV_SIGN is empty")?;
    let args: Vec<&str> = parts.collect();
    run(Command::new(program).args(&args).arg(file))
}

/// Submits the zip for notarization, staples the ticket to the staged app
/// and zips it again.
fn notarize(stage: &Path, zip_path: &Path, profile: &str) -> Result<(), String> {
    run(Command::new("xcrun")
        .args(["notarytool", "submit"])
        .arg(zip_path)
        .args(["--keychain-profile", profile, "--wait"]))?;
    run(Command::new("xcrun")
        .args(["stapler", "staple"])
        .arg(stage.join("ModelViewer.app")))?;
    zip_dir(stage, zip_path)
}

fn write_text(path: &Path, text: &str) -> Result<(), String> {
    // Plain-text files for Windows users get CRLF line endings.
    let text = if cfg!(windows) {
        text.replace("\r\n", "\n").replace('\n', "\r\n")
    } else {
        text.to_string()
    };
    std::fs::write(path, text).map_err(|e| format!("{}: {e}", path.display()))
}

/// Copies a file or a directory tree.
fn copy_tree(from: &Path, to: &Path) -> Result<(), String> {
    let meta = std::fs::symlink_metadata(from).map_err(|e| format!("{}: {e}", from.display()))?;
    if meta.is_dir() {
        std::fs::create_dir_all(to).map_err(|e| e.to_string())?;
        for entry in std::fs::read_dir(from).map_err(|e| e.to_string())? {
            let entry = entry.map_err(|e| e.to_string())?;
            copy_tree(&entry.path(), &to.join(entry.file_name()))?;
        }
    } else if meta.file_type().is_symlink() {
        return Err(format!(
            "{}: symbolic links are not packaged",
            from.display()
        ));
    } else {
        std::fs::copy(from, to)
            .map_err(|e| format!("{} -> {}: {e}", from.display(), to.display()))?;
    }
    Ok(())
}

/// Zips `dir` with its name as the top-level folder, keeping Unix
/// permissions (the executables in the macOS bundle).
fn zip_dir(dir: &Path, zip_path: &Path) -> Result<(), String> {
    let top = dir
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or("bad stage name")?;
    let file = File::create(zip_path).map_err(|e| format!("{}: {e}", zip_path.display()))?;
    let mut zip = ZipWriter::new(file);
    let mut entries = Vec::new();
    collect(dir, top, &mut entries)?;
    let mut buf = Vec::new();
    for (path, name) in entries {
        let options = SimpleFileOptions::default()
            .compression_method(CompressionMethod::Deflated)
            .unix_permissions(unix_mode(&path));
        if path.is_dir() {
            zip.add_directory(format!("{name}/"), options)
                .map_err(|e| e.to_string())?;
        } else {
            zip.start_file(name, options).map_err(|e| e.to_string())?;
            buf.clear();
            File::open(&path)
                .and_then(|mut f| f.read_to_end(&mut buf))
                .map_err(|e| format!("{}: {e}", path.display()))?;
            zip.write_all(&buf).map_err(|e| e.to_string())?;
        }
    }
    zip.finish().map_err(|e| e.to_string())?;
    Ok(())
}

/// All paths under `dir` (each directory before its contents), sorted, with
/// their names in the zip.
fn collect(dir: &Path, name: &str, out: &mut Vec<(PathBuf, String)>) -> Result<(), String> {
    out.push((dir.to_path_buf(), name.to_string()));
    let mut children: Vec<_> = std::fs::read_dir(dir)
        .map_err(|e| e.to_string())?
        .flatten()
        .map(|e| e.path())
        .collect();
    children.sort();
    for child in children {
        let file_name = child
            .file_name()
            .and_then(|n| n.to_str())
            .ok_or("non-UTF-8 file name")?;
        let child_name = format!("{name}/{file_name}");
        if child.is_dir() {
            collect(&child, &child_name, out)?;
        } else {
            out.push((child, child_name));
        }
    }
    Ok(())
}

#[cfg(unix)]
fn unix_mode(path: &Path) -> u32 {
    use std::os::unix::fs::PermissionsExt;
    std::fs::metadata(path)
        .map(|m| m.permissions().mode() & 0o777)
        .unwrap_or(0o644)
}

#[cfg(not(unix))]
fn unix_mode(path: &Path) -> u32 {
    if path.is_dir() { 0o755 } else { 0o644 }
}

/// Reopens the zip, checks that the expected files are there and lists it.
fn verify_zip(zip_path: &Path, top: &str) -> Result<(), String> {
    let file = File::open(zip_path).map_err(|e| e.to_string())?;
    let mut zip = ZipArchive::new(file).map_err(|e| format!("{}: {e}", zip_path.display()))?;
    let mut files = Vec::new();
    for i in 0..zip.len() {
        let entry = zip.by_index(i).map_err(|e| e.to_string())?;
        if !entry.is_dir() {
            let name = entry.name().map_err(|e| e.to_string())?.into_owned();
            files.push((name, entry.size()));
        }
    }
    let required: &[&str] = if cfg!(windows) {
        &[
            "ModelViewer.exe",
            "ModelViewerShell.dll",
            "README.txt",
            "THIRD-PARTY-NOTICES.txt",
            "LICENSE-MIT.txt",
            "LICENSE-APACHE.txt",
        ]
    } else {
        &[
            "ModelViewer.app/Contents/MacOS/ModelViewer",
            "ModelViewer.app/Contents/Info.plist",
            "ModelViewer.app/Contents/PlugIns/ModelViewerThumbnail.appex/Contents/MacOS/ModelViewerThumbnail",
            "README.txt",
            "THIRD-PARTY-NOTICES.txt",
            "LICENSE-MIT.txt",
            "LICENSE-APACHE.txt",
        ]
    };
    for r in required {
        let want = format!("{top}/{r}");
        if !files.iter().any(|(n, _)| *n == want) {
            return Err(format!("{}: {want} is missing", zip_path.display()));
        }
    }
    println!("\n{}:", zip_path.display());
    for (name, size) in &files {
        println!("  {size:>12}  {name}");
    }
    let unpacked: u64 = files.iter().map(|(_, s)| s).sum();
    let packed = std::fs::metadata(zip_path).map(|m| m.len()).unwrap_or(0);
    println!(
        "  {} files, {:.1} MB unpacked, {:.1} MB zipped",
        files.len(),
        unpacked as f64 / 1e6,
        packed as f64 / 1e6
    );
    Ok(())
}
