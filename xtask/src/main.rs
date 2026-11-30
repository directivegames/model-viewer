//! Packaging commands, run as `cargo xtask <command>` (alias in
//! `.cargo/config.toml`).
//!
//! ```text
//! cargo xtask dist [--universal] [--no-installer]
//!                                  release installer in target/dist/
//! cargo xtask notices [-o <file>] [--target <triple>]...
//! cargo xtask web [--debug]        the web version in target/web/
//! ```

mod check_image;
mod notices;

use std::path::{Path, PathBuf};
use std::process::Command;

const PRODUCT: &str = "Model Viewer";

const USAGE: &str = "\
Usage:
  cargo xtask dist [--universal] [--no-installer]
      Build the release installer for this platform in target/dist/ from the
      files staged in target/dist/<name>/:
      Windows: ModelViewer.exe + ModelViewerShell.dll; macOS: ModelViewer.app
      (via platform/macos/bundle.sh; --universal for Apple silicon + Intel);
      Linux: ModelViewer, install.sh and share/ (menu entry, icon, file
      types, thumbnailer; platform/linux/).
      All with README.txt, THIRD-PARTY-NOTICES.txt and the licence texts.
      The installer: Windows <name>-setup.exe (Inno Setup 6,
      platform/windows/installer.iss), macOS <name>.dmg (hdiutil), Linux
      <name>.tar.gz (tar).
      --no-installer stops after staging.
  cargo xtask notices [-o <file>] [--target <triple>]...
      Write the third-party notices (default: target/dist/THIRD-PARTY-NOTICES.txt
      for this platform's targets).

  cargo xtask web [--debug]
      Build the web version into target/web/: the viewer for
      wasm32-unknown-unknown, wasm-bindgen's ModelViewer.js and
      ModelViewer_bg.wasm, and platform/web/index.html. Needs the wasm32
      target (rustup target add wasm32-unknown-unknown), wasm-bindgen-cli
      of the version in Cargo.lock, and clang with llvm-ar (LLVM) for the
      C/C++ libraries. Serve the folder over HTTP, e.g.
      python -m http.server -d target/web, and open it in a browser with
      WebGPU.

  cargo xtask check-image <png>... [--min-coverage <percent>] [--colour R,G,B]
      Fail unless each image shows a rendered model on a uniform background
      (default: at least 5% of the pixels covered; with --colour, 10% of
      them near that colour, e.g. the Duck's yellow); for CI smoke tests.

Environment (dist):
  ISCC                 Windows: path of Inno Setup's ISCC.exe (default: found
                       in the usual install folders or on PATH)
  MV_SIGN              Windows: command that signs one file, run on the exe
                       and the DLL before packaging and on the installer, with
                       the file appended, e.g.
                       signtool sign /fd SHA256 /sha1 <thumbprint> /tr <url> /td SHA256
  SIGN_IDENTITY        macOS: codesign identity (default ad hoc), see bundle.sh
  MV_NOTARY_PROFILE    macOS: notarytool keychain profile; notarizes and
                       staples the app and the disk image (needs a Developer
                       ID SIGN_IDENTITY)";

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
        Some("web") => web(&args[1..]),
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

/// `cargo xtask web`: builds the web version into `target/web/`.
fn web(args: &[String]) -> Result<(), String> {
    let release = match args {
        [] => true,
        [a] if a == "--debug" => false,
        _ => return Err(format!("web takes only --debug\n\n{USAGE}")),
    };
    let root = root();
    let bindgen_version = locked_version(&root, "wasm-bindgen")?;
    let have = Command::new("wasm-bindgen").arg("--version").output();
    match have {
        Ok(out) if String::from_utf8_lossy(&out.stdout).contains(&bindgen_version) => {}
        Ok(out) => {
            return Err(format!(
                "wasm-bindgen {bindgen_version} is needed (Cargo.lock), found {}: \
                 cargo install wasm-bindgen-cli --version {bindgen_version} --locked",
                String::from_utf8_lossy(&out.stdout).trim()
            ));
        }
        Err(_) => {
            return Err(format!(
                "wasm-bindgen is not installed: \
                 cargo install wasm-bindgen-cli --version {bindgen_version} --locked"
            ));
        }
    }

    // ufbx and meshoptimizer are compiled for wasm32 by clang (cc-rs's
    // default there, which finds llvm-ar beside it).
    let clang = std::env::var("CC_wasm32_unknown_unknown").unwrap_or_else(|_| "clang".into());
    if Command::new(&clang).arg("--version").output().is_err() {
        return Err(format!(
            "{clang} is not installed: the web version compiles its C/C++ libraries with \
             clang (LLVM, with llvm-ar); set CC_wasm32_unknown_unknown to use another"
        ));
    }

    const TARGET: &str = "wasm32-unknown-unknown";
    let build_dir = root.join("target").join("web").join("build");
    let mut cmd = Command::new(cargo());
    cmd.current_dir(&root).args([
        "build",
        "--locked",
        "-p",
        "mv-viewer",
        "--bin",
        "ModelViewer",
        "--target",
        TARGET,
        "--target-dir",
    ]);
    cmd.arg(&build_dir);
    if release {
        cmd.arg("--release");
    }
    // The release profile keeps unwinding for the thumbnail DLL; the
    // browser build aborts (its panic hook shows the message first).
    cmd.env("CARGO_PROFILE_RELEASE_PANIC", "abort");
    // A full strip removes the section wasm-bindgen reads the enabled
    // WebAssembly features from.
    cmd.env("CARGO_PROFILE_RELEASE_STRIP", "debuginfo");
    run(&mut cmd)?;

    let profile = if release { "release" } else { "debug" };
    let wasm = build_dir
        .join(TARGET)
        .join(profile)
        .join("ModelViewer.wasm");
    let out = root.join("target").join("web");
    run(Command::new("wasm-bindgen")
        .args(["--target", "web", "--no-typescript", "--out-dir"])
        .arg(&out)
        .arg(&wasm))?;
    for (from, to) in [
        (root.join("platform/web/index.html"), "index.html"),
        (root.join("assets/icon/icon-256.png"), "icon.png"),
    ] {
        std::fs::copy(&from, out.join(to)).map_err(|e| format!("{}: {e}", from.display()))?;
    }
    let size = std::fs::metadata(out.join("ModelViewer_bg.wasm")).map_or(0, |m| m.len());
    println!(
        "web version in {} ({:.1} MB of WebAssembly)",
        out.display(),
        size as f64 / 1e6
    );
    Ok(())
}

/// The version of package `name` in Cargo.lock.
fn locked_version(root: &Path, name: &str) -> Result<String, String> {
    let lock = std::fs::read_to_string(root.join("Cargo.lock")).map_err(|e| e.to_string())?;
    let mut lines = lock.lines();
    while let Some(line) = lines.next() {
        if line == format!("name = \"{name}\"")
            && let Some(v) = lines.next().and_then(|l| l.strip_prefix("version = "))
        {
            return Ok(v.trim_matches('"').to_string());
        }
    }
    Err(format!("{name} is not in Cargo.lock"))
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
        return Err(format!("check-image needs at least one image\n\n{USAGE}"));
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
    let mut no_installer = false;
    for a in args {
        match a.as_str() {
            "--universal" => universal = true,
            "--no-installer" => no_installer = true,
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
    } else if cfg!(target_os = "linux") {
        if universal {
            return Err("--universal is for macOS".into());
        }
        build_linux(&root, &version)?
    } else {
        return Err("dist supports Windows, macOS and Linux".into());
    };

    // Stage: target/dist/<name>/ holds everything that goes in the
    // installer.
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
    } else if cfg!(target_os = "macos") {
        "platform/macos/README.txt"
    } else {
        "platform/linux/README.txt"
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

    if cfg!(target_os = "macos")
        && let Ok(profile) = std::env::var("MV_NOTARY_PROFILE")
    {
        notarize_app(&stage, &profile)?;
    }
    list_stage(&stage)?;

    if no_installer {
        return Ok(());
    }
    let installer = if cfg!(windows) {
        windows_installer(&root, &version, &stage, &dist)?
    } else if cfg!(target_os = "macos") {
        macos_dmg(&version, &stage, &dist)?
    } else {
        linux_tarball(&stage, &dist)?
    };
    let size = std::fs::metadata(&installer).map(|m| m.len()).unwrap_or(0);
    println!("\n{}: {:.1} MB", installer.display(), size as f64 / 1e6);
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
        "Inno Setup 6 (ISCC.exe) not found: install it (winget install JRSoftware.InnoSetup), \
         set ISCC to its path, or pass --no-installer",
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

/// Packs the staged folder into `target/dist/<name>.tar.gz`, keeping the
/// folder as its top level (`install.sh` and the updater expect that).
fn linux_tarball(stage: &Path, dist: &Path) -> Result<PathBuf, String> {
    let name = file_name(stage)?;
    let out = dist.join(format!("{name}.tar.gz"));
    run(Command::new("tar")
        .arg("-czf")
        .arg(&out)
        .arg("--owner=0")
        .arg("--group=0")
        .arg("-C")
        .arg(dist)
        .arg(name))?;
    Ok(out)
}

/// Builds the Linux program; the rest of the package is platform/linux/.
fn build_linux(root: &Path, version: &str) -> Result<Build, String> {
    run(Command::new(cargo()).current_dir(root).args([
        "build",
        "--release",
        "--locked",
        "-p",
        "mv-viewer",
        "--target-dir",
        &dist_target_dir(root).to_string_lossy(),
    ]))?;
    let release = dist_target_dir(root).join("release");
    let arch = match std::env::consts::ARCH {
        "x86_64" => "x64",
        "aarch64" => "arm64",
        other => other,
    };
    let linux = root.join("platform/linux");
    let mut files: Staged = vec![
        (release.join("ModelViewer"), PathBuf::from("ModelViewer")),
        (linux.join("install.sh"), PathBuf::from("install.sh")),
        (
            root.join("assets/icon/icon-256.png"),
            PathBuf::from("share/model-viewer.png"),
        ),
    ];
    for f in [
        "model-viewer.desktop",
        "model-viewer.xml",
        "model-viewer.thumbnailer",
    ] {
        files.push((linux.join(f), Path::new("share").join(f)));
    }
    Ok(Build {
        name: format!("ModelViewer-{version}-linux-{arch}"),
        targets: vec![host_target()?],
        files,
    })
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

/// Notarizes the staged app (submitted as a zip made by `ditto`) and
/// staples the ticket to it, so it opens offline once copied out of the
/// disk image.
fn notarize_app(stage: &Path, profile: &str) -> Result<(), String> {
    let app = stage.join("ModelViewer.app");
    let zip = stage.with_extension("notarize.zip");
    run(Command::new("ditto")
        .args(["-c", "-k", "--keepParent"])
        .arg(&app)
        .arg(&zip))?;
    run(Command::new("xcrun")
        .args(["notarytool", "submit"])
        .arg(&zip)
        .args(["--keychain-profile", profile, "--wait"]))?;
    let _ = std::fs::remove_file(&zip);
    run(Command::new("xcrun").args(["stapler", "staple"]).arg(&app))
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
        if let Some(parent) = to.parent() {
            std::fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
        }
        std::fs::copy(from, to)
            .map_err(|e| format!("{} -> {}: {e}", from.display(), to.display()))?;
    }
    Ok(())
}

/// Checks that the staged folder has the expected files and lists it.
fn list_stage(stage: &Path) -> Result<(), String> {
    let required: &[&str] = if cfg!(windows) {
        &[
            "ModelViewer.exe",
            "ModelViewerShell.dll",
            "README.txt",
            "THIRD-PARTY-NOTICES.txt",
            "LICENSE-MIT.txt",
            "LICENSE-APACHE.txt",
        ]
    } else if cfg!(target_os = "linux") {
        &[
            "ModelViewer",
            "install.sh",
            "share/model-viewer.desktop",
            "share/model-viewer.xml",
            "share/model-viewer.thumbnailer",
            "share/model-viewer.png",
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
        if !stage.join(r).is_file() {
            return Err(format!("{}: {r} is missing", stage.display()));
        }
    }
    let mut files = Vec::new();
    list_files(stage, stage, &mut files)?;
    files.sort();
    println!("\n{}:", stage.display());
    for (name, size) in &files {
        println!("  {size:>12}  {name}");
    }
    let total: u64 = files.iter().map(|(_, s)| s).sum();
    println!("  {} files, {:.1} MB", files.len(), total as f64 / 1e6);
    Ok(())
}

/// Every file under `dir`: path relative to `base` (with `/`), size.
fn list_files(base: &Path, dir: &Path, out: &mut Vec<(String, u64)>) -> Result<(), String> {
    for entry in std::fs::read_dir(dir).map_err(|e| format!("{}: {e}", dir.display()))? {
        let path = entry.map_err(|e| e.to_string())?.path();
        if path.is_dir() {
            list_files(base, &path, out)?;
        } else {
            let rel = path.strip_prefix(base).map_err(|e| e.to_string())?;
            let name = rel.to_string_lossy().replace('\\', "/");
            let size = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
            out.push((name, size));
        }
    }
    Ok(())
}
