//! What the keyboard shortcuts and the menu bar do. Both go through
//! `App::run_command`, so a shortcut and its menu item cannot drift apart.

use crate::renderer::Shading;

/// Menu item IDs of the recent entries ("recent-0", …) and of Clear Recent.
#[cfg(not(target_arch = "wasm32"))]
pub const RECENT_PREFIX: &str = "recent-";
#[cfg(not(target_arch = "wasm32"))]
pub const CLEAR_RECENT: &str = "recent-clear";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Command {
    Open,
    /// Open a model from a link (Ctrl/Cmd+L).
    OpenUrl,
    /// Load the open model again (F5).
    Reload,
    Quit,
    /// Put an image of the 3D view on the clipboard (Ctrl/Cmd+C).
    CopyView,
    /// Save an image of the 3D view to a PNG file (Ctrl/Cmd+S), or one
    /// with a transparent background (Ctrl/Cmd+Shift+S).
    SaveView,
    SaveViewTransparent,
    Frame,
    Reset,
    Shading(Shading),
    Lighting,
    Shadows,
    Wireframe,
    Grid,
    Gizmo,
    /// The materials list over the view (M).
    Materials,
    /// The textures list over the view (T).
    Textures,
    /// Select the previous / next row of the shown list (Up / Down).
    PrevMaterial,
    NextMaterial,
    /// Each draw call in its own colour (D).
    DrawCalls,
    /// The skeleton overlay of skinned models (B).
    Skeleton,
    /// View from the file's next camera (C).
    NextCamera,
    Vsync,
    /// Step a paused animation back / forward one frame (Left / Right).
    PrevFrame,
    NextFrame,
    CheckForUpdates,
    ReleaseNotes,
}

pub const ALL: [Command; 30] = [
    Command::Open,
    Command::OpenUrl,
    Command::Reload,
    Command::Quit,
    Command::CopyView,
    Command::SaveView,
    Command::SaveViewTransparent,
    Command::Frame,
    Command::Reset,
    Command::Shading(Shading::Shaded),
    Command::Shading(Shading::BaseColor),
    Command::Shading(Shading::Normals),
    Command::Shading(Shading::UvChecker),
    Command::Lighting,
    Command::Shadows,
    Command::Wireframe,
    Command::Grid,
    Command::Gizmo,
    Command::Materials,
    Command::Textures,
    Command::PrevMaterial,
    Command::NextMaterial,
    Command::DrawCalls,
    Command::Skeleton,
    Command::NextCamera,
    Command::Vsync,
    Command::PrevFrame,
    Command::NextFrame,
    Command::CheckForUpdates,
    Command::ReleaseNotes,
];

impl Command {
    /// The menu item ID.
    pub fn id(self) -> &'static str {
        match self {
            Command::Open => "open",
            Command::OpenUrl => "open-url",
            Command::Reload => "reload",
            Command::CopyView => "copy-view",
            Command::SaveView => "save-view",
            Command::SaveViewTransparent => "save-view-transparent",
            Command::Quit => "quit",
            Command::Frame => "frame",
            Command::Reset => "reset",
            Command::Shading(Shading::Shaded) => "shading-shaded",
            Command::Shading(Shading::BaseColor) => "shading-base-colour",
            Command::Shading(Shading::Normals) => "shading-normals",
            Command::Shading(Shading::UvChecker) => "shading-uv-checker",
            Command::Lighting => "lighting",
            Command::Shadows => "shadows",
            Command::Wireframe => "wireframe",
            Command::Grid => "grid",
            Command::Gizmo => "gizmo",
            Command::Materials => "materials",
            Command::Textures => "textures",
            Command::PrevMaterial => "previous-material",
            Command::NextMaterial => "next-material",
            Command::DrawCalls => "draw-calls",
            Command::Skeleton => "skeleton",
            Command::NextCamera => "next-camera",
            Command::Vsync => "vsync",
            Command::PrevFrame => "previous-frame",
            Command::NextFrame => "next-frame",
            Command::CheckForUpdates => "check-for-updates",
            Command::ReleaseNotes => "release-notes",
        }
    }

    #[cfg_attr(not(any(windows, target_os = "macos")), allow(dead_code))]
    pub fn from_id(id: &str) -> Option<Command> {
        ALL.into_iter().find(|c| c.id() == id)
    }

    /// The command for a key pressed without Ctrl/Cmd (lower case).
    pub fn from_key(key: &str) -> Option<Command> {
        Some(match key {
            "f" => Command::Frame,
            "r" => Command::Reset,
            "w" => Command::Wireframe,
            "g" => Command::Grid,
            "l" => Command::Lighting,
            "s" => Command::Shadows,
            "a" => Command::Gizmo,
            "b" => Command::Skeleton,
            "m" => Command::Materials,
            "t" => Command::Textures,
            "d" => Command::DrawCalls,
            "v" => Command::Vsync,
            "1" => Command::Shading(Shading::Shaded),
            "2" => Command::Shading(Shading::BaseColor),
            "3" => Command::Shading(Shading::Normals),
            "4" => Command::Shading(Shading::UvChecker),
            "c" => Command::NextCamera,
            _ => return None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_are_unique_and_round_trip() {
        for c in ALL {
            assert_eq!(Command::from_id(c.id()), Some(c));
            assert_eq!(ALL.iter().filter(|o| o.id() == c.id()).count(), 1);
        }
        assert_eq!(Command::from_id("nope"), None);
    }

    #[test]
    fn keys() {
        assert_eq!(Command::from_key("w"), Some(Command::Wireframe));
        assert_eq!(
            Command::from_key("3"),
            Some(Command::Shading(Shading::Normals))
        );
        assert_eq!(Command::from_key("x"), None);
    }
}
