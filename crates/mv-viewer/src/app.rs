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
use crate::prepare::{self, Prepared};
use crate::renderer::Settings;
use crate::ui::UiAction;
use crate::viewer::Viewer;

const APP_NAME: &str = "Model Viewer";
const DOUBLE_CLICK: Duration = Duration::from_millis(400);

pub enum UserEvent {
    /// A file to open (from Finder on macOS).
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    Open(PathBuf),
    Loaded(PathBuf, Result<Box<Prepared>, String>),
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
    let mut app = App {
        proxy: event_loop.create_proxy(),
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
    modifiers: ModifiersState,
    /// The window is fully hidden (macOS); drawing pauses until it shows.
    occluded: bool,
    /// The view settings as last saved, and since when they have differed
    /// (with the value then); see [`State::save_view`].
    saved_view: Settings,
    view_pending: Option<(Instant, Settings)>,
}

/// How long the view settings must stay unchanged before they are saved, so
/// dragging the background colour does not write the file every frame.
const SAVE_VIEW_AFTER: Duration = Duration::from_millis(500);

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
                self.state = Some(state);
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
            state.save_view(Duration::ZERO);
        }
    }

    fn user_event(&mut self, event_loop: &ActiveEventLoop, event: UserEvent) {
        if let UserEvent::Menu(id) = &event {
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
                let current = state.viewer.loading.as_deref() == Some(&display_name(&path));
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
                        let Gpu { device, queue, .. } = &state.gpu;
                        state.viewer.set_model(device, queue, *prepared);
                        state
                            .window
                            .set_title(&format!("{} — {APP_NAME}", display_name(&path)));
                    }
                    Err(e) => {
                        state.viewer.loading = None;
                        state.viewer.error = Some(format!("{}: {e}", display_name(&path)));
                    }
                }
                state.window.request_redraw();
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
                    Some(Drag::Orbit) => state.viewer.camera.orbit(delta),
                    Some(Drag::Pan) => state.viewer.camera.pan(delta, state.viewer.viewport[3]),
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
                ElementState::Released => state.drag = None,
                _ => {}
            },
            WindowEvent::MouseWheel { delta, .. } if !egui_pointer && state.in_viewport() => {
                let steps = match delta {
                    MouseScrollDelta::LineDelta(_, y) => y,
                    MouseScrollDelta::PixelDelta(p) => p.y as f32 / 60.0,
                };
                let ndc = state.cursor_ndc();
                let aspect = state.viewer.aspect();
                state.viewer.camera.zoom(steps, ndc, aspect);
                state.window.request_redraw();
            }
            // Trackpad pinch (macOS): `delta` is the relative change in
            // magnification, positive when spreading the fingers.
            WindowEvent::PinchGesture { delta, .. } if !egui_pointer && state.in_viewport() => {
                let steps = (1.0 + delta as f32).max(0.1).ln() / -crate::camera::ZOOM_STEP.ln();
                let ndc = state.cursor_ndc();
                let aspect = state.viewer.aspect();
                state.viewer.camera.zoom(steps, ndc, aspect);
                state.window.request_redraw();
            }
            WindowEvent::KeyboardInput { event, .. }
                if event.state == ElementState::Pressed && !egui_keys && !event.repeat =>
            {
                let ctrl = state.modifiers.control_key() || state.modifiers.super_key();
                let command = match event.logical_key.as_ref() {
                    // On macOS the menu's Cmd+O does this.
                    Key::Character("o") | Key::Character("O")
                        if ctrl && !cfg!(target_os = "macos") =>
                    {
                        Command::Open
                    }
                    Key::Character(c) if !ctrl => {
                        match Command::from_key(&c.to_ascii_lowercase()) {
                            Some(command) => command,
                            None => return,
                        }
                    }
                    Key::Named(NamedKey::Home) => Command::Reset,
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
            Command::Wireframe => v.settings.wireframe ^= true,
            Command::Grid => v.settings.grid ^= true,
            Command::Gizmo => v.settings.gizmo ^= true,
            Command::Stats => v.settings.stats ^= true,
            Command::Vsync => v.settings.vsync ^= true,
            _ => {}
        }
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
        });
        state.window.request_redraw();
    }

    /// Starts the newly installed version (with the current model) and quits.
    fn restart_for_update(&mut self, event_loop: &ActiveEventLoop) {
        let Ok(target) = &self.updater.target else {
            return;
        };
        // Before the new copy starts and reads them.
        if let Some(state) = &mut self.state {
            state.save_view(Duration::ZERO);
        }
        match crate::update::install::relaunch(target, self.current.as_deref()) {
            Ok(()) => event_loop.exit(),
            Err(e) => {
                if let Some(state) = &mut self.state {
                    state.viewer.error = Some(e);
                    state.window.request_redraw();
                }
            }
        }
    }

    fn open(&mut self, path: PathBuf) {
        let Some(state) = &mut self.state else { return };
        state.viewer.loading = Some(display_name(&path));
        state.viewer.error = None;
        state.window.request_redraw();
        let proxy = self.proxy.clone();
        std::thread::spawn(move || {
            let result = prepare::prepare(&path)
                .map(Box::new)
                .map_err(|e| e.to_string());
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
            .add_filter("glTF model", &["glb", "gltf"])
            .add_filter("All files", &["*"])
            .pick_file();
        if let Some(path) = picked {
            self.open(path);
        }
    }
}

impl State {
    fn new(event_loop: &ActiveEventLoop) -> Result<State, String> {
        let attrs = Window::default_attributes()
            .with_title(APP_NAME)
            .with_window_icon(app_icon())
            .with_inner_size(winit::dpi::LogicalSize::new(1280.0, 800.0))
            .with_min_inner_size(winit::dpi::LogicalSize::new(400.0, 300.0));
        #[cfg(windows)]
        let attrs = {
            use winit::platform::windows::WindowAttributesExtWindows;
            attrs.with_taskbar_icon(app_icon())
        };
        let window = Arc::new(event_loop.create_window(attrs).map_err(|e| e.to_string())?);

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
            modifiers: ModifiersState::empty(),
            occluded: false,
            saved_view: settings,
            view_pending: None,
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
        self.save_view(SAVE_VIEW_AFTER);
        self.request_next_frame();
        out.actions
    }

    /// Saves the view settings once they have stayed the same for `wait`
    /// since they last changed (`Duration::ZERO`: now, if they changed).
    fn save_view(&mut self, wait: Duration) {
        let s = self.viewer.settings;
        if s == self.saved_view {
            self.view_pending = None;
            return;
        }
        let since = match self.view_pending {
            Some((t, pending)) if pending == s => t,
            _ => Instant::now(),
        };
        if since.elapsed() >= wait {
            crate::prefs::save_view(&s);
            self.saved_view = s;
            self.view_pending = None;
        } else {
            self.view_pending = Some((since, s));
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

fn display_name(path: &std::path::Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.display().to_string())
}
