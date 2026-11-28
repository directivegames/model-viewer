//! Model Viewer: a desktop viewer for glTF models.
//!
//! ```text
//! ModelViewer [model.glb]
//! ModelViewer --screenshot out.png [--size 1280x800] [--no-ui] [--shading normals] model.glb
//! ```

// Release builds are GUI applications without a console window.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod camera;
mod gpu;
mod prepare;
mod renderer;
mod screenshot;
mod ui;
mod viewer;

use std::path::PathBuf;
use std::process::ExitCode;

use renderer::Shading;
use screenshot::ShotOptions;

const USAGE: &str = "\
Usage:
  ModelViewer [model.glb|model.gltf]
  ModelViewer --screenshot <out.png> [options] <model>

Screenshot options:
  --size <W>x<H>        Image size (default 1280x800)
  --no-ui               Leave out the toolbar and panel
  --shading <mode>      shaded, base or normals
  --wireframe           Draw the wireframe overlay
  --yaw <deg>           Camera angle around the model
  --pitch <deg>         Camera angle above the horizon";

enum Command {
    Window(Option<PathBuf>),
    Screenshot {
        model: PathBuf,
        out: PathBuf,
        opts: ShotOptions,
    },
    Help,
}

fn main() -> ExitCode {
    let mut interactive = true;
    let result = parse_args().and_then(|cmd| match cmd {
        Command::Window(path) => app::run(path),
        Command::Screenshot { model, out, opts } => {
            interactive = false;
            screenshot::run(&model, &out, &opts)
        }
        Command::Help => {
            println!("{USAGE}");
            Ok(())
        }
    });
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            report_error(&e, interactive);
            ExitCode::FAILURE
        }
    }
}

/// Prints the error. Release builds have no console, so window-mode errors
/// (e.g. bad arguments from a file association, no GPU) also get a dialog;
/// command-line modes never block on one.
fn report_error(message: &str, interactive: bool) {
    eprintln!("ModelViewer: {message}");
    if interactive && cfg!(not(debug_assertions)) {
        rfd::MessageDialog::new()
            .set_level(rfd::MessageLevel::Error)
            .set_title("Model Viewer")
            .set_description(message)
            .show();
    }
}

fn parse_args() -> Result<Command, String> {
    let mut args = std::env::args_os().skip(1);
    let mut positional: Vec<PathBuf> = Vec::new();
    let mut screenshot: Option<PathBuf> = None;
    let mut opts = ShotOptions::default();

    while let Some(arg) = args.next() {
        let Some(flag) = arg
            .to_str()
            .filter(|s| s.starts_with("--") || *s == "-h")
            .map(str::to_owned)
        else {
            positional.push(PathBuf::from(arg));
            continue;
        };
        let mut value = |name: &str| -> Result<String, String> {
            args.next()
                .and_then(|v| v.into_string().ok())
                .ok_or_else(|| format!("{name} needs a value\n\n{USAGE}"))
        };
        match flag.as_str() {
            "-h" | "--help" => return Ok(Command::Help),
            "--screenshot" => screenshot = Some(PathBuf::from(value(&flag)?)),
            "--size" => {
                let v = value(&flag)?;
                let (w, h) = v
                    .split_once('x')
                    .and_then(|(w, h)| Some((w.parse().ok()?, h.parse().ok()?)))
                    .ok_or_else(|| format!("--size: expected WIDTHxHEIGHT, got `{v}`"))?;
                opts.width = w;
                opts.height = h;
            }
            "--no-ui" => opts.ui = false,
            "--wireframe" => opts.wireframe = true,
            "--shading" => {
                opts.shading = match value(&flag)?.as_str() {
                    "shaded" => Shading::Shaded,
                    "base" => Shading::BaseColor,
                    "normals" => Shading::Normals,
                    other => return Err(format!("--shading: unknown mode `{other}`")),
                }
            }
            "--yaw" => opts.yaw = Some(parse_f32(&value(&flag)?, &flag)?),
            "--pitch" => opts.pitch = Some(parse_f32(&value(&flag)?, &flag)?),
            other => return Err(format!("unknown option {other}\n\n{USAGE}")),
        }
    }

    match (screenshot, positional.len()) {
        (Some(out), 1) => Ok(Command::Screenshot {
            model: positional.remove(0),
            out,
            opts,
        }),
        (Some(_), _) => Err(format!("--screenshot needs exactly one model\n\n{USAGE}")),
        (None, 0) => Ok(Command::Window(None)),
        (None, 1) => Ok(Command::Window(Some(positional.remove(0)))),
        (None, _) => Err(format!("expected at most one model\n\n{USAGE}")),
    }
}

fn parse_f32(s: &str, name: &str) -> Result<f32, String> {
    s.parse()
        .map_err(|_| format!("{name}: invalid number `{s}`"))
}
