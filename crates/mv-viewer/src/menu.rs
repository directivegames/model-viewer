//! The native menu bar, built with muda: under the title bar on Windows (with
//! a dark bar), the menu bar at the top of the screen on macOS. Each item's
//! ID is its [`Command`]'s; clicks arrive as `UserEvent::Menu`. Check marks
//! and enabled states follow the viewer ([`MenuBar::sync`]).
//!
//! Shortcuts: on Windows the items show their keys, but the menu does not
//! act on them (that would need `TranslateAcceleratorW` in winit's message
//! loop); the app's own key handling does. macOS menus act on their key
//! equivalents themselves, so there only Cmd+O and Cmd+Q are attached (plain
//! letters as key equivalents are untested) and the app leaves Cmd+O to the
//! menu.

use muda::accelerator::{Accelerator, Code, Modifiers};
use muda::{AboutMetadata, CheckMenuItem, IsMenuItem, Menu, MenuItem, PredefinedMenuItem, Submenu};
use winit::window::Window;

use crate::command::Command;
use crate::renderer::{Settings, Shading};

/// What the menu shows checked and enabled.
pub struct MenuState<'a> {
    pub settings: &'a Settings,
    pub show_panel: bool,
    pub wireframe_supported: bool,
    pub has_model: bool,
}

pub struct MenuBar {
    menu: Menu,
    /// Items that need a model.
    model_items: Vec<MenuItem>,
    checks: Vec<(Command, CheckMenuItem)>,
}

/// Ctrl on Windows, Cmd on macOS.
const PRIMARY: Modifiers = if cfg!(target_os = "macos") {
    Modifiers::META
} else {
    Modifiers::CONTROL
};

/// A single-key shortcut, shown on Windows only (see the module docs).
fn key(code: Code) -> Option<Accelerator> {
    cfg!(windows).then(|| Accelerator::new(Modifiers::empty(), code))
}

fn item(command: Command, text: &str, accelerator: Option<Accelerator>) -> MenuItem {
    MenuItem::with_id(command.id(), text, true, accelerator)
}

fn check(command: Command, text: &str, accelerator: Option<Accelerator>) -> CheckMenuItem {
    CheckMenuItem::with_id(command.id(), text, true, false, accelerator)
}

impl MenuBar {
    pub fn new() -> Result<MenuBar, muda::Error> {
        let open = item(
            Command::Open,
            "&Open…",
            Some(Accelerator::new(PRIMARY, Code::KeyO)),
        );
        let frame = item(Command::Frame, "&Frame model", key(Code::KeyF));
        let reset = item(Command::Reset, "&Reset view", key(Code::KeyR));
        let checks = vec![
            (
                Command::Shading(Shading::Shaded),
                check(
                    Command::Shading(Shading::Shaded),
                    "&Shaded",
                    key(Code::Digit1),
                ),
            ),
            (
                Command::Shading(Shading::BaseColor),
                check(
                    Command::Shading(Shading::BaseColor),
                    "&Base colour",
                    key(Code::Digit2),
                ),
            ),
            (
                Command::Shading(Shading::Normals),
                check(
                    Command::Shading(Shading::Normals),
                    "&Normals",
                    key(Code::Digit3),
                ),
            ),
            (
                Command::Lighting,
                check(Command::Lighting, "&Lighting", key(Code::KeyL)),
            ),
            (
                Command::Wireframe,
                check(Command::Wireframe, "&Wireframe", key(Code::KeyW)),
            ),
            (
                Command::Grid,
                check(Command::Grid, "&Grid", key(Code::KeyG)),
            ),
            (
                Command::Gizmo,
                check(Command::Gizmo, "&Axis gizmo", key(Code::KeyA)),
            ),
            (
                Command::Stats,
                check(Command::Stats, "S&tats", key(Code::KeyS)),
            ),
            (
                Command::Details,
                check(Command::Details, "&Details panel", None),
            ),
        ];
        let c = |cmd: Command| -> &dyn IsMenuItem {
            &checks
                .iter()
                .find(|(c, _)| *c == cmd)
                .expect("check item")
                .1
        };
        let sep = PredefinedMenuItem::separator;

        let menu = Menu::new();
        let about = PredefinedMenuItem::about(
            Some("About Model Viewer"),
            Some(AboutMetadata {
                name: Some("Model Viewer".into()),
                version: Some(crate::update::current_version().to_string()),
                comments: Some("Viewer for glTF 3D models".into()),
                license: Some(env!("CARGO_PKG_LICENSE").into()),
                website: Some(env!("CARGO_PKG_REPOSITORY").into()),
                ..Default::default()
            }),
        );

        #[cfg(target_os = "macos")]
        menu.append(&Submenu::with_items(
            "Model Viewer",
            true,
            &[
                &about,
                &sep(),
                &PredefinedMenuItem::services(None),
                &sep(),
                &PredefinedMenuItem::hide(None),
                &PredefinedMenuItem::hide_others(None),
                &PredefinedMenuItem::show_all(None),
                &sep(),
                &PredefinedMenuItem::quit(None),
            ],
        )?)?;

        #[cfg(target_os = "macos")]
        menu.append(&Submenu::with_items("&File", true, &[&open])?)?;
        #[cfg(not(target_os = "macos"))]
        menu.append(&Submenu::with_items(
            "&File",
            true,
            &[
                &open,
                &sep(),
                &item(
                    Command::Quit,
                    "E&xit",
                    Some(Accelerator::new(Modifiers::ALT, Code::F4)),
                ),
            ],
        )?)?;

        menu.append(&Submenu::with_items(
            "&View",
            true,
            &[
                c(Command::Shading(Shading::Shaded)),
                c(Command::Shading(Shading::BaseColor)),
                c(Command::Shading(Shading::Normals)),
                &sep(),
                c(Command::Lighting),
                c(Command::Wireframe),
                c(Command::Grid),
                c(Command::Gizmo),
                c(Command::Stats),
                &sep(),
                c(Command::Details),
                &sep(),
                &frame,
                &reset,
            ],
        )?)?;

        #[cfg(target_os = "macos")]
        menu.append(&Submenu::with_items(
            "Window",
            true,
            &[
                &PredefinedMenuItem::minimize(None),
                &PredefinedMenuItem::maximize(None),
                &sep(),
                &PredefinedMenuItem::fullscreen(None),
            ],
        )?)?;

        let updates = item(Command::CheckForUpdates, "Check for &updates…", None);
        let notes = item(Command::ReleaseNotes, "&Release notes", None);
        #[cfg(target_os = "macos")]
        menu.append(&Submenu::with_items("Help", true, &[&updates, &notes])?)?;
        #[cfg(not(target_os = "macos"))]
        menu.append(&Submenu::with_items(
            "&Help",
            true,
            &[&updates, &notes, &sep(), &about],
        )?)?;

        Ok(MenuBar {
            menu,
            model_items: vec![frame, reset],
            checks,
        })
    }

    /// Shows the menu bar on `window` (Windows) or as the app's menu
    /// (macOS; call after the app has launched).
    pub fn attach(&self, window: &Window) {
        #[cfg(windows)]
        {
            use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
            if let Ok(handle) = window.window_handle()
                && let RawWindowHandle::Win32(w) = handle.as_raw()
            {
                // SAFETY: the handle is the live window's HWND.
                let result = unsafe {
                    self.menu
                        .init_for_hwnd_with_theme(w.hwnd.get(), muda::MenuTheme::Dark)
                };
                if let Err(e) = result {
                    eprintln!("ModelViewer: cannot add the menu bar: {e}");
                }
            }
        }
        #[cfg(target_os = "macos")]
        {
            let _ = window;
            self.menu.init_for_nsapp();
        }
    }

    /// Updates check marks and enabled states. Cheap when nothing changed;
    /// compares with the items themselves because a click on a check item
    /// flips its mark before the app sees the event.
    pub fn sync(&self, s: &MenuState) {
        let shaded = s.settings.shading == Shading::Shaded;
        for (command, item) in &self.checks {
            let (checked, enabled) = match *command {
                Command::Shading(mode) => (s.settings.shading == mode, true),
                Command::Lighting => (s.settings.lighting, shaded),
                Command::Wireframe => (s.settings.wireframe, s.wireframe_supported),
                Command::Grid => (s.settings.grid, true),
                Command::Gizmo => (s.settings.gizmo, true),
                Command::Stats => (s.settings.stats, true),
                Command::Details => (s.show_panel, true),
                _ => continue,
            };
            if item.is_checked() != checked {
                item.set_checked(checked);
            }
            if item.is_enabled() != enabled {
                item.set_enabled(enabled);
            }
        }
        for item in &self.model_items {
            if item.is_enabled() != s.has_model {
                item.set_enabled(s.has_model);
            }
        }
    }
}
