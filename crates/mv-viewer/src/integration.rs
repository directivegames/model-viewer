//! Shell integration: `--register` / `--unregister` and the panel's
//! "Explorer" section on Windows (the registry work is in the `mv-shell-win`
//! crate), the "Finder" section on macOS (default app for glTF files, in
//! `macos.rs`); other platforms get stubs.

use crate::ui::{Integration, UiAction};

#[cfg(windows)]
mod imp {
    use std::path::PathBuf;

    use shell::register::{self, Scope, Status};

    use crate::ui::Integration;

    fn exe() -> Result<PathBuf, String> {
        std::env::current_exe().map_err(|e| format!("cannot find the program's path: {e}"))
    }

    pub fn register(all_users: bool) -> Result<Vec<String>, String> {
        let exe = exe()?;
        let scope = if all_users {
            Scope::Machine
        } else {
            Scope::User
        };
        let dll = Some(exe.with_file_name(shell::DLL_NAME)).filter(|p| p.is_file());
        if all_users && dll.is_none() {
            return Err(format!(
                "{} was not found next to the program",
                shell::DLL_NAME
            ));
        }
        register::register(scope, &exe, dll.as_deref())?;
        let status = register::status(&exe);
        let who = if all_users {
            "all users"
        } else {
            "the current user"
        };
        let mut notes = vec![format!(
            "Registered {} for glTF, FBX, USD, VOX, PLY and splat files ({who}).",
            exe.display()
        )];
        if status.thumbnails() {
            notes.push("Explorer thumbnails are on.".into());
        } else if status.thumbnails_missing.is_empty() {
            notes.push(
                "Explorer thumbnails need a registration for all users: run \
                 `ModelViewer --register --all-users` as administrator."
                    .into(),
            );
        }
        notes.extend(thumbnail_notes(&status));
        notes.extend(default_notes(&status));
        Ok(notes)
    }

    pub fn unregister(all_users: bool) -> Result<Vec<String>, String> {
        let scope = if all_users {
            Scope::Machine
        } else {
            Scope::User
        };
        register::unregister(scope)?;
        let who = if all_users {
            "all users"
        } else {
            "the current user"
        };
        Ok(vec![format!(
            "Unregistered for {who}: Explorer no longer uses Model Viewer for glTF, FBX, USD, VOX, PLY and splat files."
        )])
    }

    pub fn open_default_apps() -> Result<(), String> {
        register::open_default_apps()
    }

    /// Runs `ModelViewer <args>` as administrator and waits for it.
    pub fn elevated(args: &str) -> Result<(), String> {
        match register::run_elevated(&exe()?, args)? {
            0 => Ok(()),
            code => Err(format!("the administrator step failed (exit code {code})")),
        }
    }

    /// Types the thumbnail handler does not cover yet, after an update added
    /// them (the administrator step registers every type).
    fn thumbnail_notes(status: &Status) -> Vec<String> {
        if status.thumbnail_dll.is_none() || status.thumbnails_missing.is_empty() {
            return Vec::new();
        }
        vec![format!(
            "Explorer shows no thumbnails for {} files yet. Use Turn on thumbnails \
             to add them (asks for administrator rights).",
            status.thumbnails_missing.join(", ")
        )]
    }

    fn default_notes(status: &Status) -> Vec<String> {
        status
            .defaults_elsewhere
            .iter()
            .map(|d| {
                // egui's default font has no arrows; keep to plain characters.
                if d.installed {
                    format!(
                        "{} files open with {}, their chosen default app. To use Model \
                         Viewer, pick it in Default apps or in Open with > Choose another app.",
                        d.extension,
                        friendly(&d.prog_id)
                    )
                } else {
                    format!(
                        "{} files have no working default app: the app set for them was \
                         uninstalled, so Windows asks which app to use. Pick Model Viewer in \
                         Default apps, or in that prompt with Always.",
                        d.extension
                    )
                }
            })
            .collect()
    }

    /// `Applications\Cursor.exe` → `Cursor`; Store apps have opaque IDs.
    fn friendly(prog_id: &str) -> String {
        if let Some(exe) = prog_id.strip_prefix(r"Applications\") {
            exe.trim_end_matches(".exe").to_string()
        } else if prog_id.starts_with("AppX") {
            "a Microsoft Store app".to_string()
        } else {
            prog_id.to_string()
        }
    }

    pub fn summary() -> Integration {
        let exe = exe().unwrap_or_default();
        let status = register::status(&exe);
        let other = [&status.user_command, &status.machine_command]
            .into_iter()
            .flatten()
            .next();
        let text = match (status.registered(), status.this_exe) {
            (false, _) => {
                "Not registered for glTF, FBX, USD, VOX, PLY and splat files.".to_string()
            }
            (true, true) => "Registered for glTF, FBX, USD, VOX, PLY and splat files.".to_string(),
            (true, false) => format!(
                "Registered to another copy: {}",
                other.map_or("", String::as_str)
            ),
        };
        Integration {
            status: text,
            registered: status.registered(),
            thumbnails: status.thumbnails(),
            default_elsewhere: !status.defaults_elsewhere.is_empty(),
            notes: thumbnail_notes(&status)
                .into_iter()
                .chain(default_notes(&status))
                .collect(),
            message: None,
            busy: false,
        }
    }
}

#[cfg(not(windows))]
mod imp {
    const ONLY_WINDOWS: &str = "--register and --unregister are only available on Windows";

    pub fn register(_all_users: bool) -> Result<Vec<String>, String> {
        Err(ONLY_WINDOWS.into())
    }

    pub fn unregister(_all_users: bool) -> Result<Vec<String>, String> {
        Err(ONLY_WINDOWS.into())
    }

    pub fn open_default_apps() -> Result<(), String> {
        Err(ONLY_WINDOWS.into())
    }

    pub fn elevated(_args: &str) -> Result<(), String> {
        Err(ONLY_WINDOWS.into())
    }

    #[cfg(target_os = "macos")]
    pub use super::finder::summary;

    #[cfg(not(target_os = "macos"))]
    pub fn summary() -> crate::ui::Integration {
        unreachable!("the integration section is only shown on Windows and macOS")
    }
}

/// The panel's Finder section (macOS): which app opens glTF files.
#[cfg(target_os = "macos")]
mod finder {
    use crate::macos::{self, Handler};
    use crate::ui::Integration;

    pub fn summary() -> Integration {
        let defaults = macos::default_apps();
        let mut notes = Vec::new();
        let status = if !defaults.supported {
            "Checking the default app for glTF, FBX, USD, VOX, PLY and splat files needs macOS 12 or later."
                .to_string()
        } else {
            for (ext, handler) in &defaults.handlers {
                match handler {
                    Handler::ThisApp => {}
                    Handler::Other(app) => notes.push(format!("{ext} files open with {app}.")),
                    Handler::Nothing => notes.push(format!("{ext} files have no default app.")),
                }
            }
            if notes.is_empty() {
                "Model Viewer opens glTF, FBX, USD, VOX, PLY and splat files from Finder."
                    .to_string()
            } else if defaults.bundled {
                "Model Viewer is not the default app for all model files.".to_string()
            } else {
                "Running outside ModelViewer.app: macOS can only make an app bundle the \
                 default."
                    .to_string()
            }
        };
        Integration {
            status,
            registered: false,
            thumbnails: false,
            default_elsewhere: defaults.supported && defaults.bundled && !notes.is_empty(),
            notes,
            message: None,
            busy: false,
        }
    }

    pub fn make_default(done: impl FnOnce(String) + Send + 'static) {
        macos::make_default(move |result| {
            done(match result {
                Ok(()) => {
                    "Model Viewer is now the default app for glTF, FBX, USD, VOX, PLY and splat files.".into()
                }
                Err(e) => e,
            })
        });
    }
}

/// `ModelViewer --register [--all-users]`.
pub fn register_cli(all_users: bool) -> Result<(), String> {
    for note in imp::register(all_users)? {
        println!("{note}");
    }
    Ok(())
}

/// `ModelViewer --unregister [--all-users]`.
pub fn unregister_cli(all_users: bool) -> Result<(), String> {
    for note in imp::unregister(all_users)? {
        println!("{note}");
    }
    Ok(())
}

/// The panel's Explorer (Windows) or Finder (macOS) section; `None`
/// elsewhere.
pub fn summary() -> Option<Integration> {
    cfg!(any(windows, target_os = "macos")).then(imp::summary)
}

/// Makes Model Viewer the default app for glTF files (macOS; the Finder
/// section's button). macOS may ask the user first, so the answer comes
/// later: `done` gets the message to show, on another thread.
pub fn make_default(done: impl FnOnce(String) + Send + 'static) {
    #[cfg(target_os = "macos")]
    finder::make_default(done);
    #[cfg(not(target_os = "macos"))]
    done("Changing the default app from Model Viewer is only available on macOS.".into());
}

/// The command line for an action that needs administrator rights, if
/// `action` is one.
pub fn elevated_args(action: UiAction) -> Option<&'static str> {
    match action {
        UiAction::EnableThumbnails => Some("--register --all-users"),
        UiAction::DisableThumbnails => Some("--unregister --all-users"),
        _ => None,
    }
}

/// Runs an administrator action (blocks until the elevated process ends;
/// call it off the UI thread). Returns the message to show.
pub fn run_elevated(args: &str) -> String {
    match imp::elevated(args) {
        Ok(()) if args.starts_with("--register") => "Explorer thumbnails are on. Folders \
            already open may need a refresh (F5)."
            .into(),
        Ok(()) => "Explorer thumbnails are off.".into(),
        Err(e) => e,
    }
}

/// Handles the Explorer section's buttons that need no administrator
/// rights and finish at once; returns the refreshed section.
pub fn handle(action: UiAction) -> Option<Integration> {
    let result = match action {
        UiAction::Register => imp::register(false).map(|n| n.into_iter().next()),
        UiAction::Unregister => imp::unregister(false).map(|n| n.into_iter().next()),
        UiAction::DefaultApps => imp::open_default_apps().map(|()| None),
        _ => return None,
    };
    with_message(match result {
        Ok(message) => message,
        Err(e) => Some(e),
    })
}

/// The refreshed section with `message` shown.
pub fn with_message(message: Option<String>) -> Option<Integration> {
    let mut section = summary()?;
    section.message = message;
    Some(section)
}
