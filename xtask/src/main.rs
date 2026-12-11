//! Packaging commands, run as `cargo xtask <command>` (alias in
//! `.cargo/config.toml`); `cargo xtask --help` lists them.
//!
//! `dist` (the installer for this platform in `target/dist`) and `notices`
//! (THIRD-PARTY-NOTICES.txt) are done by `dg-dist`, shared with grit and
//! periscope. `web` and `check-image` are Model Viewer's own.

mod check_image;

use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

use dg_dist::{Extra, Package, cargo, run_command as run};

const SPEC: dg_update::AppSpec = include!("../../app-spec.rs");

fn main() -> ExitCode {
    let root = root();
    dg_dist::main(&dg_dist::Dist {
        spec: SPEC,
        title: "Model Viewer",
        root: &root,
        packages: &["mv-viewer", "mv-shell-win"],
        windows: &["ModelViewer.exe", "ModelViewerShell.dll"],
        linux: &["ModelViewer"],
        linux_files: &[
            ("platform/linux/install.sh", "install.sh"),
            ("assets/icon/icon-256.png", "share/model-viewer.png"),
            (
                "platform/linux/model-viewer.desktop",
                "share/model-viewer.desktop",
            ),
            ("platform/linux/model-viewer.xml", "share/model-viewer.xml"),
            (
                "platform/linux/model-viewer.thumbnailer",
                "share/model-viewer.thumbnailer",
            ),
        ],
        // Model Viewer's own licence: MIT OR Apache-2.0, both texts.
        licenses: &[
            ("LICENSE-MIT", "LICENSE-MIT.txt"),
            ("LICENSE-APACHE", "LICENSE-APACHE.txt"),
        ],
        notices: Some(dg_dist::Notices {
            // The workspace crates whose code ships.
            shipped: &["mv-viewer", "mv-shell-win", "mv-quicklook"],
            extras: Some(extras),
        }),
        commands: &[
            dg_dist::Task {
                name: "web",
                usage: "  cargo xtask web [--debug]
      Build the web version into target/web/: the viewer for
      wasm32-unknown-unknown, wasm-bindgen's ModelViewer.js and
      ModelViewer_bg.wasm, and platform/web/index.html. Needs the wasm32
      target (rustup target add wasm32-unknown-unknown), wasm-bindgen-cli
      of the version in Cargo.lock, and clang with llvm-ar (LLVM) for the
      C/C++ libraries. Serve the folder over HTTP, e.g.
      python -m http.server -d target/web, and open it in a browser with
      WebGPU.",
                run: web,
            },
            dg_dist::Task {
                name: "check-image",
                usage:
                    "  cargo xtask check-image <png>... [--min-coverage <percent>] [--colour R,G,B]
      Fail unless each image shows a rendered model on a uniform background
      (default: at least 5% of the pixels covered; with --colour, 10% of
      them near that colour, e.g. the Duck's yellow); for CI smoke tests.",
                run: check_image_cmd,
            },
        ],
    })
}

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("xtask lives in the workspace root")
        .to_path_buf()
}

/// Licences of C/C++ code vendored in crates, taken from the sources.
fn extras(root: &Path, packages: &[Package]) -> Result<Vec<Extra>, String> {
    let mut extras = Vec::new();

    // meshoptimizer, inside the `meshopt` crate: MIT, the licence is the
    // comment block at the end of meshoptimizer.h.
    if let Some(p) = packages.iter().find(|p| p.name == "meshopt") {
        let header = p.dir.join("vendor/src/meshoptimizer.h");
        let src =
            std::fs::read_to_string(&header).map_err(|e| format!("{}: {e}", header.display()))?;
        let text = dg_dist::notices::trailing_license_comment(&src)
            .ok_or_else(|| format!("{}: licence comment not found", header.display()))?;
        extras.push(Extra {
            title: format!("meshoptimizer (vendored in meshopt {})", p.version),
            license: "MIT".into(),
            text,
        });
    }

    // Basis Universal transcoder and zstd, vendored in mv-basisu.
    let vendor = root.join("crates/mv-basisu/vendor/basis_universal");
    let basis = vendor.join("transcoder/basisu_transcoder.cpp");
    let src = std::fs::read_to_string(&basis).map_err(|e| format!("{}: {e}", basis.display()))?;
    let copyright = src
        .lines()
        .take(10)
        .find(|l| l.contains("Copyright"))
        .map(|l| l.trim_start_matches('/').trim().to_string())
        .ok_or_else(|| format!("{}: no copyright line", basis.display()))?;
    extras.push(Extra {
        title: "Basis Universal transcoder (vendored in mv-basisu)".into(),
        license: "Apache-2.0".into(),
        text: format!(
            "{copyright}\n\nLicensed under the Apache License, Version 2.0; the full text is \
             printed in this file (see the Apache-2.0 licence of the crates listed above) \
             and at http://www.apache.org/licenses/LICENSE-2.0\n"
        ),
    });
    let zstd = vendor.join("zstd/LICENSE");
    extras.push(Extra {
        title: "Zstandard decompressor (vendored in mv-basisu)".into(),
        license: "BSD-3-Clause".into(),
        text: std::fs::read_to_string(&zstd).map_err(|e| format!("{}: {e}", zstd.display()))?,
    });
    Ok(extras)
}

/// `cargo xtask web`: builds the web version into `target/web/`.
fn web(args: &[String]) -> Result<(), String> {
    let release = match args {
        [] => true,
        [a] if a == "--debug" => false,
        _ => return Err("web takes only --debug".into()),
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
        return Err("check-image needs at least one image".into());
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
