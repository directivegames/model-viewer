//! Preferences kept between runs, in a small JSON file:
//! `%APPDATA%\ModelViewer\settings.json` on Windows,
//! `~/Library/Application Support/ModelViewer/settings.json` on macOS.
//! A missing or unreadable file gives the defaults.

use std::path::PathBuf;

use serde_json::{Value, json};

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
        path()
            .and_then(|p| std::fs::read_to_string(p).ok())
            .map(|text| Self::from_json(&text))
            .unwrap_or_default()
    }

    pub fn save(&self) {
        let Some(path) = path() else { return };
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        if let Err(e) = std::fs::write(&path, self.to_json()) {
            eprintln!("ModelViewer: cannot save {}: {e}", path.display());
        }
    }

    fn from_json(text: &str) -> Self {
        let v: Value = serde_json::from_str(text).unwrap_or(Value::Null);
        let d = Self::default();
        Self {
            check_for_updates: v["check_for_updates"]
                .as_bool()
                .unwrap_or(d.check_for_updates),
            last_update_check: v["last_update_check"].as_u64(),
            skipped_version: v["skipped_version"].as_str().map(str::to_string),
        }
    }

    fn to_json(&self) -> String {
        let v = json!({
            "check_for_updates": self.check_for_updates,
            "last_update_check": self.last_update_check,
            "skipped_version": self.skipped_version,
        });
        serde_json::to_string_pretty(&v).unwrap_or_default()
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

    #[test]
    fn round_trip() {
        let p = Prefs {
            check_for_updates: false,
            last_update_check: Some(1_800_000_000),
            skipped_version: Some("0.2.0".into()),
        };
        assert_eq!(Prefs::from_json(&p.to_json()), p);
    }

    #[test]
    fn bad_or_partial_files_give_defaults() {
        assert_eq!(Prefs::from_json("not json"), Prefs::default());
        assert_eq!(Prefs::from_json("{}"), Prefs::default());
        let p = Prefs::from_json(r#"{"skipped_version": "1.0.0"}"#);
        assert!(p.check_for_updates);
        assert_eq!(p.skipped_version.as_deref(), Some("1.0.0"));
    }
}
