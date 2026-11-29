//! Preferences kept between runs, in a small JSON file:
//! `%APPDATA%\ModelViewer\settings.json` on Windows,
//! `~/Library/Application Support/ModelViewer/settings.json` on macOS.
//! A missing or unreadable file gives the defaults.
//!
//! Two parts of the app write it: the updater ([`Prefs`]) and the window
//! (the view settings, under `"view"`). Each save rewrites only its own keys
//! in the file as it is now, so neither drops the other's.

use std::path::PathBuf;
use std::sync::Mutex;

use serde_json::{Map, Value, json};

use crate::renderer::{Settings, Shading};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Prefs {
    /// Look for a new release at start (at most once a day).
    pub check_for_updates: bool,
    /// When the last check ran, in seconds since 1970.
    pub last_update_check: Option<u64>,
    /// A release the user chose to skip; automatic checks do not offer it.
    pub skipped_version: Option<String>,
}

impl Default for Prefs {
    fn default() -> Self {
        Self {
            check_for_updates: true,
            last_update_check: None,
            skipped_version: None,
        }
    }
}

impl Prefs {
    pub fn load() -> Self {
        Self::from_json(&read())
    }

    pub fn save(&self) {
        edit(|m| self.write_into(m));
    }

    fn from_json(v: &Value) -> Self {
        let d = Self::default();
        Self {
            check_for_updates: v["check_for_updates"]
                .as_bool()
                .unwrap_or(d.check_for_updates),
            last_update_check: v["last_update_check"].as_u64(),
            skipped_version: v["skipped_version"].as_str().map(str::to_string),
        }
    }

    fn write_into(&self, m: &mut Map<String, Value>) {
        m.insert("check_for_updates".into(), json!(self.check_for_updates));
        m.insert("last_update_check".into(), json!(self.last_update_check));
        m.insert("skipped_version".into(), json!(self.skipped_version));
    }
}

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
        wireframe: flag("wireframe", d.wireframe),
        grid: flag("grid", d.grid),
        stats: flag("stats", d.stats),
        gizmo: flag("gizmo", d.gizmo),
        vsync: flag("vsync", d.vsync),
        background,
    }
}

fn view_to_json(s: &Settings) -> Value {
    let shading = match s.shading {
        Shading::Shaded => "shaded",
        Shading::BaseColor => "base_colour",
        Shading::Normals => "normals",
    };
    // Through the f32's shortest text form, so 0.05 is saved as 0.05 and
    // not as 0.05000000074505806.
    let short = |c: f32| c.to_string().parse::<f64>().unwrap_or(c as f64);
    json!({
        "shading": shading,
        "lighting": s.lighting,
        "wireframe": s.wireframe,
        "grid": s.grid,
        "stats": s.stats,
        "gizmo": s.gizmo,
        "vsync": s.vsync,
        "background": s.background.map(short),
    })
}

/// The file's contents, or `Null` if it is missing or unreadable.
fn read() -> Value {
    path()
        .and_then(|p| std::fs::read_to_string(p).ok())
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or(Value::Null)
}

/// Rereads the file, lets `f` change its keys and writes it back. Saves from
/// the updater's thread and the UI thread take turns.
fn edit(f: impl FnOnce(&mut Map<String, Value>)) {
    static LOCK: Mutex<()> = Mutex::new(());
    let _guard = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let Some(path) = path() else { return };
    let mut map = match read() {
        Value::Object(m) => m,
        _ => Map::new(),
    };
    f(&mut map);
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let text = serde_json::to_string_pretty(&Value::Object(map)).unwrap_or_default();
    if let Err(e) = std::fs::write(&path, text) {
        eprintln!("ModelViewer: cannot save {}: {e}", path.display());
    }
}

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
    fn round_trip() {
        let p = Prefs {
            check_for_updates: false,
            last_update_check: Some(1_800_000_000),
            skipped_version: Some("0.2.0".into()),
        };
        let mut m = Map::new();
        p.write_into(&mut m);
        assert_eq!(Prefs::from_json(&Value::Object(m)), p);
    }

    #[test]
    fn bad_or_partial_files_give_defaults() {
        assert_eq!(Prefs::from_json(&parse("not json")), Prefs::default());
        assert_eq!(Prefs::from_json(&parse("{}")), Prefs::default());
        let p = Prefs::from_json(&parse(r#"{"skipped_version": "1.0.0"}"#));
        assert!(p.check_for_updates);
        assert_eq!(p.skipped_version.as_deref(), Some("1.0.0"));
    }

    #[test]
    fn view_round_trip() {
        let s = Settings {
            shading: Shading::Normals,
            lighting: false,
            wireframe: true,
            grid: false,
            stats: false,
            gizmo: false,
            vsync: false,
            background: [0.25, 0.5, 0.05],
        };
        assert_eq!(view_from_json(&view_to_json(&s)), s);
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
    }
}
