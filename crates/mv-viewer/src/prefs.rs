//! Preferences kept between runs, in a small JSON file:
//! `%APPDATA%\ModelViewer\settings.json` on Windows,
//! `~/Library/Application Support/ModelViewer/settings.json` on macOS,
//! `~/.config/ModelViewer/settings.json` on Linux, and the browser's local
//! storage in the web version. A missing or unreadable file gives the
//! defaults.
//!
//! The window writes it: the view settings under `"view"`, its placement
//! under `"window"`, the UI size under `"zoom"`, the choice of theme under `"theme"`. Each save
//! rewrites only its own keys in the file as it is now, so the other keys stay. `check_for_updates` and
//! `skipped_version`, from before 0.11, are no longer read.

// The web version keeps no window placement or environment file.
#![cfg_attr(target_arch = "wasm32", allow(dead_code))]

use std::io;
use std::path::PathBuf;
use std::sync::Mutex;

use dg_ui::egui_theme::{Appearance, Themes};
use serde_json::{Map, Value, json};

use crate::renderer::{DebugView, Settings, Shading, SkeletonMode};

/// Where the window was: its restored (not maximized) outer position and
/// inner size in physical pixels, and whether it was maximized.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Placement {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
    pub maximized: bool,
}

/// The saved window placement, if there is a usable one.
pub fn load_placement() -> Option<Placement> {
    placement_from_json(&read()["window"])
}

pub fn save_placement(p: &Placement) {
    edit(|m| {
        m.insert("window".into(), placement_to_json(p));
    });
}

fn placement_from_json(v: &Value) -> Option<Placement> {
    let int = |key: &str| v[key].as_i64().and_then(|n| i32::try_from(n).ok());
    let size = |key: &str| v[key].as_u64().and_then(|n| u32::try_from(n).ok());
    let p = Placement {
        x: int("x")?,
        y: int("y")?,
        width: size("width")?,
        height: size("height")?,
        maximized: v["maximized"].as_bool().unwrap_or(false),
    };
    (p.width > 0 && p.height > 0).then_some(p)
}

fn placement_to_json(p: &Placement) -> Value {
    json!({
        "x": p.x,
        "y": p.y,
        "width": p.width,
        "height": p.height,
        "maximized": p.maximized,
    })
}

/// The UI size (see [`crate::ui::zoom`]), or 100%.
pub fn load_zoom() -> f32 {
    read()["zoom"]
        .as_f64()
        .map_or(1.0, |z| crate::ui::zoom::clamp(z as f32))
}

pub fn save_zoom(zoom: f32) {
    edit(|m| {
        m.insert("zoom".into(), json!(zoom));
    });
}

/// The user's choice of theme. New users start as the system is; a settings
/// file from before the themes keeps the dark look the app had.
pub fn load_themes() -> Themes {
    let settings = read();
    if let Some(themes) = themes_from_json(&settings) {
        return themes;
    }
    let themes = Themes {
        appearance: if settings.is_object() {
            Appearance::Dark
        } else {
            Appearance::System
        },
        ..Themes::default()
    };
    // So that the next start does not take a new user's file for an old one.
    if let Err(e) = save_themes(&themes) {
        eprintln!("ModelViewer: cannot save the settings: {e}");
    }
    themes
}

fn themes_from_json(settings: &Value) -> Option<Themes> {
    serde_json::from_value(settings.get("theme")?.clone()).ok()
}

pub fn save_themes(themes: &Themes) -> io::Result<()> {
    let themes = serde_json::to_value(themes)?;
    try_edit(|m| {
        m.insert("theme".into(), themes);
    })
}

/// How many recent files and links are kept.
pub const RECENT_MAX: usize = 10;

/// Recently opened files and links, newest first.
pub fn load_recent() -> Vec<String> {
    recent_from_json(&read()["recent"])
}

/// Puts `entry` first in the recent list (once) and returns the list.
pub fn add_recent(entry: &str) -> Vec<String> {
    let mut list = Vec::new();
    edit(|m| {
        list = with_recent(
            recent_from_json(m.get("recent").unwrap_or(&Value::Null)),
            entry,
        );
        m.insert("recent".into(), json!(list));
    });
    list
}

pub fn clear_recent() {
    edit(|m| {
        m.insert("recent".into(), json!([]));
    });
}

fn recent_from_json(v: &Value) -> Vec<String> {
    v.as_array()
        .map(|a| {
            a.iter()
                .filter_map(Value::as_str)
                .filter(|s| !s.is_empty())
                .take(RECENT_MAX)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default()
}

/// `list` with `entry` moved (or added) to the front, at most
/// [`RECENT_MAX`] long. Paths compare without regard to case on Windows.
fn with_recent(mut list: Vec<String>, entry: &str) -> Vec<String> {
    let same = |a: &str| {
        if cfg!(windows) {
            a.eq_ignore_ascii_case(entry)
        } else {
            a == entry
        }
    };
    list.retain(|e| !same(e));
    list.insert(0, entry.to_string());
    list.truncate(RECENT_MAX);
    list
}

/// The environment image the user loaded, if any (else the studio).
pub fn load_environment() -> Option<PathBuf> {
    read()["environment_file"]
        .as_str()
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
}

pub fn save_environment(path: Option<&std::path::Path>) {
    edit(|m| {
        m.insert(
            "environment_file".into(),
            json!(path.map(|p| p.to_string_lossy().into_owned())),
        );
    });
}

/// Exposure is kept within ± this many stops.
pub const EXPOSURE_RANGE: f32 = 4.0;

/// The view settings saved by the window, or the defaults.
pub fn load_view() -> Settings {
    view_from_json(&read()["view"])
}

pub fn save_view(s: &Settings) {
    edit(|m| {
        m.insert("view".into(), view_to_json(s));
    });
}

fn view_from_json(v: &Value) -> Settings {
    let d = Settings::default();
    let flag = |key: &str, default: bool| v[key].as_bool().unwrap_or(default);
    let shading = match v["shading"].as_str() {
        Some("shaded") => Shading::Shaded,
        Some("base_colour") => Shading::BaseColor,
        Some("normals") => Shading::Normals,
        Some("uv_checker") => Shading::UvChecker,
        _ => d.shading,
    };
    let background = match v["background"].as_array().map(Vec::as_slice) {
        Some([r, g, b]) => match (r.as_f64(), g.as_f64(), b.as_f64()) {
            (Some(r), Some(g), Some(b)) => [r, g, b].map(|c| (c as f32).clamp(0.0, 1.0)),
            _ => d.background,
        },
        _ => d.background,
    };
    Settings {
        shading,
        lighting: flag("lighting", d.lighting),
        shadows: flag("shadows", d.shadows),
        wireframe: flag("wireframe", d.wireframe),
        grid: flag("grid", d.grid),
        debug: match v["debug"].as_str() {
            Some("materials") => DebugView::Materials,
            Some("textures") => DebugView::Textures,
            Some("draw_calls") => DebugView::DrawCalls,
            Some(_) => DebugView::Off,
            // Before textures: one flag per view.
            None if flag("materials", false) => DebugView::Materials,
            None if flag("draw_calls", false) => DebugView::DrawCalls,
            None => d.debug,
        },
        skeleton: match &v["skeleton"] {
            Value::String(m) if m == "off" => SkeletonMode::Off,
            Value::String(m) if m == "bones" => SkeletonMode::Bones,
            Value::String(m) if m == "names" => SkeletonMode::Names,
            // Before names: on or off.
            Value::Bool(true) => SkeletonMode::Bones,
            Value::Bool(false) => SkeletonMode::Off,
            _ => d.skeleton,
        },
        vsync: flag("vsync", d.vsync),
        auto_reload: flag("auto_reload", d.auto_reload),
        file_lights: flag("file_lights", d.file_lights),
        environment: flag("environment", d.environment),
        environment_background: flag("environment_background", d.environment_background),
        exposure: v["exposure"].as_f64().map_or(d.exposure, |e| {
            (e as f32).clamp(-EXPOSURE_RANGE, EXPOSURE_RANGE)
        }),
        background,
        fly: false,
    }
}

fn view_to_json(s: &Settings) -> Value {
    let shading = match s.shading {
        Shading::Shaded => "shaded",
        Shading::BaseColor => "base_colour",
        Shading::Normals => "normals",
        Shading::UvChecker => "uv_checker",
    };
    // Through the f32's shortest text form, so 0.05 is saved as 0.05 and
    // not as 0.05000000074505806.
    let short = |c: f32| c.to_string().parse::<f64>().unwrap_or(c as f64);
    json!({
        "shading": shading,
        "lighting": s.lighting,
        "shadows": s.shadows,
        "wireframe": s.wireframe,
        "grid": s.grid,
        "debug": match s.debug {
            DebugView::Off => "off",
            DebugView::Materials => "materials",
            DebugView::Textures => "textures",
            DebugView::DrawCalls => "draw_calls",
        },
        "skeleton": match s.skeleton {
            SkeletonMode::Off => "off",
            SkeletonMode::Bones => "bones",
            SkeletonMode::Names => "names",
        },
        "vsync": s.vsync,
        "auto_reload": s.auto_reload,
        "file_lights": s.file_lights,
        "environment": s.environment,
        "environment_background": s.environment_background,
        "exposure": short(s.exposure),
        "background": s.background.map(short),
    })
}

/// The file's contents, or `Null` if it is missing or unreadable.
fn read() -> Value {
    load_text()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or(Value::Null)
}

/// Rereads the file, lets `f` change its keys and writes it back. Saves from
/// different threads take turns.
fn edit(f: impl FnOnce(&mut Map<String, Value>)) {
    if let Err(e) = try_edit(f) {
        eprintln!("ModelViewer: cannot save the settings: {e}");
    }
}

fn try_edit(f: impl FnOnce(&mut Map<String, Value>)) -> io::Result<()> {
    static LOCK: Mutex<()> = Mutex::new(());
    let _guard = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut map = match read() {
        Value::Object(m) => m,
        _ => Map::new(),
    };
    f(&mut map);
    store_text(&serde_json::to_string_pretty(&Value::Object(map))?)
}

#[cfg(not(target_arch = "wasm32"))]
fn load_text() -> Option<String> {
    std::fs::read_to_string(path()?).ok()
}

#[cfg(not(target_arch = "wasm32"))]
fn store_text(text: &str) -> io::Result<()> {
    let Some(path) = path() else {
        return Err(io::Error::other("there is no settings folder"));
    };
    let written = path
        .parent()
        .map_or(Ok(()), std::fs::create_dir_all)
        .and_then(|()| std::fs::write(&path, text));
    written.map_err(|e| io::Error::new(e.kind(), format!("{}: {e}", path.display())))
}

/// The web version keeps the same JSON in the browser's local storage.
#[cfg(target_arch = "wasm32")]
const STORAGE_KEY: &str = "ModelViewer.settings";

#[cfg(target_arch = "wasm32")]
fn load_text() -> Option<String> {
    let storage = web_sys::window()?.local_storage().ok()??;
    storage.get_item(STORAGE_KEY).ok()?
}

#[cfg(target_arch = "wasm32")]
fn store_text(text: &str) -> io::Result<()> {
    let storage = web_sys::window().and_then(|w| w.local_storage().ok().flatten());
    match storage.map(|s| s.set_item(STORAGE_KEY, text)) {
        Some(Ok(())) => Ok(()),
        _ => Err(io::Error::other("the browser keeps no data for this page")),
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn path() -> Option<PathBuf> {
    let base = if cfg!(windows) {
        PathBuf::from(std::env::var_os("APPDATA")?)
    } else if cfg!(target_os = "macos") {
        PathBuf::from(std::env::var_os("HOME")?).join("Library/Application Support")
    } else {
        std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .or_else(|| Some(PathBuf::from(std::env::var_os("HOME")?).join(".config")))?
    };
    Some(base.join("ModelViewer").join("settings.json"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(text: &str) -> Value {
        serde_json::from_str(text).unwrap_or(Value::Null)
    }

    #[test]
    fn view_round_trip() {
        let s = Settings {
            shading: Shading::Normals,
            lighting: false,
            shadows: false,
            wireframe: true,
            grid: false,
            debug: DebugView::Textures,
            skeleton: SkeletonMode::Names,
            vsync: false,
            auto_reload: false,
            file_lights: true,
            environment: false,
            exposure: 1.5,
            environment_background: false,
            background: [0.25, 0.5, 0.05],
            fly: false,
        };
        assert_eq!(view_from_json(&view_to_json(&s)), s);
        // Fly mode is not saved.
        let flying = Settings { fly: true, ..s };
        assert_eq!(view_from_json(&view_to_json(&flying)), s);
        assert_eq!(view_to_json(&s)["background"], json!([0.25, 0.5, 0.05]));
    }

    #[test]
    fn bad_or_partial_view_gives_defaults() {
        assert_eq!(view_from_json(&Value::Null), Settings::default());
        let s = view_from_json(&parse(
            r#"{"grid": false, "shading": "toon", "background": [1, "x", 0]}"#,
        ));
        assert!(!s.grid);
        assert_eq!(s.shading, Settings::default().shading);
        assert_eq!(s.background, Settings::default().background);
        // Older files: one flag per view.
        let s = view_from_json(&parse(r#"{"materials": true, "draw_calls": true}"#));
        assert_eq!(s.debug, DebugView::Materials);
        let s = view_from_json(&parse(r#"{"draw_calls": true}"#));
        assert_eq!(s.debug, DebugView::DrawCalls);
    }

    #[test]
    fn the_choice_of_theme_is_read_back() {
        let themes = Themes::default().picking("Nord", true);
        let saved = json!({ "theme": serde_json::to_value(&themes).unwrap() });
        assert_eq!(themes_from_json(&saved), Some(themes));
        assert_eq!(themes_from_json(&parse(r#"{"zoom": 1.2}"#)), None);
        assert_eq!(themes_from_json(&parse(r#"{"theme": 3}"#)), None);
    }

    #[test]
    fn recent_list() {
        let list = with_recent(vec!["a".into(), "b".into()], "b");
        assert_eq!(list, ["b", "a"]);
        let mut long: Vec<String> = (0..RECENT_MAX).map(|i| i.to_string()).collect();
        long = with_recent(long, "new");
        assert_eq!(long.len(), RECENT_MAX);
        assert_eq!(long[0], "new");
        assert_eq!(recent_from_json(&parse(r#"["x", 3, "", "y"]"#)), ["x", "y"]);
        assert!(recent_from_json(&Value::Null).is_empty());
    }

    #[test]
    fn placement_round_trip() {
        let p = Placement {
            x: -1200,
            y: 40,
            width: 1600,
            height: 900,
            maximized: true,
        };
        assert_eq!(placement_from_json(&placement_to_json(&p)), Some(p));
    }

    #[test]
    fn bad_placement_is_ignored() {
        assert_eq!(placement_from_json(&Value::Null), None);
        assert_eq!(
            placement_from_json(&parse(r#"{"x": 0, "y": 0, "width": 800}"#)),
            None
        );
        assert_eq!(
            placement_from_json(&parse(r#"{"x": 0, "y": 0, "width": 0, "height": 600}"#)),
            None
        );
        assert_eq!(
            placement_from_json(&parse(r#"{"x": 0, "y": 0, "width": -5, "height": 600}"#)),
            None
        );
    }
}
