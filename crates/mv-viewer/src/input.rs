//! Mouse and keyboard in the 3D view: orbit, pan, zoom, click to select,
//! and the keys that run commands. Shared by the desktop window (`app.rs`)
//! and the web version (`web.rs`), which handle the rest of the events.

use glam::Vec2;
use web_time::{Duration, Instant};
use winit::event::{ElementState, MouseButton, MouseScrollDelta, WindowEvent};
use winit::keyboard::{Key, ModifiersState, NamedKey};

use crate::command::Command;
use crate::viewer::Viewer;

const DOUBLE_CLICK: Duration = Duration::from_millis(400);

#[derive(Clone, Copy, PartialEq, Eq)]
enum Drag {
    Orbit,
    Pan,
}

/// What an event asks of the window.
pub enum Outcome {
    /// Not an input event, or nothing to do.
    None,
    /// The view changed: draw it.
    Redraw,
    /// Run this command (a key was pressed).
    Command(Command),
}

#[derive(Default)]
pub struct Input {
    cursor: Vec2,
    drag: Option<Drag>,
    last_click: Option<(Instant, Vec2)>,
    /// Where the left button went down in the view, until it is released:
    /// released close by, it is a click that selects.
    press: Option<Vec2>,
    pub modifiers: ModifiersState,
}

impl Input {
    /// Handles `event` if it is mouse or keyboard input for the view.
    /// `egui_pointer` and `egui_keys`: egui wants the pointer or the
    /// keyboard (over a panel, typing in a field), so the view does not.
    pub fn handle(
        &mut self,
        viewer: &mut Viewer,
        event: &WindowEvent,
        egui_pointer: bool,
        egui_keys: bool,
    ) -> Outcome {
        match event {
            WindowEvent::ModifiersChanged(m) => self.modifiers = m.state(),
            WindowEvent::CursorMoved { position, .. } => {
                let pos = Vec2::new(position.x as f32, position.y as f32);
                let delta = pos - self.cursor;
                self.cursor = pos;
                match self.drag {
                    Some(Drag::Orbit) => viewer.camera_mut().orbit(delta),
                    Some(Drag::Pan) => {
                        let height = viewer.viewport[3];
                        viewer.camera_mut().pan(delta, height);
                    }
                    None => return Outcome::None,
                }
                return Outcome::Redraw;
            }
            WindowEvent::MouseInput {
                state: button_state,
                button,
                ..
            } => match button_state {
                ElementState::Pressed if !egui_pointer && self.in_viewport(viewer) => {
                    // Shift or Alt + left drag pans too, for trackpads and
                    // one-button mice.
                    let pan_mod = self.modifiers.shift_key() || self.modifiers.alt_key();
                    self.drag = match button {
                        MouseButton::Left if pan_mod => Some(Drag::Pan),
                        MouseButton::Left => Some(Drag::Orbit),
                        MouseButton::Right | MouseButton::Middle => Some(Drag::Pan),
                        _ => None,
                    };
                    if *button == MouseButton::Left {
                        self.press = (!pan_mod).then_some(self.cursor);
                        let now = Instant::now();
                        let double = self.last_click.is_some_and(|(t, p)| {
                            now - t < DOUBLE_CLICK && p.distance(self.cursor) < 6.0
                        });
                        self.last_click = (!double).then_some((now, self.cursor));
                        if double {
                            viewer.frame_model();
                            return Outcome::Redraw;
                        }
                    }
                }
                ElementState::Released => {
                    self.drag = None;
                    // A click (not a drag) on the model selects what is under it.
                    if *button == MouseButton::Left
                        && let Some(at) = self.press.take()
                        && at.distance(self.cursor) < 4.0
                    {
                        let ndc = self.cursor_ndc(viewer);
                        viewer.click(ndc);
                        return Outcome::Redraw;
                    }
                }
                _ => {}
            },
            WindowEvent::MouseWheel { delta, .. } if !egui_pointer && self.in_viewport(viewer) => {
                let steps = match delta {
                    MouseScrollDelta::LineDelta(_, y) => *y,
                    MouseScrollDelta::PixelDelta(p) => p.y as f32 / 60.0,
                };
                let ndc = self.cursor_ndc(viewer);
                let aspect = viewer.aspect();
                viewer.camera_mut().zoom(steps, ndc, aspect);
                return Outcome::Redraw;
            }
            // Trackpad pinch (macOS): `delta` is the relative change in
            // magnification, positive when spreading the fingers.
            WindowEvent::PinchGesture { delta, .. }
                if !egui_pointer && self.in_viewport(viewer) =>
            {
                let steps = (1.0 + *delta as f32).max(0.1).ln() / -crate::camera::ZOOM_STEP.ln();
                let ndc = self.cursor_ndc(viewer);
                let aspect = viewer.aspect();
                viewer.camera_mut().zoom(steps, ndc, aspect);
                return Outcome::Redraw;
            }
            // Frame and material stepping repeat while the key is held.
            WindowEvent::KeyboardInput { event, .. }
                if event.state == ElementState::Pressed
                    && !egui_keys
                    && matches!(
                        event.logical_key,
                        Key::Named(
                            NamedKey::ArrowLeft
                                | NamedKey::ArrowRight
                                | NamedKey::ArrowUp
                                | NamedKey::ArrowDown
                        )
                    ) =>
            {
                return Outcome::Command(match event.logical_key {
                    Key::Named(NamedKey::ArrowLeft) => Command::PrevFrame,
                    Key::Named(NamedKey::ArrowRight) => Command::NextFrame,
                    Key::Named(NamedKey::ArrowUp) => Command::PrevMaterial,
                    _ => Command::NextMaterial,
                });
            }
            WindowEvent::KeyboardInput { event, .. }
                if event.state == ElementState::Pressed && !egui_keys && !event.repeat =>
            {
                return self.key(viewer, event.logical_key.as_ref());
            }
            _ => {}
        }
        Outcome::None
    }

    /// A key pressed in the view (not repeating).
    fn key(&self, viewer: &mut Viewer, key: Key<&str>) -> Outcome {
        let ctrl = self.modifiers.control_key() || self.modifiers.super_key();
        let command = match key {
            // On macOS the menu's Cmd+O and Cmd+C do these.
            Key::Character("o") | Key::Character("O") if ctrl && !cfg!(target_os = "macos") => {
                Command::Open
            }
            Key::Character("c") | Key::Character("C") if ctrl && !cfg!(target_os = "macos") => {
                Command::CopyView
            }
            Key::Character("l") | Key::Character("L") if ctrl && !cfg!(target_os = "macos") => {
                Command::OpenUrl
            }
            Key::Character("s") | Key::Character("S") if ctrl && !cfg!(target_os = "macos") => {
                if self.modifiers.shift_key() {
                    Command::SaveViewTransparent
                } else {
                    Command::SaveView
                }
            }
            // Linux desktops quit with Ctrl+Q (Windows: Alt+F4, macOS: the
            // menu's Cmd+Q).
            Key::Character("q") | Key::Character("Q") if ctrl && cfg!(target_os = "linux") => {
                Command::Quit
            }
            Key::Character(c) if !ctrl => match Command::from_key(&c.to_ascii_lowercase()) {
                Some(command) => command,
                None => return Outcome::None,
            },
            Key::Named(NamedKey::Home) => Command::Reset,
            // On macOS the menu's F5 does this.
            Key::Named(NamedKey::F5) if !cfg!(target_os = "macos") => Command::Reload,
            Key::Named(NamedKey::Escape) => {
                return if viewer.clear_selection() {
                    Outcome::Redraw
                } else {
                    Outcome::None
                };
            }
            Key::Named(NamedKey::Space) if viewer.anim.current.is_some() => {
                viewer.anim.playing = !viewer.anim.playing;
                return Outcome::Redraw;
            }
            _ => return Outcome::None,
        };
        Outcome::Command(command)
    }

    fn in_viewport(&self, viewer: &Viewer) -> bool {
        let [x, y, w, h] = viewer.viewport;
        let c = self.cursor;
        c.x >= x && c.y >= y && c.x < x + w && c.y < y + h
    }

    /// Cursor position in the 3D viewport, −1..1 with y up.
    fn cursor_ndc(&self, viewer: &Viewer) -> Vec2 {
        let [x, y, w, h] = viewer.viewport;
        Vec2::new(
            (self.cursor.x - x) / w.max(1.0) * 2.0 - 1.0,
            1.0 - (self.cursor.y - y) / h.max(1.0) * 2.0,
        )
    }
}
