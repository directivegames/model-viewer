//! The native menu bar, built with muda: under the title bar on Windows (with
//! a dark bar), the menu bar at the top of the screen on macOS. Each item's
//! ID is its [`Command`]'s; clicks arrive as `UserEvent::Menu`.
//!
//! Shortcuts: on Windows Ctrl+O, Ctrl+L and Ctrl+C are shown, but the menu does not act on them
//! (that would need `TranslateAcceleratorW` in winit's message loop); the
//! app's own key handling does. macOS menus act on their key equivalents
//! themselves, so the app leaves Cmd+O, Cmd+L and Cmd+C to the menu there.

use muda::accelerator::{Accelerator, Code, Modifiers};
use muda::{AboutMetadata, Menu, MenuItem, PredefinedMenuItem, Submenu};
use winit::window::Window;

use crate::command::Command;

pub struct MenuBar {
    menu: Menu,
    /// File > Open Recent, rebuilt by [`MenuBar::set_recent`].
    recent: Submenu,
}

/// Menu item IDs of the recent entries ("recent-0", …) and of Clear Recent.
pub const RECENT_PREFIX: &str = "recent-";
pub const CLEAR_RECENT: &str = "recent-clear";

/// Ctrl on Windows, Cmd on macOS.
const PRIMARY: Modifiers = if cfg!(target_os = "macos") {
    Modifiers::META
} else {
    Modifiers::CONTROL
};

fn item(command: Command, text: &str, accelerator: Option<Accelerator>) -> MenuItem {
    MenuItem::with_id(command.id(), text, true, accelerator)
}

impl MenuBar {
    pub fn new() -> Result<MenuBar, muda::Error> {
        let open = item(
            Command::Open,
            "&Open…",
            Some(Accelerator::new(PRIMARY, Code::KeyO)),
        );
        let open_url = item(
            Command::OpenUrl,
            "Open &URL…",
            Some(Accelerator::new(PRIMARY, Code::KeyL)),
        );
        let reload = item(
            Command::Reload,
            "&Reload",
            Some(Accelerator::new(Modifiers::empty(), Code::F5)),
        );
        let save = item(
            Command::SaveView,
            "&Save View As…",
            Some(Accelerator::new(PRIMARY, Code::KeyS)),
        );
        let save_transparent = item(
            Command::SaveViewTransparent,
            "Save View with &Transparent Background…",
            Some(Accelerator::new(PRIMARY | Modifiers::SHIFT, Code::KeyS)),
        );
        let sep = PredefinedMenuItem::separator;
        let recent = Submenu::new("Open &Recent", true);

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
        menu.append(&Submenu::with_items(
            "&File",
            true,
            &[
                &open,
                &open_url,
                &recent,
                &sep(),
                &reload,
                &sep(),
                &save,
                &save_transparent,
            ],
        )?)?;
        #[cfg(not(target_os = "macos"))]
        menu.append(&Submenu::with_items(
            "&File",
            true,
            &[
                &open,
                &open_url,
                &recent,
                &sep(),
                &reload,
                &sep(),
                &save,
                &save_transparent,
                &sep(),
                &item(
                    Command::Quit,
                    "E&xit",
                    Some(Accelerator::new(Modifiers::ALT, Code::F4)),
                ),
            ],
        )?)?;

        menu.append(&Submenu::with_items(
            "&Edit",
            true,
            &[&item(
                Command::CopyView,
                "&Copy View",
                Some(Accelerator::new(PRIMARY, Code::KeyC)),
            )],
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

        let bar = MenuBar { menu, recent };
        bar.set_recent(&[]);
        Ok(bar)
    }

    /// Lists `entries` (newest first) under File > Open Recent.
    pub fn set_recent(&self, entries: &[String]) {
        for _ in 0..self.recent.items().len() {
            let _ = self.recent.remove_at(0);
        }
        if entries.is_empty() {
            let _ = self
                .recent
                .append(&MenuItem::new("No recent files", false, None));
            return;
        }
        for (i, entry) in entries.iter().enumerate() {
            let (name, place) = crate::ui::recent_label(entry);
            let text = if place.is_empty() {
                name
            } else {
                format!("{name}  ({place})")
            };
            // "&" marks a mnemonic in menu text.
            let text = text.replace('&', "&&");
            let _ = self.recent.append(&MenuItem::with_id(
                format!("{RECENT_PREFIX}{i}"),
                text,
                true,
                None,
            ));
        }
        let _ = self.recent.append(&PredefinedMenuItem::separator());
        let _ = self.recent.append(&MenuItem::with_id(
            CLEAR_RECENT,
            "&Clear Recent",
            true,
            None,
        ));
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
}
