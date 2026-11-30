//! The window: winit event handling, egui input, camera controls, loading.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use glam::Vec2;
use winit::application::ApplicationHandler;
use winit::event::{ElementState, MouseButton, MouseScrollDelta, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy};
use winit::keyboard::{Key, ModifiersState, NamedKey};
use winit::window::{Window, WindowId};

use crate::command::Command;
use crate::gpu::{self, Gpu};
use crate::integration;
use crate::prefs::Placement;
use crate::prepare::{self, Prepared};
use crate::remote::model_name;
use crate::renderer::{DebugView, Settings};
use crate::ui::UiAction;
use crate::viewer::Viewer;

const APP_NAME: &str = "Model Viewer";
const DOUBLE_CLICK: Duration = Duration::from_millis(400);

pub enum UserEvent {
    /// A file or link to open (from Finder on macOS, dropped on Windows).
    #[cfg_attr(not(any(windows, target_os = "macos")), allow(dead_code))]
    Open(PathBuf),
    Loaded(PathBuf, Result<Box<Prepared>, String>),
    /// The open model loaded again (F5, or its file changed).
    Reloaded(PathBuf, Result<Box<Prepared>, String>),
    /// The watched model file changed on disk.
    FileChanged(PathBuf),
    /// An environment image was loaded and prepared (or failed); `None`
    /// path: the built-in studio.
    EnvironmentReady(Option<PathBuf>, Result<Box<crate::env::Prepared>, String>),
    /// How a model's download is going: bytes so far and the total if
    /// known; `None` once it is downloaded and loading.
    Downloading(PathBuf, Option<(u64, Option<u64>)>),
    /// An integration step that ran off the UI thread finished with this
    /// message: the Windows administrator step (thumbnails on/off) or the
    /// macOS default-app change.
    IntegrationDone(String),
    /// The updater's status changed.
    UpdateChanged,
    /// A menu bar item was chosen (its [`Command`] ID).
    #[cfg_attr(not(any(windows, target_os = "macos")), allow(dead_code))]
    Menu(String),
}

pub fn run(initial: Option<PathBuf>) -> Result<(), String> {
    let event_loop = EventLoop::<UserEvent>::with_user_event()
        .build()
        .map_err(|e| e.to_string())?;
    event_loop.set_control_flow(ControlFlow::Wait);
    #[cfg(target_os = "macos")]
    crate::macos::install_open_handler(event_loop.create_proxy());
    #[cfg(any(windows, target_os = "macos"))]
    {
        let proxy = std::sync::Mutex::new(event_loop.create_proxy());
        muda::MenuEvent::set_event_handler(Some(Arc::new(move |e: muda::MenuEvent| {
            let proxy = proxy.lock().unwrap_or_else(|e| e.into_inner());
            let _ = proxy.send_event(UserEvent::Menu(e.id.0));
        })));
    }
    let notify = std::sync::Mutex::new(event_loop.create_proxy());
    let updater = crate::update::Updater::new(move || {
        let proxy = notify.lock().unwrap_or_else(|e| e.into_inner());
        let _ = proxy.send_event(UserEvent::UpdateChanged);
    });
    let changed = std::sync::Mutex::new(event_loop.create_proxy());
    let watcher = crate::watch::Watcher::new(move |path| {
        let proxy = changed.lock().unwrap_or_else(|e| e.into_inner());
        let _ = proxy.send_event(UserEvent::FileChanged(path));
    });
    let mut app = App {
        proxy: event_loop.create_proxy(),
        watcher,
        reloading: false,
        initial,
        state: None,
        fatal: None,
        updater,
        current: None,
        #[cfg(any(windows, target_os = "macos"))]
        menu: None,
    };
    event_loop.run_app(&mut app).map_err(|e| e.to_string())?;
    match app.fatal {
        Some(e) => Err(e),
        None => Ok(()),
    }
}

struct App {
    proxy: EventLoopProxy<UserEvent>,
    initial: Option<PathBuf>,
    state: Option<State>,
    fatal: Option<String>,
    updater: crate::update::Updater,
    /// The model shown, to reopen after an update restart.
    current: Option<PathBuf>,
    /// Watches the shown model's file (not links) for changes.
    watcher: crate::watch::Watcher,
    /// A reload is running.
    reloading: bool,
    #[cfg(any(windows, target_os = "macos"))]
    menu: Option<crate::menu::MenuBar>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Drag {
    Orbit,
    Pan,
}

struct State {
    window: Arc<Window>,
    surface: wgpu::Surface<'static>,
    config: wgpu::SurfaceConfiguration,
    gpu: Gpu,
    viewer: Viewer,
    egui_state: egui_winit::State,
    cursor: Vec2,
    drag: Option<Drag>,
    last_click: Option<(Instant, Vec2)>,
    /// Where the left button went down in the view, until it is released:
    /// released close by, it is a click that selects.
    press: Option<Vec2>,
    modifiers: ModifiersState,
    /// The window is fully hidden (macOS); drawing pauses until it shows.
    occluded: bool,
    /// Where the window is when not maximized, and whether it is; see
    /// [`State::track_placement`].
    placement: Placement,
    /// Position and size seen on the last frame, not yet taken.
    seen: Option<(i32, i32, u32, u32)>,
    saved_view: Debounced<Settings>,
    saved_placement: Debounced<Placement>,
}

/// How long a setting must stay unchanged before it is saved, so dragging
/// the background colour or the window does not write the file every frame.
const SAVE_AFTER: Duration = Duration::from_millis(500);

/// The last saved copy of a setting, and since when it has differed (with
/// the value then).
struct Debounced<T> {
    saved: T,
    pending: Option<(Instant, T)>,
}

impl<T: Copy + PartialEq> Debounced<T> {
    fn new(saved: T) -> Self {
        Self {
            saved,
            pending: None,
        }
    }

    /// Whether to save `current` now: it differs from the saved copy and has
    /// not changed for `wait` (`Duration::ZERO`: whenever it differs).
    fn due(&mut self, current: T, wait: Duration) -> bool {
        if current == self.saved {
            self.pending = None;
            return false;
        }
        let since = match self.pending {
            Some((t, pending)) if pending == current => t,
            _ => Instant::now(),
        };
        if since.elapsed() >= wait {
            self.saved = current;
            self.pending = None;
            true
        } else {
            self.pending = Some((since, current));
            false
        }
    }
}

impl ApplicationHandler<UserEvent> for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.state.is_some() {
            return;
        }
        match State::new(event_loop) {
            Ok(state) => {
                #[cfg(any(windows, target_os = "macos"))]
                match crate::menu::MenuBar::new() {
                    Ok(menu) => {
                        menu.attach(&state.window);
                        self.menu = Some(menu);
                    }
                    Err(e) => eprintln!("ModelViewer: cannot build the menu bar: {e}"),
                }
                state.show();
                // Links dragged from a browser, as well as files.
                #[cfg(windows)]
                {
                    use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
                    if let Ok(handle) = state.window.window_handle()
                        && let RawWindowHandle::Win32(w) = handle.as_raw()
                    {
                        let proxy = self.proxy.clone();
                        crate::drop_win::install(w.hwnd.get(), move |path| {
                            let _ = proxy.send_event(UserEvent::Open(path));
                        });
                    }
                }
                self.state = Some(state);
                self.set_recent(crate::prefs::load_recent());
                // The saved environment image, else the studio.
                self.load_environment(crate::prefs::load_environment());
                self.refresh_updates();
                self.updater.start();
                if let Some(path) = self.initial.take() {
                    self.open(path);
                }
            }
            Err(e) => {
                self.fatal = Some(e);
                event_loop.exit();
            }
        }
    }

    fn exiting(&mut self, _: &ActiveEventLoop) {
        if let Some(state) = &mut self.state {
            state.save_prefs(Duration::ZERO);
        }
    }

    fn user_event(&mut self, event_loop: &ActiveEventLoop, event: UserEvent) {
        if let UserEvent::Menu(id) = &event {
            if id == crate::command::CLEAR_RECENT {
                crate::prefs::clear_recent();
                self.set_recent(Vec::new());
                return;
            }
            if let Some(i) = id
                .strip_prefix(crate::command::RECENT_PREFIX)
                .and_then(|i| i.parse().ok())
            {
                self.open_recent(i);
                return;
            }
            if let Some(command) = Command::from_id(id) {
                self.run_command(command, event_loop);
            }
            return;
        }
        if let UserEvent::Open(path) = event {
            // Finder's documents may arrive before the window exists.
            match self.state {
                Some(_) => self.open(path),
                None => self.initial = Some(path),
            }
            return;
        }
        let Some(state) = &mut self.state else { return };
        match event {
            UserEvent::Open(_) | UserEvent::Menu(_) => unreachable!("handled above"),
            UserEvent::Loaded(path, result) => {
                // Ignore results for a file the user has since replaced.
                let current = state.viewer.loading.as_deref() == Some(&model_name(&path));
                if !current {
                    return;
                }
                // One line per load on stderr: useful from a terminal, and
                // CI checks it to see that a Finder "open" reached the app.
                match &result {
                    Ok(_) => eprintln!("ModelViewer: opened {}", path.display()),
                    Err(e) => eprintln!("ModelViewer: cannot open {}: {e}", path.display()),
                }
                match result {
                    Ok(prepared) => {
                        self.current = Some(path.clone());
                        let local = crate::remote::as_url(&path).is_none();
                        self.watcher.watch(local.then_some(path.as_path()));
                        let Gpu { device, queue, .. } = &state.gpu;
                        state.viewer.set_model(device, queue, *prepared, false);
                        state
                            .window
                            .set_title(&format!("{} — {APP_NAME}", model_name(&path)));
                    }
                    Err(e) => {
                        state.viewer.loading = None;
                        state.viewer.download = None;
                        state.viewer.error = Some(format!("{}: {e}", model_name(&path)));
                    }
                }
                state.window.request_redraw();
                if self.current.as_ref() == Some(&path) {
                    let recent = crate::prefs::add_recent(&path.to_string_lossy());
                    self.set_recent(recent);
                }
            }
            UserEvent::Reloaded(path, result) => {
                self.reloading = false;
                // A different model was opened meanwhile.
                if self.current.as_ref() != Some(&path) || state.viewer.loading.is_some() {
                    return;
                }
                let text = match result {
                    Ok(prepared) => {
                        eprintln!("ModelViewer: reloaded {}", path.display());
                        let Gpu { device, queue, .. } = &state.gpu;
                        state.viewer.set_model(device, queue, *prepared, true);
                        format!("Reloaded {}", model_name(&path))
                    }
                    Err(e) => format!("Cannot reload {}: {e}", model_name(&path)),
                };
                state.viewer.notice = Some((text, Instant::now()));
                state.window.request_redraw();
            }
            UserEvent::EnvironmentReady(path, result) => {
                state.viewer.environment_loading = false;
                match result {
                    Ok(env) => {
                        let Gpu { device, queue, .. } = &state.gpu;
                        state.viewer.renderer.set_environment(device, queue, &env);
                        state.viewer.environment = path.as_deref().map(|p| {
                            p.file_name().map_or_else(
                                || p.display().to_string(),
                                |n| n.to_string_lossy().into_owned(),
                            )
                        });
                        crate::prefs::save_environment(path.as_deref());
                    }
                    Err(e) => {
                        let name = path
                            .as_deref()
                            .map_or_else(String::new, |p| p.display().to_string());
                        state.viewer.notice = Some((
                            format!("Cannot load the environment {name}: {e}"),
                            Instant::now(),
                        ));
                        // Nothing prepared yet (a saved image that went
                        // missing): fall back to the studio.
                        if path.is_some() && state.viewer.environment.is_none() {
                            state.window.request_redraw();
                            return self.load_environment(None);
                        }
                    }
                }
                state.window.request_redraw();
            }
            UserEvent::FileChanged(path) => {
                if state.viewer.settings.auto_reload && self.current.as_ref() == Some(&path) {
                    self.reload();
                }
            }
            UserEvent::Downloading(path, progress) => {
                if state.viewer.loading.as_deref() == Some(&model_name(&path)) {
                    state.viewer.download = progress;
                    state.window.request_redraw();
                }
            }
            UserEvent::UpdateChanged => self.refresh_updates(),
            UserEvent::IntegrationDone(message) => {
                state.viewer.integration = integration::with_message(Some(message));
                state.window.request_redraw();
            }
        }
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _: WindowId, event: WindowEvent) {
        let Some(state) = &mut self.state else { return };
        let response = state.egui_state.on_window_event(&state.window, &event);
        // The window redraws every frame anyway (see `State::redraw`); this
        // restarts drawing after it was paused (minimized or hidden).
        if response.repaint && !matches!(event, WindowEvent::RedrawRequested) {
            state.window.request_redraw();
        }
        let egui_pointer = state.viewer.egui_ctx.egui_wants_pointer_input();
        let egui_keys = state.viewer.egui_ctx.egui_wants_keyboard_input();

        match event {
            WindowEvent::CloseRequested => event_loop.exit(),
            WindowEvent::Resized(size) => {
                state.config.width = size.width.max(1);
                state.config.height = size.height.max(1);
                state.surface.configure(&state.gpu.device, &state.config);
                state.window.request_redraw();
            }
            WindowEvent::RedrawRequested => {
                let actions = state.redraw();
                for a in actions {
                    match a {
                        UiAction::Register | UiAction::Unregister | UiAction::DefaultApps => {
                            if let Some(state) = &mut self.state {
                                state.viewer.integration = integration::handle(a);
                                state.window.request_redraw();
                            }
                        }
                        UiAction::EnableThumbnails | UiAction::DisableThumbnails => {
                            self.run_elevated(a);
                        }
                        UiAction::MakeDefault => self.make_default(),
                        UiAction::CheckForUpdates => self.updater.check(),
                        UiAction::InstallUpdate => self.updater.install(),
                        UiAction::SkipUpdate => {
                            self.updater.skip();
                            self.refresh_updates();
                        }
                        UiAction::SetAutoCheck(on) => {
                            self.updater.set_auto_check(on);
                            self.refresh_updates();
                        }
                        UiAction::OpenReleasePage => {
                            if let crate::update::Status::Available(r) = self.updater.status() {
                                crate::update::open_url(&r.page_url);
                            }
                        }
                        UiAction::RestartForUpdate => self.restart_for_update(event_loop),
                        UiAction::OpenRecent(i) => self.open_recent(i),
                        UiAction::Command(command) => self.run_command(command, event_loop),
                        UiAction::ClearRecent => {
                            crate::prefs::clear_recent();
                            self.set_recent(Vec::new());
                        }
                        UiAction::LoadEnvironment => {
                            if let Some(path) = rfd::FileDialog::new()
                                .set_title("Load environment")
                                .add_filter("Radiance HDR image", &["hdr"])
                                .pick_file()
                            {
                                if let Some(state) = &mut self.state {
                                    state.viewer.settings.environment = true;
                                }
                                self.load_environment(Some(path));
                            }
                        }
                        UiAction::StudioEnvironment => self.load_environment(None),
                        UiAction::OpenUrl => {
                            if let Some(state) = &self.state {
                                let url = state.viewer.url_prompt.text.trim().to_string();
                                self.open(PathBuf::from(url));
                            }
                        }
                        _ => {}
                    }
                }
            }
            WindowEvent::Occluded(hidden) => {
                state.occluded = hidden;
                if !hidden {
                    state.window.request_redraw();
                }
            }
            WindowEvent::DroppedFile(path) => self.open(path),
            WindowEvent::ModifiersChanged(m) => state.modifiers = m.state(),
            WindowEvent::CursorMoved { position, .. } => {
                let pos = Vec2::new(position.x as f32, position.y as f32);
                let delta = pos - state.cursor;
                state.cursor = pos;
                match state.drag {
                    Some(Drag::Orbit) => state.viewer.camera_mut().orbit(delta),
                    Some(Drag::Pan) => {
                        let height = state.viewer.viewport[3];
                        state.viewer.camera_mut().pan(delta, height);
                    }
                    None => return,
                }
                state.window.request_redraw();
            }
            WindowEvent::MouseInput {
                state: button_state,
                button,
                ..
            } => match button_state {
                ElementState::Pressed if !egui_pointer && state.in_viewport() => {
                    // Shift or Alt + left drag pans too, for trackpads and
                    // one-button mice.
                    let pan_mod = state.modifiers.shift_key() || state.modifiers.alt_key();
                    state.drag = match button {
                        MouseButton::Left if pan_mod => Some(Drag::Pan),
                        MouseButton::Left => Some(Drag::Orbit),
                        MouseButton::Right | MouseButton::Middle => Some(Drag::Pan),
                        _ => None,
                    };
                    if button == MouseButton::Left {
                        state.press = (!pan_mod).then_some(state.cursor);
                        let now = Instant::now();
                        let double = state.last_click.is_some_and(|(t, p)| {
                            now - t < DOUBLE_CLICK && p.distance(state.cursor) < 6.0
                        });
                        state.last_click = (!double).then_some((now, state.cursor));
                        if double {
                            state.viewer.frame_model();
                            state.window.request_redraw();
                        }
                    }
                }
                ElementState::Released => {
                    state.drag = None;
                    // A click (not a drag) on the model selects what is under it.
                    if button == MouseButton::Left
                        && let Some(at) = state.press.take()
                        && at.distance(state.cursor) < 4.0
                    {
                        let ndc = state.cursor_ndc();
                        state.viewer.click(ndc);
                        state.window.request_redraw();
                    }
                }
                _ => {}
            },
            WindowEvent::MouseWheel { delta, .. } if !egui_pointer && state.in_viewport() => {
                let steps = match delta {
                    MouseScrollDelta::LineDelta(_, y) => y,
                    MouseScrollDelta::PixelDelta(p) => p.y as f32 / 60.0,
                };
                let ndc = state.cursor_ndc();
                let aspect = state.viewer.aspect();
                state.viewer.camera_mut().zoom(steps, ndc, aspect);
                state.window.request_redraw();
            }
            // Trackpad pinch (macOS): `delta` is the relative change in
            // magnification, positive when spreading the fingers.
            WindowEvent::PinchGesture { delta, .. } if !egui_pointer && state.in_viewport() => {
                let steps = (1.0 + delta as f32).max(0.1).ln() / -crate::camera::ZOOM_STEP.ln();
                let ndc = state.cursor_ndc();
                let aspect = state.viewer.aspect();
                state.viewer.camera_mut().zoom(steps, ndc, aspect);
                state.window.request_redraw();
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
                let command = match event.logical_key {
                    Key::Named(NamedKey::ArrowLeft) => Command::PrevFrame,
                    Key::Named(NamedKey::ArrowRight) => Command::NextFrame,
                    Key::Named(NamedKey::ArrowUp) => Command::PrevMaterial,
                    _ => Command::NextMaterial,
                };
                self.run_command(command, event_loop);
            }
            WindowEvent::KeyboardInput { event, .. }
                if event.state == ElementState::Pressed && !egui_keys && !event.repeat =>
            {
                let ctrl = state.modifiers.control_key() || state.modifiers.super_key();
                let command = match event.logical_key.as_ref() {
                    // On macOS the menu's Cmd+O and Cmd+C do these.
                    Key::Character("o") | Key::Character("O")
                        if ctrl && !cfg!(target_os = "macos") =>
                    {
                        Command::Open
                    }
                    Key::Character("c") | Key::Character("C")
                        if ctrl && !cfg!(target_os = "macos") =>
                    {
                        Command::CopyView
                    }
                    Key::Character("l") | Key::Character("L")
                        if ctrl && !cfg!(target_os = "macos") =>
                    {
                        Command::OpenUrl
                    }
                    Key::Character("s") | Key::Character("S")
                        if ctrl && !cfg!(target_os = "macos") =>
                    {
                        if state.modifiers.shift_key() {
                            Command::SaveViewTransparent
                        } else {
                            Command::SaveView
                        }
                    }
                    // Linux desktops quit with Ctrl+Q (Windows: Alt+F4,
                    // macOS: the menu's Cmd+Q).
                    Key::Character("q") | Key::Character("Q")
                        if ctrl && cfg!(target_os = "linux") =>
                    {
                        Command::Quit
                    }
                    Key::Character(c) if !ctrl => {
                        match Command::from_key(&c.to_ascii_lowercase()) {
                            Some(command) => command,
                            None => return,
                        }
                    }
                    Key::Named(NamedKey::Home) => Command::Reset,
                    // On macOS the menu's F5 does this.
                    Key::Named(NamedKey::F5) if !cfg!(target_os = "macos") => Command::Reload,
                    Key::Named(NamedKey::Escape) => {
                        if state.viewer.clear_selection() {
                            state.window.request_redraw();
                        }
                        return;
                    }
                    Key::Named(NamedKey::Space) if state.viewer.anim.current.is_some() => {
                        state.viewer.anim.playing = !state.viewer.anim.playing;
                        state.window.request_redraw();
                        return;
                    }
                    _ => return,
                };
                self.run_command(command, event_loop);
            }
            _ => {}
        }
    }
}

impl App {
    /// Does what a shortcut or menu item asks.
    fn run_command(&mut self, command: Command, event_loop: &ActiveEventLoop) {
        match command {
            Command::Open => return self.pick_file(),
            Command::OpenUrl => {
                if let Some(state) = &mut self.state {
                    state.viewer.url_prompt.show(crate::clipboard::text());
                    state.window.request_redraw();
                }
                return;
            }
            Command::CopyView => return self.copy_view(),
            Command::SaveView => return self.save_view(false),
            Command::SaveViewTransparent => return self.save_view(true),
            Command::Reload => return self.reload(),
            Command::Quit => return event_loop.exit(),
            Command::ReleaseNotes => {
                let url = format!("https://github.com/{}/releases", crate::update::repo());
                return crate::update::open_url(&url);
            }
            // Check, and show the result in the updates dialog.
            Command::CheckForUpdates => {
                self.updater.check();
                if let Some(state) = &mut self.state {
                    state.viewer.show_updates = true;
                }
            }
            _ => {}
        }
        let Some(state) = &mut self.state else { return };
        let v = &mut state.viewer;
        match command {
            Command::Frame => v.frame_model(),
            Command::Reset => v.reset_view(),
            Command::Shading(mode) => v.settings.shading = mode,
            Command::Lighting => v.settings.lighting ^= true,
            Command::Shadows => v.settings.shadows ^= true,
            Command::Wireframe => v.settings.wireframe ^= true,
            Command::Grid => v.settings.grid ^= true,
            Command::Gizmo => v.settings.gizmo ^= true,
            Command::Materials => v.toggle_debug(DebugView::Materials),
            Command::Textures => v.toggle_debug(DebugView::Textures),
            Command::PrevMaterial => v.step_list(-1),
            Command::NextMaterial => v.step_list(1),
            Command::DrawCalls => v.toggle_debug(DebugView::DrawCalls),
            // Off, bones, bones and names; never off for an animation-only
            // file.
            Command::Skeleton => {
                let forced = v.bones_forced();
                v.settings.skeleton = v.settings.skeleton.shown(forced).next(!forced);
            }
            Command::NextCamera => v.next_camera(),
            Command::Vsync => v.settings.vsync ^= true,
            Command::PrevFrame => v.left_right(-1),
            Command::NextFrame => v.left_right(1),
            _ => {}
        }
        state.window.request_redraw();
    }

    /// Puts an image of the 3D view on the clipboard and says so over the
    /// view.
    fn copy_view(&mut self) {
        let Some(state) = &mut self.state else { return };
        if state.viewer.scene.is_none() {
            return;
        }
        let Gpu { device, queue, .. } = &state.gpu;
        let result = state
            .viewer
            .capture_view(device, queue, false)
            .and_then(|(w, h, rgba)| crate::clipboard::copy_image(w, h, rgba).map(|()| (w, h)));
        let text = match result {
            Ok((w, h)) => {
                state.viewer.flash = Some(Instant::now());
                format!("Copied the view to the clipboard ({w} × {h})")
            }
            Err(e) => format!("Cannot copy the view: {e}"),
        };
        state.viewer.notice = Some((text, Instant::now()));
        state.window.request_redraw();
    }

    /// Writes an image of the 3D view to a PNG file the user picks, with
    /// the background or (`transparent`) without it.
    fn save_view(&mut self, transparent: bool) {
        let Some(state) = &mut self.state else { return };
        if state.viewer.scene.is_none() {
            return;
        }
        let stem = self
            .current
            .as_deref()
            .map(model_name)
            .and_then(|n| {
                std::path::Path::new(&n)
                    .file_stem()
                    .map(|s| s.to_string_lossy().into_owned())
            })
            .unwrap_or_else(|| "view".to_string());
        let Some(path) = rfd::FileDialog::new()
            .set_title(if transparent {
                "Save view (transparent background)"
            } else {
                "Save view"
            })
            .set_file_name(format!("{stem}.png"))
            .add_filter("PNG image", &["png"])
            .save_file()
        else {
            return;
        };
        let path = if path.extension().is_none() {
            path.with_extension("png")
        } else {
            path
        };
        let Gpu { device, queue, .. } = &state.gpu;
        let result = state
            .viewer
            .capture_view(device, queue, transparent)
            .and_then(|(w, h, rgba)| {
                image::save_buffer(&path, &rgba, w, h, image::ExtendedColorType::Rgba8)
                    .map(|()| (w, h))
                    .map_err(|e| e.to_string())
            });
        let name = path.file_name().map_or_else(
            || path.display().to_string(),
            |n| n.to_string_lossy().into_owned(),
        );
        let text = match result {
            Ok((w, h)) => {
                state.viewer.flash = Some(Instant::now());
                format!("Saved the view to {name} ({w} × {h})")
            }
            Err(e) => format!("Cannot save the view: {e}"),
        };
        state.viewer.notice = Some((text, Instant::now()));
        state.window.request_redraw();
    }

    /// Copies the updater's status into the viewer and redraws.
    fn refresh_updates(&mut self) {
        let Some(state) = &mut self.state else { return };
        state.viewer.updates = Some(crate::ui::UpdateView {
            current: crate::update::current_version().to_string(),
            status: self.updater.status(),
            auto_check: self.updater.auto_check(),
            cannot_install: self.updater.target.as_ref().err().cloned(),
            installs_on_restart: self
                .updater
                .target
                .as_ref()
                .is_ok_and(crate::update::install::installs_on_restart),
        });
        state.window.request_redraw();
    }

    /// Starts the newly installed version (with the current model) and quits.
    /// On Windows the installer runs first and then starts it.
    fn restart_for_update(&mut self, event_loop: &ActiveEventLoop) {
        let Ok(target) = &self.updater.target else {
            return;
        };
        let crate::update::Status::Installed(release) = self.updater.status() else {
            return;
        };
        // Before the new copy starts and reads them.
        if let Some(state) = &mut self.state {
            state.save_prefs(Duration::ZERO);
        }
        let version = release.version.to_string();
        match crate::update::install::relaunch(target, &version, self.current.as_deref()) {
            Ok(()) => event_loop.exit(),
            Err(e) => {
                if let Some(state) = &mut self.state {
                    state.viewer.error = Some(e);
                    state.window.request_redraw();
                }
            }
        }
    }

    /// Prepares an environment (`None`: the studio) on a worker thread;
    /// it takes over when ready.
    fn load_environment(&mut self, path: Option<PathBuf>) {
        let Some(state) = &mut self.state else { return };
        state.viewer.environment_loading = true;
        state.window.request_redraw();
        let proxy = self.proxy.clone();
        std::thread::spawn(move || {
            let src = match &path {
                Some(p) => crate::env::load_hdr(p),
                None => Ok(crate::env::studio(crate::camera::OrbitCamera::key_light())),
            };
            let result = src.map(|e| Box::new(crate::env::prepare(&e)));
            let _ = proxy.send_event(UserEvent::EnvironmentReady(path, result));
        });
    }

    /// Shows the recent list in the menu and on the empty view.
    fn set_recent(&mut self, recent: Vec<String>) {
        #[cfg(any(windows, target_os = "macos"))]
        if let Some(menu) = &self.menu {
            menu.set_recent(&recent);
        }
        if let Some(state) = &mut self.state {
            state.viewer.recent = recent;
            state.window.request_redraw();
        }
    }

    /// Opens the recent file or link at `i`.
    fn open_recent(&mut self, i: usize) {
        let entry = self
            .state
            .as_ref()
            .and_then(|s| s.viewer.recent.get(i).cloned());
        if let Some(entry) = entry {
            self.open(PathBuf::from(entry));
        }
    }

    /// Loads the shown model again, keeping the view; says how it went
    /// over the view.
    fn reload(&mut self) {
        let (Some(state), Some(path)) = (&mut self.state, self.current.clone()) else {
            return;
        };
        if self.reloading || state.viewer.loading.is_some() {
            return;
        }
        self.reloading = true;
        state.viewer.notice = Some((format!("Reloading {}…", model_name(&path)), Instant::now()));
        state.window.request_redraw();
        let proxy = self.proxy.clone();
        std::thread::spawn(move || {
            let result = prepare::load(&path, &mut |_| {}).map(Box::new);
            let _ = proxy.send_event(UserEvent::Reloaded(path, result));
        });
    }

    fn open(&mut self, path: PathBuf) {
        // An internet shortcut (.url, .webloc) opens its link.
        let path = crate::remote::shortcut_link(&path).map_or(path, PathBuf::from);
        let Some(state) = &mut self.state else { return };
        state.viewer.loading = Some(model_name(&path));
        state.viewer.download = None;
        state.viewer.error = None;
        state.window.request_redraw();
        let proxy = self.proxy.clone();
        std::thread::spawn(move || {
            let result = prepare::load(&path, &mut |progress| {
                let _ = proxy.send_event(UserEvent::Downloading(path.clone(), progress));
            })
            .map(Box::new);
            let _ = proxy.send_event(UserEvent::Loaded(path, result));
        });
    }

    /// Starts an administrator step on a worker thread (Windows shows its
    /// consent prompt); the section is disabled until it finishes.
    fn run_elevated(&mut self, action: UiAction) {
        let (Some(state), Some(args)) = (&mut self.state, integration::elevated_args(action))
        else {
            return;
        };
        if let Some(section) = &mut state.viewer.integration {
            section.busy = true;
            section.message = Some("Waiting for the administrator prompt…".into());
        }
        state.window.request_redraw();
        let proxy = self.proxy.clone();
        std::thread::spawn(move || {
            let _ = proxy.send_event(UserEvent::IntegrationDone(integration::run_elevated(args)));
        });
    }

    /// Makes Model Viewer the default app for glTF files (macOS). macOS may
    /// ask the user first; the section is disabled until it answers.
    fn make_default(&mut self) {
        let Some(state) = &mut self.state else { return };
        if let Some(section) = &mut state.viewer.integration {
            section.busy = true;
            section.message = Some("Changing the default app…".into());
        }
        state.window.request_redraw();
        let proxy = std::sync::Mutex::new(self.proxy.clone());
        integration::make_default(move |message| {
            let proxy = proxy.lock().unwrap_or_else(|e| e.into_inner());
            let _ = proxy.send_event(UserEvent::IntegrationDone(message));
        });
    }

    fn pick_file(&mut self) {
        let picked = rfd::FileDialog::new()
            .set_title("Open model")
            .add_filter("3D model", mv_core::FILE_EXTENSIONS)
            .add_filter("glTF", &["glb", "gltf"])
            .add_filter("FBX", &["fbx"])
            .add_filter("USD", &["usd", "usda", "usdc", "usdz"])
            .add_filter("All files", &["*"])
            .pick_file();
        if let Some(path) = picked {
            self.open(path);
        }
    }
}

impl State {
    fn new(event_loop: &ActiveEventLoop) -> Result<State, String> {
        // Hidden until the menu bar is attached; see `State::show`.
        let mut attrs = Window::default_attributes()
            .with_visible(false)
            .with_title(APP_NAME)
            .with_window_icon(app_icon())
            .with_inner_size(winit::dpi::LogicalSize::new(1280.0, 800.0))
            .with_min_inner_size(winit::dpi::LogicalSize::new(400.0, 300.0));
        // Where the window was last time, unless that is off every screen
        // now (a monitor was unplugged or rearranged).
        let saved = crate::prefs::load_placement().filter(|p| on_screen(event_loop, p));
        if let Some(p) = saved {
            attrs = attrs
                .with_position(winit::dpi::PhysicalPosition::new(p.x, p.y))
                .with_inner_size(winit::dpi::PhysicalSize::new(p.width, p.height));
        }
        #[cfg(windows)]
        let attrs = {
            use winit::platform::windows::WindowAttributesExtWindows;
            attrs.with_taskbar_icon(app_icon())
        };
        let window = Arc::new(event_loop.create_window(attrs).map_err(|e| e.to_string())?);
        let placement = saved.unwrap_or_else(|| {
            let pos = window.outer_position().unwrap_or_default();
            let size = window.inner_size();
            Placement {
                x: pos.x,
                y: pos.y,
                width: size.width,
                height: size.height,
                maximized: false,
            }
        });

        let instance = gpu::instance();
        let surface = instance
            .create_surface(window.clone())
            .map_err(|e| format!("cannot create a drawing surface: {e}"))?;
        let gpu = gpu::open(instance, Some(&surface))?;

        let caps = surface.get_capabilities(&gpu.adapter);
        let format = caps
            .formats
            .iter()
            .copied()
            .find(|f| f.is_srgb())
            .unwrap_or(caps.formats[0]);
        let settings = crate::prefs::load_view();
        let size = window.inner_size();
        let config = wgpu::SurfaceConfiguration {
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            format,
            width: size.width.max(1),
            height: size.height.max(1),
            present_mode: present_mode(settings.vsync),
            desired_maximum_frame_latency: 2,
            alpha_mode: caps.alpha_modes[0],
            view_formats: vec![],
            color_space: Default::default(),
        };
        surface.configure(&gpu.device, &config);

        let mut viewer = Viewer::new(&gpu.device, &gpu.queue, format);
        viewer.measure_fps = true;
        viewer.settings = settings;
        viewer.integration = integration::summary();
        let egui_state = egui_winit::State::new(
            viewer.egui_ctx.clone(),
            egui::ViewportId::ROOT,
            &window,
            Some(window.scale_factor() as f32),
            None,
            Some(gpu.device.limits().max_texture_dimension_2d as usize),
        );

        Ok(State {
            window,
            surface,
            config,
            gpu,
            viewer,
            egui_state,
            cursor: Vec2::ZERO,
            drag: None,
            last_click: None,
            press: None,
            modifiers: ModifiersState::empty(),
            occluded: false,
            placement,
            seen: None,
            saved_view: Debounced::new(settings),
            saved_placement: Debounced::new(placement),
        })
    }

    fn in_viewport(&self) -> bool {
        let [x, y, w, h] = self.viewer.viewport;
        let c = self.cursor;
        c.x >= x && c.y >= y && c.x < x + w && c.y < y + h
    }

    /// Cursor position in the 3D viewport, −1..1 with y up.
    fn cursor_ndc(&self) -> Vec2 {
        let [x, y, w, h] = self.viewer.viewport;
        Vec2::new(
            (self.cursor.x - x) / w.max(1.0) * 2.0 - 1.0,
            1.0 - (self.cursor.y - y) / h.max(1.0) * 2.0,
        )
    }

    fn redraw(&mut self) -> Vec<UiAction> {
        let frame = match self.surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(f)
            | wgpu::CurrentSurfaceTexture::Suboptimal(f) => f,
            wgpu::CurrentSurfaceTexture::Outdated | wgpu::CurrentSurfaceTexture::Lost => {
                self.surface.configure(&self.gpu.device, &self.config);
                self.window.request_redraw();
                return Vec::new();
            }
            wgpu::CurrentSurfaceTexture::Timeout => {
                self.request_next_frame();
                return Vec::new();
            }
            _ => return Vec::new(),
        };
        let view = frame.texture.create_view(&Default::default());
        let raw_input = self.egui_state.take_egui_input(&self.window);
        let out = self.viewer.frame(
            &self.gpu.device,
            &self.gpu.queue,
            &view,
            (self.config.width, self.config.height),
            raw_input,
        );
        self.window.pre_present_notify();
        self.gpu.queue.present(frame);
        self.egui_state
            .handle_platform_output(&self.window, out.platform_output);
        // The Vsync toggle (key, menu or view bar) takes effect from the
        // next frame.
        let mode = present_mode(self.viewer.settings.vsync);
        if mode != self.config.present_mode {
            self.config.present_mode = mode;
            self.surface.configure(&self.gpu.device, &self.config);
        }
        self.save_prefs(SAVE_AFTER);
        self.request_next_frame();
        out.actions
    }

    /// Saves the view settings and the window placement once each has
    /// stayed the same for `wait` since it last changed (`Duration::ZERO`:
    /// now, if it changed).
    fn save_prefs(&mut self, wait: Duration) {
        self.track_placement();
        if self.saved_view.due(self.viewer.settings, wait) {
            crate::prefs::save_view(&self.viewer.settings);
        }
        if self.saved_placement.due(self.placement, wait) {
            crate::prefs::save_placement(&self.placement);
        }
    }

    /// Shows the window, which starts hidden. The menu bar (Windows) takes
    /// its height from the client area when attached, so the size is set
    /// again first; then the window is maximized if it was last time.
    fn show(&self) {
        let p = self.placement;
        let _ = self
            .window
            .request_inner_size(winit::dpi::PhysicalSize::new(p.width, p.height));
        if p.maximized {
            self.window.set_maximized(true);
        }
        self.window.set_visible(true);
    }

    /// Notes where the window is. Position and size are only taken while it
    /// is neither maximized, minimized nor full screen, so they are what it
    /// returns to when restored.
    fn track_placement(&mut self) {
        let w = &self.window;
        if w.is_minimized() == Some(true) || w.fullscreen().is_some() {
            return;
        }
        if is_maximized(w) {
            self.placement.maximized = true;
            self.seen = None;
            return;
        }
        let pos = w
            .outer_position()
            .unwrap_or(winit::dpi::PhysicalPosition::new(
                self.placement.x,
                self.placement.y,
            ));
        let size = w.inner_size();
        let now = (pos.x, pos.y, size.width, size.height);
        // Take position and size only once two frames in a row agree, so a
        // frame caught halfway through maximizing or restoring is skipped.
        if self.seen.replace(now) == Some(now) {
            let (x, y, width, height) = now;
            self.placement = Placement {
                x,
                y,
                width,
                height,
                maximized: false,
            };
        }
    }

    /// Draws continuously (paced by vsync when it is on), except while the window is
    /// minimized or hidden: presenting may not wait for vsync then, which
    /// would spin a CPU core. Restoring the window (a resize or an
    /// `Occluded(false)` event) starts drawing again.
    fn request_next_frame(&self) {
        if !self.occluded && self.window.is_minimized() != Some(true) {
            self.window.request_redraw();
        }
    }
}

/// Whether the window is maximized. On Windows this asks the system:
/// winit's own flag only changes in WM_SIZE, and frames drawn after the
/// window has moved to its maximized position but before that would record
/// the maximized size as the size to restore to.
fn is_maximized(window: &Window) -> bool {
    #[cfg(windows)]
    {
        use windows::Win32::Foundation::HWND;
        use windows::Win32::UI::WindowsAndMessaging::IsZoomed;
        use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
        if let Ok(handle) = window.window_handle()
            && let RawWindowHandle::Win32(w) = handle.as_raw()
        {
            // SAFETY: the handle is the live window's HWND.
            return unsafe { IsZoomed(HWND(w.hwnd.get() as *mut _)) }.as_bool();
        }
    }
    window.is_maximized()
}

/// Whether a saved placement is still reachable: the top of the window
/// (where the title bar is) overlaps a monitor by enough to grab it.
fn on_screen(event_loop: &ActiveEventLoop, p: &Placement) -> bool {
    let (x, y, w) = (i64::from(p.x), i64::from(p.y), i64::from(p.width));
    event_loop.available_monitors().any(|m| {
        let (mp, ms) = (m.position(), m.size());
        let (mx, my) = (i64::from(mp.x), i64::from(mp.y));
        let overlap_x = (x + w).min(mx + i64::from(ms.width)) - x.max(mx);
        let overlap_y = (y + 40).min(my + i64::from(ms.height)) - y.max(my);
        overlap_x >= 100 && overlap_y > 0
    })
}

/// With vsync, presenting waits for the display's refresh (FifoRelaxed or
/// Fifo); without it, frames are shown as soon as they are drawn
/// (Immediate, else Mailbox, else Fifo where nothing else is supported).
fn present_mode(vsync: bool) -> wgpu::PresentMode {
    if vsync {
        wgpu::PresentMode::AutoVsync
    } else {
        wgpu::PresentMode::AutoNoVsync
    }
}

/// The window icon (the exe's own icon resource is used for its file and
/// shortcuts).
fn app_icon() -> Option<winit::window::Icon> {
    let png = include_bytes!("../../../assets/icon/icon-256.png");
    let img = image::load_from_memory_with_format(png, image::ImageFormat::Png)
        .ok()?
        .into_rgba8();
    let (w, h) = img.dimensions();
    winit::window::Icon::from_rgba(img.into_raw(), w, h).ok()
}
