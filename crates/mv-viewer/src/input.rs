//! Mouse and keyboard in the 3D view: orbit, pan, zoom, click to select,
//! fly mode (WASD, the locked mouse looks around, wheel for speed), and
//! the keys that run commands. Shared by the desktop window (`app.rs`)
//! and the web version (`web.rs`), which handle the rest of the events.

use glam::Vec2;
use winit::event::{ElementState, MouseButton, MouseScrollDelta, WindowEvent};
use winit::keyboard::{Key, KeyCode, ModifiersState, NamedKey, PhysicalKey};
use winit::window::{CursorGrabMode, Window};

use crate::command::Command;
use crate::viewer::Viewer;

/// Locked mouse motion turns the view this much less than a drag of the
/// same distance: raw motion comes in finer steps than the pointer moves.
const LOCKED_LOOK_SCALE: f32 = 0.2;
/// In the browser, a single locked mouse motion longer than this (in
/// pixels) is a glitch, not a hand movement: browsers sometimes report a
/// jump (Chrome on Windows when it cannot give raw motion).
#[cfg(target_arch = "wasm32")]
const MOTION_GLITCH: f64 = 400.0;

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
    /// Where the left button went down in the view, until it is released:
    /// released close by, it is a click that selects.
    press: Option<Vec2>,
    pub modifiers: ModifiersState,
    /// Fly mode asked for the mouse lock.
    lock_wanted: bool,
    /// The mouse is locked: hidden, its motion turns the view, its buttons
    /// do nothing and the UI does not see it.
    locked: bool,
}

impl Input {
    /// The mouse is locked for flying.
    pub fn locked(&self) -> bool {
        self.locked
    }

    /// Locks the mouse while flying and frees it otherwise (call once a
    /// frame). Returns `true` when the lock changed, so the UI can forget
    /// where the pointer was. Where the platform cannot lock (or the
    /// browser refuses), dragging still looks around. In the browser, Esc
    /// frees the mouse by itself; that also ends fly mode.
    pub fn sync_mouse_lock(&mut self, window: &Window, viewer: &mut Viewer) -> bool {
        let want = viewer.settings.fly && viewer.scene.is_some();
        let changed = if want != self.lock_wanted {
            self.lock_wanted = want;
            self.drag = None;
            if want {
                // Locked where the platform can (Windows, macOS, Wayland,
                // the browser), else kept in the window (X11).
                // The browser hides the pointer while locked, and locks
                // later (or never, without a click or key first).
                #[cfg(target_arch = "wasm32")]
                request_pointer_lock(window);
                #[cfg(not(target_arch = "wasm32"))]
                {
                    let grabbed = window
                        .set_cursor_grab(CursorGrabMode::Locked)
                        .or_else(|_| window.set_cursor_grab(CursorGrabMode::Confined))
                        .is_ok();
                    window.set_cursor_visible(!grabbed);
                    self.locked = grabbed;
                }
            } else {
                let _ = window.set_cursor_grab(CursorGrabMode::None);
                window.set_cursor_visible(true);
                self.locked = false;
            }
            true
        } else {
            false
        };
        #[cfg(target_arch = "wasm32")]
        {
            let now = pointer_locked();
            if now != self.locked {
                self.locked = now;
                if !now && self.lock_wanted {
                    // Let go by the browser (Esc, another tab): stop flying.
                    viewer.set_fly(false);
                    self.lock_wanted = false;
                }
                viewer.mouse_locked = now;
                return true;
            }
        }
        viewer.mouse_locked = self.locked;
        changed
    }

    /// The browser locks the pointer only right after a key press or click:
    /// asks again on a click in the view while flying unlocked. Call it
    /// from the event, before `handle`.
    #[cfg(target_arch = "wasm32")]
    pub fn lock_on_click(&self, window: &Window, viewer: &Viewer, event: &WindowEvent) {
        if self.lock_wanted
            && !self.locked
            && viewer.settings.fly
            && let WindowEvent::MouseInput {
                state: ElementState::Pressed,
                button: MouseButton::Left,
                ..
            } = event
            && self.in_viewport(viewer)
        {
            request_pointer_lock(window);
        }
    }

    /// Raw mouse motion: turns the view while the mouse is locked.
    pub fn mouse_motion(&mut self, viewer: &mut Viewer, delta: (f64, f64)) -> Outcome {
        if !self.locked || !viewer.settings.fly {
            return Outcome::None;
        }
        #[cfg(target_arch = "wasm32")]
        if delta.0.hypot(delta.1) > MOTION_GLITCH {
            return Outcome::None;
        }
        viewer
            .camera_mut()
            .look(Vec2::new(delta.0 as f32, delta.1 as f32) * LOCKED_LOOK_SCALE);
        Outcome::Redraw
    }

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
        if self.locked {
            if is_pointer(event) {
                // A drag or click begun before the lock ends with it.
                self.drag = None;
                self.press = None;
            }
            match event {
                // The pointer is hidden and stays put: no orbit, pan or
                // clicks; the wheel still sets the speed.
                WindowEvent::CursorMoved { .. }
                | WindowEvent::MouseInput { .. }
                | WindowEvent::PinchGesture { .. } => return Outcome::None,
                WindowEvent::MouseWheel { delta, .. } => {
                    viewer.step_fly_speed(wheel_steps(delta));
                    return Outcome::Redraw;
                }
                _ => {}
            }
        }
        match event {
            WindowEvent::ModifiersChanged(m) => {
                self.modifiers = m.state();
                viewer.fly_keys.fast = self.modifiers.shift_key();
            }
            // Keys let go while the window was not focused are never seen.
            WindowEvent::Focused(false) => viewer.fly_keys = Default::default(),
            WindowEvent::CursorMoved { position, .. } => {
                let pos = Vec2::new(position.x as f32, position.y as f32);
                let delta = pos - self.cursor;
                self.cursor = pos;
                match self.drag {
                    Some(Drag::Orbit) if viewer.settings.fly => viewer.camera_mut().look(delta),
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
                let steps = wheel_steps(delta);
                // Flying, the wheel sets the speed.
                if viewer.settings.fly {
                    viewer.step_fly_speed(steps);
                    return Outcome::Redraw;
                }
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
            // Flying, WASD and Q / E (by position, whatever the layout)
            // move while held. A key let go always counts, so none sticks.
            WindowEvent::KeyboardInput { event, .. }
                if fly_key(&mut viewer.fly_keys, event.physical_key).is_some()
                    && ((viewer.settings.fly && !egui_keys && !self.ctrl())
                        || event.state == ElementState::Released) =>
            {
                let held = event.state == ElementState::Pressed;
                // Only fly mode starts a move; any mode ends one.
                if (viewer.settings.fly || !held)
                    && let Some(key) = fly_key(&mut viewer.fly_keys, event.physical_key)
                {
                    *key = held;
                }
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

    /// Ctrl, or Cmd on macOS, is down.
    fn ctrl(&self) -> bool {
        self.modifiers.control_key() || self.modifiers.super_key()
    }

    /// A key pressed in the view (not repeating).
    fn key(&self, viewer: &mut Viewer, key: Key<&str>) -> Outcome {
        let ctrl = self.ctrl();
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
            // Esc leaves fly mode first, then clears the selection.
            Key::Named(NamedKey::Escape) if viewer.settings.fly => Command::Fly,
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

/// The fly key at `key`, by position: WASD, Q down, E up.
fn fly_key(keys: &mut crate::viewer::FlyKeys, key: PhysicalKey) -> Option<&mut bool> {
    let PhysicalKey::Code(code) = key else {
        return None;
    };
    Some(match code {
        KeyCode::KeyW => &mut keys.forward,
        KeyCode::KeyS => &mut keys.back,
        KeyCode::KeyA => &mut keys.left,
        KeyCode::KeyD => &mut keys.right,
        KeyCode::KeyQ => &mut keys.down,
        KeyCode::KeyE => &mut keys.up,
        _ => return None,
    })
}

/// Wheel notches turned (positive: away from the user).
fn wheel_steps(delta: &MouseScrollDelta) -> f32 {
    match delta {
        MouseScrollDelta::LineDelta(_, y) => *y,
        MouseScrollDelta::PixelDelta(p) => p.y as f32 / 60.0,
    }
}

/// Mouse events, which the UI does not get while the mouse is locked.
pub fn is_pointer(event: &WindowEvent) -> bool {
    matches!(
        event,
        WindowEvent::CursorMoved { .. }
            | WindowEvent::CursorEntered { .. }
            | WindowEvent::CursorLeft { .. }
            | WindowEvent::MouseInput { .. }
            | WindowEvent::MouseWheel { .. }
            | WindowEvent::PinchGesture { .. }
    )
}

/// The page has the pointer locked (to the view's canvas).
#[cfg(target_arch = "wasm32")]
fn pointer_locked() -> bool {
    web_sys::window()
        .and_then(|w| w.document())
        .and_then(|d| d.pointer_lock_element())
        .is_some()
}

/// Asks the browser to lock the pointer to the view's canvas, with raw,
/// unaccelerated motion where it can (Chrome on Windows and Linux): that
/// also avoids the jumps Chrome's accelerated locked motion sometimes has.
/// Elsewhere the request is refused, and a plain lock is asked for.
#[cfg(target_arch = "wasm32")]
fn request_pointer_lock(window: &Window) {
    use wasm_bindgen::{JsCast, JsValue};
    use winit::platform::web::WindowExtWebSys;
    let Some(canvas) = window.canvas() else {
        return;
    };
    let canvas: web_sys::Element = canvas.clone().into();
    let options = js_sys::Object::new();
    let _ = js_sys::Reflect::set(&options, &"unadjustedMovement".into(), &JsValue::TRUE);
    let request = js_sys::Reflect::get(&canvas, &"requestPointerLock".into())
        .ok()
        .and_then(|f| f.dyn_into::<js_sys::Function>().ok());
    let Some(request) = request else {
        return;
    };
    match request.call1(&canvas, &options) {
        // Newer browsers answer with a promise, rejected without raw motion.
        Ok(answer) => {
            if let Ok(promise) = answer.dyn_into::<js_sys::Promise>() {
                wasm_bindgen_futures::spawn_local(async move {
                    if wasm_bindgen_futures::JsFuture::from(promise).await.is_err() {
                        canvas.request_pointer_lock();
                    }
                });
            }
        }
        Err(_) => canvas.request_pointer_lock(),
    }
}
