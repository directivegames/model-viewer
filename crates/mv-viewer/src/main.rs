//! Model Viewer: a desktop viewer for glTF models.
//!
//! ```text
//! ModelViewer [model.glb|.gltf|.fbx|.usd|.usda|.usdc|.usdz|.vox|.ply|.splat|.spz|https://…]
//! ModelViewer --screenshot out.png [--size 1280x800] [--no-ui] [--shading normals] model.glb
//! ModelViewer --register [--all-users] | --unregister [--all-users]
//! ModelViewer --update
//! ```

// Release builds are GUI applications without a console window.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

// The desktop app; the web version (`web.rs`, built for wasm32) shares the
// renderer, the viewer and the UI with it.
#[cfg(not(target_arch = "wasm32"))]
mod app;
mod camera;
#[cfg(not(target_arch = "wasm32"))]
mod clipboard;
mod command;
#[cfg(windows)]
mod drop_win;
mod env;
mod gpu;
mod input;
#[cfg(not(target_arch = "wasm32"))]
mod integration;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(any(windows, target_os = "macos"))]
mod menu;
mod pick;
mod prefs;
mod prepare;
mod readback;
mod remote;
mod renderer;
#[cfg(not(target_arch = "wasm32"))]
mod screenshot;
mod skeleton;
mod splats;
mod stats;
#[cfg(not(target_arch = "wasm32"))]
mod thumbnail;
mod ui;
// The web version only shows the version and links to the releases.
#[cfg_attr(target_arch = "wasm32", allow(dead_code))]
mod update;
mod viewer;
#[cfg(not(target_arch = "wasm32"))]
mod watch;
#[cfg(target_arch = "wasm32")]
mod web;

#[cfg(target_arch = "wasm32")]
fn main() {
    web::start();
}

#[cfg(not(target_arch = "wasm32"))]
fn main() -> std::process::ExitCode {
    native::main()
}

/// The desktop program's command line.
#[cfg(not(target_arch = "wasm32"))]
mod native {
    use std::path::PathBuf;
    use std::process::ExitCode;

    use crate::renderer::{DebugView, Shading, SkeletonMode};
    use crate::screenshot::ShotOptions;
    use crate::{app, integration, screenshot, thumbnail, ui, update};

    const USAGE: &str = "\
Usage:
  ModelViewer [model]
      Open a glTF (.glb, .gltf), FBX (.fbx), USD (.usd, .usda, .usdc,
      .usdz), MagicaVoxel (.vox), PLY (.ply) or Gaussian splat (.ply,
      .splat, .spz) model: a file, or an https:// link to one
  ModelViewer --screenshot <out.png> [options] <model>
  ModelViewer --register [--all-users]
      Open model files with this program (Windows). With --all-users
      (run as administrator) also show their thumbnails in Explorer.
  ModelViewer --unregister [--all-users]
      Undo --register
  ModelViewer --thumbnail <size> <model> <out.png>
      Draw the model's thumbnail, size pixels square (for file managers)
  ModelViewer --update
      Install the latest release from GitHub, if it is newer
  ModelViewer --version

Screenshot options:
  --size <W>x<H>        Image size (default 1280x800)
  --no-ui               Leave out the toolbar and panel
  --theme <name>        The theme of the toolbar and panel, as in the theme
                        list (default GitHub Dark)
  --shading <mode>      shaded, base, normals or uv (UV checker)
  --camera <n>          View from the file's camera n (from 0)
  --file-lights         Light the model with the file's own lights
  --environment <e>     studio (default), none, or an .hdr image
  --exposure <ev>       Exposure in stops (default 0)
  --draw-calls          Colour each draw call differently
  --wireframe           Draw the wireframe overlay
  --materials           Show the materials list
  --material <n>        Highlight material n (from 0; implies --materials)
  --textures            Show the textures list
  --texture <n>         Highlight where image n is used (from 0; implies
                        --textures)
                        (One of --materials, --textures, --draw-calls.)
  --skeleton <mode>     Draw the skeleton of skinned models: bones, or names
                        (bones and joint names)
  --yaw <deg>           Camera angle around the model
  --pitch <deg>         Camera angle above the horizon
  --fly                 Fly mode, looking out from the middle of the model
  --animation <n|none>  Pose of animation n (from 0), or the rest pose
  --time <s>            Seconds into the animation (default 0)
  --click <x>,<y>       Click that pixel of the image: select the part there
                        (and its material or texture in the list shown)
  --node <n>            Select node n (from 0), as if picked in the hierarchy
  --channel <c>         The picked texture's channel: rgba, rgb, r, g, b or a
  --uv                  Draw the UV layout over the picked texture
  --transparent         Only the 3D view, with a transparent background";

    enum Command {
        Window(Option<PathBuf>),
        Screenshot {
            model: PathBuf,
            out: PathBuf,
            opts: Box<ShotOptions>,
        },
        Register {
            all_users: bool,
        },
        Unregister {
            all_users: bool,
        },
        Thumbnail {
            size: u32,
            model: PathBuf,
            out: PathBuf,
        },
        Update,
        Version,
        Help,
    }

    pub fn main() -> ExitCode {
        let mut interactive = true;
        let result = parse_args().and_then(|cmd| {
            if !matches!(cmd, Command::Window(_)) {
                interactive = false;
                attach_console();
            }
            match cmd {
                Command::Window(path) => app::run(path),
                Command::Screenshot { model, out, opts } => screenshot::run(&model, &out, &opts),
                Command::Register { all_users } => integration::register_cli(all_users),
                Command::Unregister { all_users } => integration::unregister_cli(all_users),
                Command::Thumbnail { size, model, out } => thumbnail::run(size, &model, &out),
                Command::Update => update::update_cli(),
                Command::Version => {
                    println!("Model Viewer {}", env!("CARGO_PKG_VERSION"));
                    Ok(())
                }
                Command::Help => {
                    println!("{USAGE}");
                    Ok(())
                }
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

    /// Release builds have no console of their own. In a command-line mode,
    /// write to the console of the terminal that started the program, if any
    /// (output that is redirected to a file or pipe is left alone).
    fn attach_console() {
        #[cfg(all(windows, not(debug_assertions)))]
        unsafe {
            use windows::Win32::System::Console::{
                ATTACH_PARENT_PROCESS, AttachConsole, GetStdHandle, STD_OUTPUT_HANDLE,
            };
            if GetStdHandle(STD_OUTPUT_HANDLE).is_ok_and(|h| h.is_invalid()) {
                let _ = AttachConsole(ATTACH_PARENT_PROCESS);
            }
        }
    }

    fn parse_args() -> Result<Command, String> {
        let mut args = std::env::args_os().skip(1);
        let mut positional: Vec<PathBuf> = Vec::new();
        let mut screenshot: Option<PathBuf> = None;
        let mut opts = ShotOptions::default();

        while let Some(arg) = args.next() {
            // Old macOS versions pass a process serial number to apps started
            // from Finder.
            if cfg!(target_os = "macos") && arg.to_str().is_some_and(|s| s.starts_with("-psn_")) {
                continue;
            }
            let Some(flag) = arg
                .to_str()
                .filter(|s| s.starts_with("--") || *s == "-h" || *s == "-V")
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
                "--version" | "-V" => return Ok(Command::Version),
                "--update" => {
                    if args.next().is_some() || !positional.is_empty() {
                        return Err(format!("--update takes no other arguments\n\n{USAGE}"));
                    }
                    return Ok(Command::Update);
                }
                "--thumbnail" => {
                    let rest: Vec<_> = args.collect();
                    let [size, model, out] = rest.as_slice() else {
                        return Err(format!(
                            "--thumbnail takes <size> <model> <out.png>\n\n{USAGE}"
                        ));
                    };
                    if !positional.is_empty() || screenshot.is_some() {
                        return Err(format!(
                            "--thumbnail takes <size> <model> <out.png>\n\n{USAGE}"
                        ));
                    }
                    let size = size
                        .to_str()
                        .and_then(|s| s.parse().ok())
                        .ok_or_else(|| format!("--thumbnail: invalid size `{}`", size.display()))?;
                    return Ok(Command::Thumbnail {
                        size,
                        model: PathBuf::from(model),
                        out: PathBuf::from(out),
                    });
                }
                "--register" | "--unregister" => {
                    let rest: Vec<_> = args.collect();
                    let all_users = match rest.as_slice() {
                        [] => false,
                        [a] if a == "--all-users" => true,
                        _ => return Err(format!("{flag} takes only --all-users\n\n{USAGE}")),
                    };
                    if !positional.is_empty() || screenshot.is_some() {
                        return Err(format!("{flag} takes only --all-users\n\n{USAGE}"));
                    }
                    return Ok(if flag == "--register" {
                        Command::Register { all_users }
                    } else {
                        Command::Unregister { all_users }
                    });
                }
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
                "--theme" => {
                    let name = value(&flag)?;
                    let theme = dg_ui::egui_theme::find(&name).ok_or_else(|| {
                        let names: Vec<_> = dg_ui::egui_theme::all()
                            .iter()
                            .map(|t| t.name.as_str())
                            .collect();
                        format!("--theme: no theme `{name}`. Themes: {}", names.join(", "))
                    })?;
                    opts.themes = opts.themes.picking(&theme.name, theme.dark);
                }
                "--wireframe" => opts.wireframe = true,
                "--materials" => set_view(&mut opts, DebugView::Materials)?,
                "--textures" => set_view(&mut opts, DebugView::Textures)?,
                "--draw-calls" => set_view(&mut opts, DebugView::DrawCalls)?,
                "--material" | "--texture" => {
                    let v = value(&flag)?;
                    let view = if flag == "--material" {
                        DebugView::Materials
                    } else {
                        DebugView::Textures
                    };
                    set_view(&mut opts, view)?;
                    opts.pick = Some(
                        v.parse()
                            .map_err(|_| format!("{flag}: expected a number, got `{v}`"))?,
                    );
                }
                "--skeleton" => {
                    opts.skeleton = match value(&flag)?.as_str() {
                        "bones" => SkeletonMode::Bones,
                        "names" => SkeletonMode::Names,
                        other => return Err(format!("--skeleton: unknown mode `{other}`")),
                    }
                }
                "--shading" => {
                    opts.shading = match value(&flag)?.as_str() {
                        "shaded" => Shading::Shaded,
                        "base" => Shading::BaseColor,
                        "normals" => Shading::Normals,
                        "uv" => Shading::UvChecker,
                        other => return Err(format!("--shading: unknown mode `{other}`")),
                    }
                }
                "--yaw" => opts.yaw = Some(parse_f32(&value(&flag)?, &flag)?),
                "--pitch" => opts.pitch = Some(parse_f32(&value(&flag)?, &flag)?),
                "--fly" => opts.fly = true,
                "--animation" => {
                    let v = value(&flag)?;
                    opts.animation = Some(if v == "none" {
                        None
                    } else {
                        Some(v.parse().map_err(|_| {
                            format!("--animation: expected a number or none, got `{v}`")
                        })?)
                    });
                }
                "--time" => opts.time = parse_f32(&value(&flag)?, &flag)?,
                "--uv" => opts.uv = true,
                "--file-lights" => opts.file_lights = true,
                "--exposure" => opts.exposure = parse_f32(&value(&flag)?, &flag)?,
                "--environment" => match value(&flag)?.as_str() {
                    "studio" => {}
                    "none" => opts.no_environment = true,
                    path => opts.environment = Some(PathBuf::from(path)),
                },
                "--camera" => {
                    let v = value(&flag)?;
                    opts.camera = Some(
                        v.parse()
                            .map_err(|_| format!("--camera: expected a number, got `{v}`"))?,
                    );
                }
                "--transparent" => {
                    opts.transparent = true;
                    opts.ui = false;
                }
                "--channel" => {
                    use ui::textures::Channel;
                    opts.channel = match value(&flag)?.as_str() {
                        "rgba" => Channel::Rgba,
                        "rgb" => Channel::Rgb,
                        "r" => Channel::R,
                        "g" => Channel::G,
                        "b" => Channel::B,
                        "a" => Channel::A,
                        other => return Err(format!("--channel: unknown channel `{other}`")),
                    }
                }
                "--node" => {
                    let v = value(&flag)?;
                    opts.node = Some(
                        v.parse()
                            .map_err(|_| format!("--node: expected a number, got `{v}`"))?,
                    );
                }
                "--click" => {
                    let v = value(&flag)?;
                    opts.click = Some(
                        v.split_once(',')
                            .and_then(|(x, y)| {
                                Some((x.trim().parse().ok()?, y.trim().parse().ok()?))
                            })
                            .ok_or_else(|| format!("--click: expected X,Y, got `{v}`"))?,
                    );
                }
                other => return Err(format!("unknown option {other}\n\n{USAGE}")),
            }
        }

        match (screenshot, positional.len()) {
            (Some(out), 1) => Ok(Command::Screenshot {
                model: positional.remove(0),
                out,
                opts: opts.into(),
            }),
            (Some(_), _) => Err(format!("--screenshot needs exactly one model\n\n{USAGE}")),
            (None, 0) => Ok(Command::Window(None)),
            (None, 1) => Ok(Command::Window(Some(positional.remove(0)))),
            (None, _) => Err(format!("expected at most one model\n\n{USAGE}")),
        }
    }

    /// Sets the screenshot's debug view; only one may be asked for.
    fn set_view(opts: &mut ShotOptions, view: DebugView) -> Result<(), String> {
        if opts.debug != DebugView::Off && opts.debug != view {
            return Err("use only one of --materials, --textures and --draw-calls".into());
        }
        opts.debug = view;
        Ok(())
    }

    fn parse_f32(s: &str, name: &str) -> Result<f32, String> {
        s.parse()
            .map_err(|_| format!("{name}: invalid number `{s}`"))
    }
}
