//! The window: winit event handling, egui input, camera controls, loading.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use winit::application::ApplicationHandler;
use winit::event::{DeviceEvent, DeviceId, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy};
use winit::window::{Window, WindowId};

use crate::command::Command;
use crate::gpu::{self, Gpu};
use crate::input::{Input, Outcome};
use crate::integration;
use crate::prefs::Placement;
use crate::prepare::{self, Prepared};
use crate::remote::model_name;
use crate::renderer::Settings;
use crate::ui::UiAction;
use crate::viewer::Viewer;

/// The window title, with the version: "Model Viewer 0.7.0" (after the
/// model's name when one is open).
const APP_NAME: &str = concat!("Model Viewer ", env!("CARGO_PKG_VERSION"));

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
    // Startup work that needs no window runs while the window is made:
    // opening the GPU (the longest part), the environment and the model.
    let gpu = std::thread::spawn(gpu::open);
    let mut builder = EventLoop::<UserEvent>::with_user_event();
    #[cfg(target_os = "linux")]
    prefer_x11(&mut builder);
    let event_loop = builder.build().map_err(|e| e.to_string())?;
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
    let updater = dg_update::Updater::new(&crate::update::SPEC, "Model Viewer", move || {
        let proxy = notify.lock().unwrap_or_else(|e| e.into_inner());
        let _ = proxy.send_event(UserEvent::UpdateChanged);
    });
    let changed = std::sync::Mutex::new(event_loop.create_proxy());
    let watcher = crate::watch::Watcher::new(move |path| {
        let proxy = changed.lock().unwrap_or_else(|e| e.into_inner());
        let _ = proxy.send_event(UserEvent::FileChanged(path));
    });
    let proxy = event_loop.create_proxy();
    // The saved environment image, else the studio.
    spawn_environment(&proxy, crate::prefs::load_environment());
    // An internet shortcut (.url, .webloc) opens its link.
    let initial = initial.map(|p| crate::remote::shortcut_link(&p).map_or(p, PathBuf::from));
    if let Some(path) = &initial {
        spawn_load(&proxy, path.clone());
    }
    let mut app = App {
        proxy,
        watcher,
        reloading: false,
        initial,
        loading_initial: true,
        gpu: Some(gpu),
        pending: Vec::new(),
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

/// winit cannot receive dropped files on Wayland, so on a Wayland desktop
/// that also runs XWayland (`DISPLAY` set too, as GNOME and KDE do) the
/// window opens through X11, where dragging a model onto it works, if the
/// X11 client libraries winit loads are installed (it panics without
/// libxkbcommon-x11). `MODELVIEWER_WAYLAND=1` keeps it on Wayland (sharper
/// with fractional scaling, but without drops).
#[cfg(target_os = "linux")]
fn prefer_x11(builder: &mut winit::event_loop::EventLoopBuilder<UserEvent>) {
    use winit::platform::x11::EventLoopBuilderExtX11;
    let set = |name| std::env::var_os(name).is_some_and(|v| !v.is_empty());
    if set("WAYLAND_DISPLAY")
        && set("DISPLAY")
        && !set("MODELVIEWER_WAYLAND")
        && x11_libraries_present()
    {
        builder.with_x11();
    }
}

/// Whether the libraries winit's X11 backend loads at run time can be
/// loaded.
#[cfg(target_os = "linux")]
fn x11_libraries_present() -> bool {
    use std::ffi::{CStr, c_char, c_int, c_void};
    unsafe extern "C" {
        fn dlopen(filename: *const c_char, flag: c_int) -> *mut c_void;
        fn dlclose(handle: *mut c_void) -> c_int;
    }
    const RTLD_LAZY: c_int = 1;
    // What winit's XConnection and xkbcommon-dl open (x11-dl, by soname).
    let names: [&CStr; 5] = [
        c"libX11.so.6",
        c"libX11-xcb.so.1",
        c"libXcursor.so.1",
        c"libXi.so.6",
        c"libxkbcommon-x11.so.0",
    ];
    names.iter().all(|name| {
        // SAFETY: a valid C string; the handle is closed right away.
        let handle = unsafe { dlopen(name.as_ptr(), RTLD_LAZY) };
        !handle.is_null() && unsafe { dlclose(handle) } == 0
    })
}

struct App {
    proxy: EventLoopProxy<UserEvent>,
    /// The model to open once the window is there.
    initial: Option<PathBuf>,
    /// `initial` is already loading (it came from the command line, and
    /// started with the program).
    loading_initial: bool,
    /// The GPU being opened on another thread, until the window takes it.
    gpu: Option<std::thread::JoinHandle<Result<Gpu, String>>>,
    /// Events that came before the window: the environment and the model
    /// started with the program.
    pending: Vec<UserEvent>,
    state: Option<State>,
    fatal: Option<String>,
    updater: dg_update::Updater,
    /// The model shown, to reopen after an update restart.
    current: Option<PathBuf>,
    /// Watches the shown model's file (not links) for changes.
    watcher: crate::watch::Watcher,
    /// A reload is running.
    reloading: bool,
    #[cfg(any(windows, target_os = "macos"))]
    menu: Option<crate::menu::MenuBar>,
}

struct State {
    window: Arc<Window>,
    surface: wgpu::Surface<'static>,
    config: wgpu::SurfaceConfiguration,
    gpu: Gpu,
    viewer: Viewer,
    egui_state: egui_winit::State,
    input: Input,
    /// The window is fully hidden (macOS); drawing pauses until it shows.
    occluded: bool,
    /// The title bar's theme when the user picked one; `None` is the
    /// system's.
    title_bar: Option<winit::window::Theme>,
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
        let early = match self.gpu.take().map(|t| t.join()) {
            Some(Ok(gpu)) => gpu,
            _ => Err("the GPU could not be opened".into()),
        };
        match State::new(event_loop, early) {
            Ok(state) => {
                #[cfg(any(windows, target_os = "macos"))]
                match crate::menu::MenuBar::new() {
                    Ok(menu) => {
                        menu.attach(&state.window, state.viewer.dark());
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
                if let Some(state) = &mut self.state {
                    // Started with the program (see `run`).
                    state.viewer.environment_loading = true;
                }
                self.refresh_updates();
                self.updater.start();
                if let Some(path) = self.initial.take() {
                    if std::mem::take(&mut self.loading_initial) {
                        self.show_loading(&path);
                    } else {
                        self.open(path);
                    }
                }
                for event in std::mem::take(&mut self.pending) {
                    self.user_event(event_loop, event);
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
                None => {
                    self.initial = Some(path);
                    self.loading_initial = false;
                }
            }
            return;
        }
        let Some(state) = &mut self.state else {
            self.pending.push(event);
            return;
        };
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

    /// Mouse motion while the mouse is locked for flying.
    fn device_event(&mut self, _: &ActiveEventLoop, _: DeviceId, event: DeviceEvent) {
        let Some(state) = &mut self.state else { return };
        if let DeviceEvent::MouseMotion { delta } = event
            && let Outcome::Redraw = state.input.mouse_motion(&mut state.viewer, delta)
        {
            state.window.request_redraw();
        }
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _: WindowId, event: WindowEvent) {
        let Some(state) = &mut self.state else { return };
        // While the mouse is locked for flying, the UI does not see it.
        let response = if state.input.locked() && crate::input::is_pointer(&event) {
            egui_winit::EventResponse::default()
        } else {
            state.egui_state.on_window_event(&state.window, &event)
        };
        // The window redraws every frame anyway (see `State::redraw`); this
        // restarts drawing after it was paused (minimized or hidden).
        if response.repaint && !matches!(event, WindowEvent::RedrawRequested) {
            state.window.request_redraw();
        }
        let egui_pointer = state.viewer.egui_ctx.egui_wants_pointer_input();
        let egui_keys = state.viewer.wants_keys();

        match event {
            WindowEvent::CloseRequested => event_loop.exit(),
            // The system's new theme takes the title bar with it.
            WindowEvent::ThemeChanged(_) if state.title_bar.is_some() => {
                state.window.set_theme(state.title_bar);
            }
            WindowEvent::Resized(size) => {
                state.config.width = size.width.max(1);
                state.config.height = size.height.max(1);
                state.surface.configure(&state.gpu.device, &state.config);
                state.window.request_redraw();
            }
            WindowEvent::RedrawRequested => {
                let actions = state.redraw();
                #[cfg(windows)]
                if let Some(menu) = &self.menu {
                    menu.set_dark(&state.window, state.viewer.dark());
                }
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
                        UiAction::Update(action) => match self.updater.run(action) {
                            dg_update::updater::Next::Nothing => {}
                            dg_update::updater::Next::Open(url) => crate::update::open_url(&url),
                            dg_update::updater::Next::Restart => {
                                self.restart_for_update(event_loop)
                            }
                        },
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
            _ => match state
                .input
                .handle(&mut state.viewer, &event, egui_pointer, egui_keys)
            {
                Outcome::None => {}
                Outcome::Redraw => state.window.request_redraw(),
                Outcome::Command(command) => self.run_command(command, event_loop),
            },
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
            // Check; the status bar says what it found.
            Command::CheckForUpdates => return self.updater.check(),
            _ => {}
        }
        let Some(state) = &mut self.state else { return };
        state.viewer.run_command(command);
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

    /// Copies the updater's line into the status bar and redraws.
    fn refresh_updates(&mut self) {
        let Some(state) = &mut self.state else { return };
        state.viewer.updates = Some(self.updater.line());
        state.window.request_redraw();
    }

    /// Installs the downloaded version, starts it (with the current model)
    /// and quits. On Windows the installer runs after this copy quits and
    /// then starts it.
    fn restart_for_update(&mut self, event_loop: &ActiveEventLoop) {
        let dg_update::updater::State::Ready(_) = self.updater.state() else {
            return;
        };
        // Before the new copy starts and reads them.
        if let Some(state) = &mut self.state {
            state.save_prefs(Duration::ZERO);
        }
        let mut setup = dg_update::Setup::default();
        let mut args = Vec::new();
        if let Some(model) = &self.current {
            // `RelaunchParams` in platform/windows/installer.iss.
            setup
                .params
                .push(("OPEN".into(), model.display().to_string()));
            args.push(model.as_os_str().to_owned());
        }
        // If it fails, the status bar says why.
        if self.updater.restart(&setup, &args) {
            event_loop.exit();
        }
    }

    /// Prepares an environment (`None`: the studio) on a worker thread;
    /// it takes over when ready.
    fn load_environment(&mut self, path: Option<PathBuf>) {
        let Some(state) = &mut self.state else { return };
        state.viewer.environment_loading = true;
        state.window.request_redraw();
        spawn_environment(&self.proxy, path);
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
        if self.state.is_none() {
            return;
        }
        self.show_loading(&path);
        spawn_load(&self.proxy, path);
    }

    /// Shows that `path` is loading (until its `Loaded` event).
    fn show_loading(&mut self, path: &Path) {
        let Some(state) = &mut self.state else { return };
        state.viewer.loading = Some(model_name(path));
        state.viewer.download = None;
        state.viewer.error = None;
        state.window.request_redraw();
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
            .add_filter("MagicaVoxel", &["vox"])
            .add_filter("PLY and Gaussian splats", &["ply", "splat", "spz"])
            .add_filter("All files", &["*"])
            .pick_file();
        if let Some(path) = picked {
            self.open(path);
        }
    }
}

/// Prepares an environment (`None`: the studio) on another thread; its
/// `EnvironmentReady` event follows.
fn spawn_environment(proxy: &EventLoopProxy<UserEvent>, path: Option<PathBuf>) {
    let proxy = proxy.clone();
    std::thread::spawn(move || {
        let src = match &path {
            Some(p) => crate::env::load_hdr(p),
            None => Ok(crate::env::studio(crate::camera::OrbitCamera::key_light())),
        };
        let result = src.map(|e| Box::new(crate::env::prepare(&e)));
        let _ = proxy.send_event(UserEvent::EnvironmentReady(path, result));
    });
}

/// Loads a model on another thread; its `Loaded` event follows.
fn spawn_load(proxy: &EventLoopProxy<UserEvent>, path: PathBuf) {
    let proxy = proxy.clone();
    std::thread::spawn(move || {
        let result = prepare::load(&path, &mut |progress| {
            let _ = proxy.send_event(UserEvent::Downloading(path.clone(), progress));
        })
        .map(Box::new);
        let _ = proxy.send_event(UserEvent::Loaded(path, result));
    });
}

impl State {
    fn new(event_loop: &ActiveEventLoop, early: Result<Gpu, String>) -> Result<State, String> {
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

        let (gpu, surface) = gpu::for_window(early, window.clone())?;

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

        let mut viewer = Viewer::new(&gpu.device, &gpu.queue, format, crate::prefs::load_themes());
        viewer.measure_fps = true;
        viewer.settings = settings;
        viewer.egui_ctx.set_zoom_factor(crate::prefs::load_zoom());
        viewer.integration = integration::summary();
        let egui_state = egui_winit::State::new(
            viewer.egui_ctx.clone(),
            egui::ViewportId::ROOT,
            &window,
            Some(window.scale_factor() as f32),
            window.theme(),
            Some(gpu.device.limits().max_texture_dimension_2d as usize),
        );

        Ok(State {
            window,
            surface,
            config,
            gpu,
            viewer,
            egui_state,
            input: Input::default(),
            occluded: false,
            title_bar: None,
            placement,
            seen: None,
            saved_view: Debounced::new(settings),
            saved_placement: Debounced::new(placement),
        })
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
        if self.input.sync_mouse_lock(&self.window, &mut self.viewer) {
            let input = self.egui_state.egui_input_mut();
            input.events.push(egui::Event::PointerGone);
        }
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
        if let Some(theme) = out.window_theme {
            self.set_title_bar(theme);
        }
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

    /// Makes the title bar match the theme picked, or the system.
    fn set_title_bar(&mut self, theme: egui::SystemTheme) {
        use winit::window::Theme;
        self.title_bar = match theme {
            egui::SystemTheme::SystemDefault => None,
            egui::SystemTheme::Light => Some(Theme::Light),
            egui::SystemTheme::Dark => Some(Theme::Dark),
        };
        self.window.set_theme(self.title_bar);
        if self.title_bar.is_none() {
            // What the system is now: while a theme was picked, the window
            // may have reported that one instead.
            self.egui_state.egui_input_mut().system_theme = self.window.theme().map(|t| match t {
                Theme::Light => egui::Theme::Light,
                Theme::Dark => egui::Theme::Dark,
            });
        }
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
