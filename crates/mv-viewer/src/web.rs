//! The web version: the same viewer, UI and renderer in a browser tab,
//! drawn with WebGPU. `cargo xtask web` builds it (wasm32, wasm-bindgen)
//! with its page, `platform/web/index.html`.
//!
//! What differs from the desktop window (`app.rs`):
//! - Models arrive as bytes: dropped on the page (files or a folder),
//!   picked with Ctrl+O, or downloaded with the browser's `fetch` (Ctrl+L,
//!   a link dropped from another tab, or `?url=` in the page's address).
//!   The files a model refers to (a `.gltf`'s buffers and images, FBX and
//!   USD textures) come from the files dropped or picked with it, or from
//!   beside its link ([`Beside`]), and are handed to `mv-core` in memory.
//! - The page has one thread: loading and preparing the environment run
//!   between frames, after "Loading…" has been drawn.
//! - Copy View writes to the browser's clipboard and Save View downloads
//!   the image; both read the view back from the GPU asynchronously.
//! - Settings and recent links are kept in the browser's local storage
//!   (`prefs.rs`). No updates.

use std::cell::Cell;
use std::future::Future;
use std::path::Path;
use std::rc::Rc;
use std::sync::Arc;

use wasm_bindgen::JsCast;
use wasm_bindgen::prelude::*;
use wasm_bindgen_futures::{JsFuture, spawn_local};
use web_time::{Duration, Instant};
use winit::application::ApplicationHandler;
use winit::event::{DeviceEvent, DeviceId, WindowEvent};
use winit::event_loop::{ActiveEventLoop, EventLoop, EventLoopProxy};
use winit::platform::web::{EventLoopExtWebSys, WindowAttributesExtWebSys, WindowExtWebSys};
use winit::window::{Window, WindowId};

use crate::command::Command;
use crate::gpu::{self, Gpu};
use crate::input::{Input, Outcome};
use crate::prepare::Prepared;
use crate::remote::{self, model_name};
use crate::renderer::Settings;
use crate::ui::UiAction;
use crate::viewer::Viewer;

/// The window title, with the version: "Model Viewer 0.7.0" (after the
/// model's name when one is open).
const APP_NAME: &str = concat!("Model Viewer ", env!("CARGO_PKG_VERSION"));
/// How long view settings must stay the same before they are saved.
const SAVE_AFTER: Duration = Duration::from_millis(500);

pub enum WebEvent {
    /// The GPU was set up for the page's canvas (or not).
    GpuReady(wgpu::Surface<'static>, Result<Gpu, String>),
    /// A model was dropped or picked: its name, its contents and where the
    /// files it refers to come from.
    Open(String, Vec<u8>, Beside),
    /// A link to open (dropped from another tab).
    OpenLink(String),
    /// An `.hdr` image to light the model with, dropped or picked.
    OpenEnvironment(String, Vec<u8>),
    /// A model was prepared, from the file name or link it came from.
    Loaded(String, Result<Box<Prepared>, String>),
    /// An environment was prepared; `None`: the built-in studio.
    EnvironmentReady(Option<String>, Result<Box<crate::env::Prepared>, String>),
    /// Something to tell the user (a file that cannot be read, a saved
    /// view).
    Notice(String),
    /// The view was copied to the clipboard (or not).
    Copied(Result<String, String>),
    /// Text pasted with Ctrl+V (Cmd+V).
    Paste(String),
}

/// Starts the app in the page (called from `main`).
pub fn start() {
    std::panic::set_hook(Box::new(|info| {
        web_sys::console::error_1(&info.to_string().into());
        show_error(&format!("Model Viewer stopped: {info}"));
    }));
    let event_loop = match EventLoop::<WebEvent>::with_user_event().build() {
        Ok(event_loop) => event_loop,
        Err(e) => return show_error(&e.to_string()),
    };
    let proxy = event_loop.create_proxy();
    listen_for_drops(proxy.clone());
    event_loop.spawn_app(WebApp {
        proxy,
        window: None,
        state: None,
        current: None,
        model: None,
    });
}

struct WebApp {
    proxy: EventLoopProxy<WebEvent>,
    /// The window (the page's canvas), from before the GPU is ready.
    window: Option<Arc<Window>>,
    state: Option<State>,
    /// The link shown, for Reload (a dropped file cannot be read again).
    current: Option<String>,
    /// The name of the model shown, for the name of a saved view.
    model: Option<String>,
}

struct State {
    window: Arc<Window>,
    surface: wgpu::Surface<'static>,
    config: wgpu::SurfaceConfiguration,
    gpu: Gpu,
    viewer: Viewer,
    egui_state: egui_winit::State,
    input: Input,
    /// The view settings last saved, and since when they have differed.
    saved: Settings,
    changed: Option<Instant>,
}

impl ApplicationHandler<WebEvent> for WebApp {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.window.is_some() {
            return;
        }
        let canvas = document()
            .and_then(|d| d.get_element_by_id("view"))
            .and_then(|e| e.dyn_into::<web_sys::HtmlCanvasElement>().ok());
        let attrs = Window::default_attributes()
            .with_title(APP_NAME)
            .with_canvas(canvas)
            .with_append(true);
        let window = match event_loop.create_window(attrs) {
            Ok(window) => Arc::new(window),
            Err(e) => return show_error(&format!("cannot create the view: {e}")),
        };
        if let Some(canvas) = window.canvas() {
            let _ = canvas.focus();
        }
        listen_for_browser_keys(window.clone(), self.proxy.clone());
        let instance = gpu::instance();
        let surface = match instance.create_surface(window.clone()) {
            Ok(surface) => surface,
            Err(e) => return show_error(&format!("cannot draw in the page: {e}")),
        };
        self.window = Some(window);
        let proxy = self.proxy.clone();
        spawn_local(async move {
            let gpu = gpu::open_async(instance, Some(&surface)).await;
            let _ = proxy.send_event(WebEvent::GpuReady(surface, gpu));
        });
    }

    fn user_event(&mut self, _: &ActiveEventLoop, event: WebEvent) {
        if let WebEvent::GpuReady(surface, gpu) = event {
            return self.gpu_ready(surface, gpu);
        }
        let Some(state) = &mut self.state else { return };
        match event {
            WebEvent::GpuReady(..) => unreachable!("handled above"),
            WebEvent::Open(name, bytes, beside) => self.load(name, async { Ok((bytes, beside)) }),
            WebEvent::OpenLink(link) => self.open_link(link),
            WebEvent::OpenEnvironment(name, bytes) => {
                state.viewer.settings.environment = true;
                self.load_environment(Some((name, bytes)));
            }
            WebEvent::Loaded(source, result) => {
                let name = model_name(Path::new(&source));
                // Ignore results for a model the user has since replaced.
                if state.viewer.loading.as_deref() != Some(name.as_str()) {
                    return;
                }
                match result {
                    Ok(prepared) => {
                        let Gpu { device, queue, .. } = &state.gpu;
                        state.viewer.set_model(device, queue, *prepared, false);
                        state.window.set_title(&format!("{name} — {APP_NAME}"));
                        let link = remote::is_url(&source).then_some(source);
                        if let Some(link) = &link {
                            state.viewer.recent = crate::prefs::add_recent(link);
                        }
                        show_link(link.as_deref());
                        self.current = link;
                        self.model = Some(name);
                    }
                    Err(e) => {
                        state.viewer.loading = None;
                        state.viewer.error = Some(format!("{name}: {e}"));
                    }
                }
            }
            WebEvent::EnvironmentReady(name, result) => {
                state.viewer.environment_loading = false;
                match result {
                    Ok(env) => {
                        let Gpu { device, queue, .. } = &state.gpu;
                        state.viewer.renderer.set_environment(device, queue, &env);
                        state.viewer.environment = name;
                    }
                    Err(e) => {
                        let name = name.unwrap_or_default();
                        state.viewer.notice = Some((
                            format!("Cannot load the environment {name}: {e}"),
                            Instant::now(),
                        ));
                    }
                }
            }
            WebEvent::Notice(text) => state.viewer.notice = Some((text, Instant::now())),
            WebEvent::Copied(result) => {
                let text = match result {
                    Ok(text) => {
                        state.viewer.flash = Some(Instant::now());
                        text
                    }
                    Err(e) => format!("Cannot copy the view: {e}"),
                };
                state.viewer.notice = Some((text, Instant::now()));
            }
            // Into the focused text field, else a pasted link opens.
            WebEvent::Paste(text) => {
                if state.viewer.egui_ctx.egui_wants_keyboard_input() {
                    let events = &mut state.egui_state.egui_input_mut().events;
                    events.push(egui::Event::Paste(text));
                } else if remote::is_url(&text) {
                    self.open_link(text.trim().to_string());
                }
            }
        }
        if let Some(state) = &self.state {
            state.window.request_redraw();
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

    fn window_event(&mut self, _: &ActiveEventLoop, _: WindowId, event: WindowEvent) {
        let Some(state) = &mut self.state else { return };
        // While the mouse is locked for flying, the UI does not see it.
        let response = if state.input.locked() && crate::input::is_pointer(&event) {
            egui_winit::EventResponse::default()
        } else {
            state.egui_state.on_window_event(&state.window, &event)
        };
        if response.repaint && !matches!(event, WindowEvent::RedrawRequested) {
            state.window.request_redraw();
        }
        let egui_pointer = state.viewer.egui_ctx.egui_wants_pointer_input();
        let egui_keys = state.viewer.egui_ctx.egui_wants_keyboard_input();
        match event {
            WindowEvent::Resized(size) => {
                state.config.width = size.width.max(1);
                state.config.height = size.height.max(1);
                state.surface.configure(&state.gpu.device, &state.config);
                state.window.request_redraw();
            }
            WindowEvent::RedrawRequested => {
                for action in state.redraw() {
                    self.ui_action(action);
                }
            }
            _ => {
                if !egui_pointer {
                    state
                        .input
                        .lock_on_click(&state.window, &state.viewer, &event);
                }
                let outcome =
                    state
                        .input
                        .handle(&mut state.viewer, &event, egui_pointer, egui_keys);
                match outcome {
                    Outcome::None => {}
                    Outcome::Redraw => state.window.request_redraw(),
                    Outcome::Command(command) => self.run_command(command),
                }
            }
        }
    }
}

impl WebApp {
    /// Sets up the view once the GPU is there, then lights it and opens
    /// the page's `?url=` model.
    fn gpu_ready(&mut self, surface: wgpu::Surface<'static>, gpu: Result<Gpu, String>) {
        let Some(window) = self.window.clone() else {
            return;
        };
        let gpu = match gpu {
            Ok(gpu) => gpu,
            Err(e) => return show_error(&e),
        };
        // WebGPU canvases offer no sRGB format: draw through an sRGB view
        // of the canvas's texture.
        let caps = surface.get_capabilities(&gpu.adapter);
        let format = caps
            .formats
            .first()
            .copied()
            .unwrap_or(wgpu::TextureFormat::Bgra8Unorm)
            .remove_srgb_suffix();
        let view_format = format.add_srgb_suffix();
        let size = window.inner_size();
        let config = wgpu::SurfaceConfiguration {
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            format,
            width: size.width.max(1),
            height: size.height.max(1),
            present_mode: wgpu::PresentMode::AutoVsync,
            desired_maximum_frame_latency: 2,
            alpha_mode: caps
                .alpha_modes
                .first()
                .copied()
                .unwrap_or(wgpu::CompositeAlphaMode::Auto),
            view_formats: vec![view_format],
            color_space: Default::default(),
        };
        surface.configure(&gpu.device, &config);

        let settings = crate::prefs::load_view();
        let mut viewer = Viewer::new(&gpu.device, &gpu.queue, view_format);
        viewer.measure_fps = true;
        viewer.settings = settings;
        viewer.recent = crate::prefs::load_recent();
        let egui_state = egui_winit::State::new(
            viewer.egui_ctx.clone(),
            egui::ViewportId::ROOT,
            &window,
            Some(window.scale_factor() as f32),
            None,
            Some(gpu.device.limits().max_texture_dimension_2d as usize),
        );
        window.request_redraw();
        self.state = Some(State {
            window,
            surface,
            config,
            gpu,
            viewer,
            egui_state,
            input: Input::default(),
            saved: settings,
            changed: None,
        });
        hide_loading();
        self.load_environment(None);
        if let Some(link) = page_link() {
            self.open_link(link);
        }
    }

    fn ui_action(&mut self, action: UiAction) {
        match action {
            UiAction::Command(command) => self.run_command(command),
            UiAction::OpenRecent(i) => {
                let link = self
                    .state
                    .as_ref()
                    .and_then(|s| s.viewer.recent.get(i).cloned());
                if let Some(link) = link {
                    self.open_link(link);
                }
            }
            UiAction::ClearRecent => {
                crate::prefs::clear_recent();
                if let Some(state) = &mut self.state {
                    state.viewer.recent.clear();
                }
            }
            UiAction::OpenUrl => {
                if let Some(state) = &self.state {
                    let link = state.viewer.url_prompt.text.trim().to_string();
                    self.open_link(link);
                }
            }
            UiAction::LoadEnvironment => {
                let proxy = self.proxy.clone();
                pick_file(".hdr", move |name, bytes| {
                    let _ = proxy.send_event(WebEvent::OpenEnvironment(name, bytes));
                });
            }
            UiAction::StudioEnvironment => self.load_environment(None),
            UiAction::OpenReleasePage => self.run_command(Command::ReleaseNotes),
            _ => {}
        }
    }

    /// Does what a shortcut or menu item asks.
    fn run_command(&mut self, command: Command) {
        match command {
            Command::Open => {
                // Any files: a model with its buffers and textures.
                let proxy = self.proxy.clone();
                pick_files("", true, move |files| {
                    let files = files.into_iter().map(|f| (f.name(), f)).collect();
                    open_files(files, proxy);
                });
                return;
            }
            Command::Reload => {
                if let Some(link) = self.current.clone() {
                    self.open_link(link);
                }
                return;
            }
            Command::ReleaseNotes => {
                let url = format!("https://github.com/{}/releases", crate::update::repo());
                return crate::update::open_url(&url);
            }
            _ => {}
        }
        let Some(state) = &mut self.state else { return };
        match command {
            Command::OpenUrl => state.viewer.url_prompt.show(None),
            Command::CopyView if state.viewer.scene.is_some() => {
                let Gpu { device, queue, .. } = &state.gpu;
                let capture = state.viewer.start_capture(device, queue, false);
                copy_view(capture, self.proxy.clone());
            }
            Command::SaveView | Command::SaveViewTransparent if state.viewer.scene.is_some() => {
                let transparent = command == Command::SaveViewTransparent;
                let Gpu { device, queue, .. } = &state.gpu;
                let capture = state.viewer.start_capture(device, queue, transparent);
                let stem = self
                    .model
                    .as_deref()
                    .and_then(|n| Path::new(n).file_stem())
                    .map_or_else(|| "view".into(), |s| s.to_string_lossy().into_owned());
                save_view(capture, format!("{stem}.png"), self.proxy.clone());
            }
            Command::CopyView | Command::SaveView | Command::SaveViewTransparent => {}
            _ => state.viewer.run_command(command),
        }
        // The browser locks the pointer only during a key press or click:
        // ask now, not on the next frame.
        if command == Command::Fly {
            state.sync_mouse_lock();
        }
        state.window.request_redraw();
    }

    /// Downloads and opens the model at `link`.
    fn open_link(&mut self, link: String) {
        if !remote::is_url(&link) {
            if let Some(state) = &mut self.state {
                state.viewer.error = Some(format!("Not a link: {link}"));
                state.window.request_redraw();
            }
            return;
        }
        let url = remote::rewrite(link.trim());
        self.load(link, async move {
            let (url, bytes) = fetch(&url).await?;
            Ok((bytes, Beside::Link(url)))
        });
    }

    /// Shows "Loading" for `source` (a file name or link), then waits for
    /// its bytes and prepares the model between frames.
    fn load(
        &mut self,
        source: String,
        bytes: impl Future<Output = Result<(Vec<u8>, Beside), String>> + 'static,
    ) {
        let Some(state) = &mut self.state else { return };
        state.viewer.loading = Some(model_name(Path::new(&source)));
        state.viewer.download = None;
        state.viewer.error = None;
        state.window.request_redraw();
        let proxy = self.proxy.clone();
        spawn_local(async move {
            let result = match bytes.await {
                Ok((bytes, beside)) => prepare(&source, &bytes, &beside).await.map(Box::new),
                Err(e) => Err(e),
            };
            let _ = proxy.send_event(WebEvent::Loaded(source, result));
        });
    }

    /// Prepares an environment (`None`: the studio) between frames.
    fn load_environment(&mut self, source: Option<(String, Vec<u8>)>) {
        let Some(state) = &mut self.state else { return };
        state.viewer.environment_loading = true;
        state.window.request_redraw();
        let proxy = self.proxy.clone();
        spawn_local(async move {
            next_frame().await;
            let (name, src) = match source {
                Some((name, bytes)) => (Some(name), crate::env::load_hdr_bytes(&bytes)),
                None => (
                    None,
                    Ok(crate::env::studio(crate::camera::OrbitCamera::key_light())),
                ),
            };
            let result = src.map(|e| Box::new(crate::env::prepare(&e)));
            let _ = proxy.send_event(WebEvent::EnvironmentReady(name, result));
        });
    }
}

impl State {
    fn redraw(&mut self) -> Vec<UiAction> {
        let frame = match self.surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(f)
            | wgpu::CurrentSurfaceTexture::Suboptimal(f) => f,
            wgpu::CurrentSurfaceTexture::Outdated | wgpu::CurrentSurfaceTexture::Lost => {
                self.surface.configure(&self.gpu.device, &self.config);
                self.window.request_redraw();
                return Vec::new();
            }
            _ => {
                self.window.request_redraw();
                return Vec::new();
            }
        };
        let view = frame.texture.create_view(&wgpu::TextureViewDescriptor {
            format: self.config.view_formats.first().copied(),
            ..Default::default()
        });
        self.sync_mouse_lock();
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
        self.save_settings();
        self.window.request_redraw();
        out.actions
    }

    /// Locks or frees the mouse for fly mode; the UI forgets the pointer
    /// when that changes.
    fn sync_mouse_lock(&mut self) {
        if self.input.sync_mouse_lock(&self.window, &mut self.viewer) {
            let input = self.egui_state.egui_input_mut();
            input.events.push(egui::Event::PointerGone);
        }
    }

    /// Saves the view settings once they have stayed the same for a moment.
    fn save_settings(&mut self) {
        let now = self.viewer.settings;
        if now == self.saved {
            self.changed = None;
            return;
        }
        let since = *self.changed.get_or_insert_with(Instant::now);
        if since.elapsed() >= SAVE_AFTER {
            crate::prefs::save_view(&now);
            self.saved = now;
            self.changed = None;
        }
    }
}

/// Where the files a model refers to come from.
pub enum Beside {
    /// The files dropped or picked with it, by path relative to its folder.
    Files(Vec<(String, web_sys::File)>),
    /// Beside its link (after redirects).
    Link(String),
}

impl Beside {
    /// The file at `rel`, relative to the model, if there is one.
    async fn get(&self, rel: &str) -> Option<Vec<u8>> {
        match self {
            Beside::Files(files) => {
                let clean = |p: &str| p.replace('\\', "/").trim_start_matches("./").to_lowercase();
                let name = |p: &str| clean(p).rsplit('/').next().unwrap_or("").to_string();
                let file = files
                    .iter()
                    .find(|(p, _)| clean(p) == clean(rel))
                    .or_else(|| files.iter().find(|(p, _)| name(p) == name(rel)))?;
                read_file(&file.1).await.ok()
            }
            Beside::Link(base) => {
                let url = remote::beside(base, rel)?;
                fetch(&url).await.ok().map(|(_, bytes)| bytes)
            }
        }
    }
}

/// Loads a model from its bytes and the files beside it that it refers to:
/// a glTF file lists them, FBX and USD report those missing after a first
/// load. Runs between frames.
async fn prepare(source: &str, bytes: &[u8], beside: &Beside) -> Result<Prepared, String> {
    let mut files = Vec::new();
    let mut tried = Vec::new();
    for rel in mv_core::referenced_files(bytes)
        .into_iter()
        .take(remote::MAX_EXTRA_FILES)
    {
        if let Some(data) = beside.get(&rel).await {
            files.push((rel.clone(), data));
        }
        tried.push(rel);
    }
    next_frame().await;
    let load = |files: &[(String, Vec<u8>)]| {
        crate::prepare::prepare_bytes(source, bytes, files).map_err(|e| e.to_string())
    };
    let mut prepared = load(&files)?;
    let missing = std::mem::take(&mut prepared.scene.missing_files);
    let before = files.len();
    for rel in missing.into_iter().filter(|r| !tried.contains(r)) {
        if files.len() >= remote::MAX_EXTRA_FILES {
            break;
        }
        if let Some(data) = beside.get(&rel).await {
            files.push((rel, data));
        }
    }
    if files.len() > before {
        next_frame().await;
        prepared = load(&files)?;
    }
    Ok(prepared)
}

/// Opens a model among dropped or picked files (paths relative to what
/// was dropped): the one least deep in folders, with the files beside it;
/// else lights the view with an `.hdr` image.
fn open_files(files: Vec<(String, web_sys::File)>, proxy: EventLoopProxy<WebEvent>) {
    let depth = |p: &str| p.matches('/').count();
    let model = files
        .iter()
        .filter(|(p, _)| mv_core::FILE_EXTENSIONS.contains(&extension(p).as_str()))
        .min_by_key(|(p, _)| depth(p))
        .cloned();
    let Some((path, file)) = model else {
        match files.iter().find(|(p, _)| extension(p) == "hdr") {
            Some((_, file)) => {
                let file = file.clone();
                spawn_local(async move {
                    let event = match read_file(&file).await {
                        Ok(bytes) => WebEvent::OpenEnvironment(file.name(), bytes),
                        Err(e) => WebEvent::Notice(e),
                    };
                    let _ = proxy.send_event(event);
                });
            }
            None => {
                if let Some((p, _)) = files.first() {
                    let _ = proxy.send_event(WebEvent::Notice(format!("Cannot open {p}")));
                }
            }
        }
        return;
    };
    // The others, relative to the model's folder.
    let dir = path.rsplit_once('/').map_or("", |(d, _)| d).to_string();
    let beside = files
        .into_iter()
        .filter(|(p, _)| *p != path)
        .map(|(p, f)| {
            let rel = match p.strip_prefix(&dir).and_then(|r| r.strip_prefix('/')) {
                Some(rel) if !dir.is_empty() => rel.to_string(),
                _ => p,
            };
            (rel, f)
        })
        .collect();
    spawn_local(async move {
        let event = match read_file(&file).await {
            Ok(bytes) => WebEvent::Open(file.name(), bytes, Beside::Files(beside)),
            Err(e) => WebEvent::Notice(e),
        };
        let _ = proxy.send_event(event);
    });
}

/// The captured view as a PNG image, and its size.
async fn view_png(capture: crate::viewer::Capture) -> Result<(u32, u32, Vec<u8>), String> {
    use image::ImageEncoder as _;
    let (w, h, rgba) = capture.read().await?;
    let mut png = Vec::new();
    image::codecs::png::PngEncoder::new(&mut png)
        .write_image(&rgba, w, h, image::ExtendedColorType::Rgba8)
        .map_err(|e| e.to_string())?;
    Ok((w, h, png))
}

fn png_blob(png: &[u8]) -> Result<web_sys::Blob, String> {
    let options = web_sys::BlobPropertyBag::new();
    options.set_type("image/png");
    let parts = js_sys::Array::of1(&js_sys::Uint8Array::from(png));
    web_sys::Blob::new_with_u8_array_sequence_and_options(&parts, &options)
        .map_err(|e| js_error(&e))
}

/// Puts the view on the browser's clipboard as a PNG image. The clipboard
/// item is handed over at once, with the image to follow: some browsers
/// allow writing only right after a key press or click.
fn copy_view(capture: crate::viewer::Capture, proxy: EventLoopProxy<WebEvent>) {
    let size = Rc::new(Cell::new((0, 0)));
    let got = size.clone();
    let blob = wasm_bindgen_futures::future_to_promise(async move {
        let (w, h, png) = view_png(capture).await.map_err(|e| JsValue::from_str(&e))?;
        got.set((w, h));
        png_blob(&png)
            .map(JsValue::from)
            .map_err(|e| JsValue::from_str(&e))
    });
    let record = js_sys::Object::new();
    let _ = js_sys::Reflect::set(&record, &"image/png".into(), &blob);
    let written = web_sys::ClipboardItem::new_with_record_from_str_to_blob_promise(&record)
        .map_err(|e| js_error(&e))
        .and_then(|item| {
            let window = web_sys::window().ok_or("no window")?;
            Ok(window
                .navigator()
                .clipboard()
                .write(&js_sys::Array::of1(&item)))
        });
    spawn_local(async move {
        let result = match written {
            Ok(promise) => JsFuture::from(promise)
                .await
                .map(|_| {
                    let (w, h) = size.get();
                    format!("Copied the view to the clipboard ({w} × {h})")
                })
                .map_err(|e| js_error(&e)),
            Err(e) => Err(e),
        };
        let _ = proxy.send_event(WebEvent::Copied(result));
    });
}

/// Downloads the view as a PNG image called `name`.
fn save_view(capture: crate::viewer::Capture, name: String, proxy: EventLoopProxy<WebEvent>) {
    spawn_local(async move {
        let result = match view_png(capture).await {
            Ok((_, _, png)) => download(&name, &png),
            Err(e) => Err(e),
        };
        let text = match result {
            Ok(()) => format!("Saved the view as {name}"),
            Err(e) => format!("Cannot save the view: {e}"),
        };
        let _ = proxy.send_event(WebEvent::Notice(text));
    });
}

/// Hands the browser a PNG image to save as a file called `name`.
fn download(name: &str, png: &[u8]) -> Result<(), String> {
    let url =
        web_sys::Url::create_object_url_with_blob(&png_blob(png)?).map_err(|e| js_error(&e))?;
    let link = document()
        .and_then(|d| d.create_element("a").ok())
        .and_then(|e| e.dyn_into::<web_sys::HtmlAnchorElement>().ok())
        .ok_or("cannot create a download link")?;
    link.set_href(&url);
    link.set_download(name);
    link.click();
    // Let the download start before the image is released.
    spawn_local(async move {
        next_frame().await;
        let _ = web_sys::Url::revoke_object_url(&url);
    });
    Ok(())
}

fn document() -> Option<web_sys::Document> {
    web_sys::window()?.document()
}

/// Shows a message over the page instead of the view (no WebGPU, a crash).
fn show_error(message: &str) {
    web_sys::console::error_1(&message.into());
    if let Some(el) = document().and_then(|d| d.get_element_by_id("message")) {
        el.set_text_content(Some(message));
        let _ = el.set_attribute("class", "error");
    }
}

/// Removes the "Starting…" message once the view draws.
fn hide_loading() {
    if let Some(el) = document().and_then(|d| d.get_element_by_id("message")) {
        let _ = el.set_attribute("class", "hidden");
    }
}

/// The model link in the page's address (`?url=…`), to open at start.
fn page_link() -> Option<String> {
    let search = web_sys::window()?.location().search().ok()?;
    let value = search
        .trim_start_matches('?')
        .split('&')
        .find_map(|p| p.strip_prefix("url="))?;
    js_sys::decode_uri_component(value).ok()?.as_string()
}

/// Puts the open link in the page's address (`?url=…`), so the page can be
/// shared or reloaded; a file has none.
fn show_link(link: Option<&str>) {
    let Some(window) = web_sys::window() else {
        return;
    };
    let Ok(history) = window.history() else {
        return;
    };
    let path = window.location().pathname().unwrap_or_default();
    let address = match link {
        Some(link) => format!(
            "{path}?url={}",
            String::from(js_sys::encode_uri_component(link))
        ),
        None => path,
    };
    let _ = history.replace_state_with_url(&JsValue::NULL, "", Some(&address));
}

/// Lets the browser draw a frame before work that holds the page's thread.
async fn next_frame() {
    let promise = js_sys::Promise::new(&mut |resolve, _| {
        if let Some(w) = web_sys::window() {
            let _ = w.set_timeout_with_callback_and_timeout_and_arguments_0(&resolve, 50);
        }
    });
    let _ = JsFuture::from(promise).await;
}

/// Downloads `url` with the browser's `fetch`, returning where it ended up
/// (after redirects) and its contents. The site must allow other pages to
/// read it (CORS), as GitHub's raw files and most model hosts do.
async fn fetch(url: &str) -> Result<(String, Vec<u8>), String> {
    let window = web_sys::window().ok_or("no window")?;
    let response = JsFuture::from(window.fetch_with_str(url))
        .await
        .map_err(|e| {
            format!(
                "cannot download {url} ({}); the site may not let other pages read its files",
                js_error(&e)
            )
        })?;
    let response: web_sys::Response = response.dyn_into().map_err(|e| js_error(&e))?;
    if !response.ok() {
        return Err(match response.status() {
            404 => format!("not found (404): {url}"),
            401 | 403 => format!("access denied ({}): {url}", response.status()),
            status => format!("the server answered {status}: {url}"),
        });
    }
    let buffer = JsFuture::from(response.array_buffer().map_err(|e| js_error(&e))?)
        .await
        .map_err(|e| js_error(&e))?;
    let end = Some(response.url()).filter(|u| !u.is_empty());
    let end = end.unwrap_or_else(|| url.to_string());
    Ok((end, js_sys::Uint8Array::new(&buffer).to_vec()))
}

/// Reads a dropped or picked file.
async fn read_file(file: &web_sys::File) -> Result<Vec<u8>, String> {
    let buffer = JsFuture::from(file.array_buffer())
        .await
        .map_err(|e| format!("cannot read {}: {}", file.name(), js_error(&e)))?;
    Ok(js_sys::Uint8Array::new(&buffer).to_vec())
}

fn js_error(e: &JsValue) -> String {
    e.as_string()
        .or_else(|| e.dyn_ref::<js_sys::Error>().map(|e| e.message().into()))
        .unwrap_or_else(|| format!("{e:?}"))
}

/// Asks for files (`accept`: extensions such as ".glb,.gltf", or "" for
/// any; `multiple`: several at once) and calls `done` with them.
fn pick_files(accept: &str, multiple: bool, done: impl FnOnce(Vec<web_sys::File>) + 'static) {
    let Some(input) = document()
        .and_then(|d| d.create_element("input").ok())
        .and_then(|e| e.dyn_into::<web_sys::HtmlInputElement>().ok())
    else {
        return;
    };
    input.set_type("file");
    input.set_accept(accept);
    input.set_multiple(multiple);
    let picked = input.clone();
    let on_change = Closure::once(move || {
        let files = picked
            .files()
            .map(|f| (0..f.length()).filter_map(|i| f.get(i)).collect())
            .unwrap_or_default();
        done(files);
    });
    input.set_onchange(Some(on_change.as_ref().unchecked_ref()));
    on_change.forget();
    input.click();
}

/// Asks for one file and calls `done` with its name and contents.
fn pick_file(accept: &str, done: impl FnOnce(String, Vec<u8>) + 'static) {
    pick_files(accept, false, move |files| {
        let Some(file) = files.into_iter().next() else {
            return;
        };
        spawn_local(async move {
            match read_file(&file).await {
                Ok(bytes) => done(file.name(), bytes),
                Err(e) => web_sys::console::error_1(&e.into()),
            }
        });
    });
}

fn extension(name: &str) -> String {
    Path::new(name)
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase()
}

/// The browser's own keys, and pasting. winit cancels the browser's default
/// action for every key on the canvas (so Ctrl+O opens a model, not the
/// browser's file dialog); this lets through, before winit sees the key,
/// the developer tools, full screen, reloading and zooming the page, and
/// Ctrl+V (Cmd+V), and passes on the pasted text.
fn listen_for_browser_keys(window: Arc<Window>, proxy: EventLoopProxy<WebEvent>) {
    let Some(page) = web_sys::window() else {
        return;
    };
    let keys =
        Closure::<dyn FnMut(web_sys::KeyboardEvent)>::new(move |e: web_sys::KeyboardEvent| {
            window.set_prevent_default(!browser_key(&e));
        });
    // The capture phase: before winit's own listener on the canvas.
    let _ = page.add_event_listener_with_callback_and_bool(
        "keydown",
        keys.as_ref().unchecked_ref(),
        true,
    );
    keys.forget();
    let paste =
        Closure::<dyn FnMut(web_sys::ClipboardEvent)>::new(move |e: web_sys::ClipboardEvent| {
            if let Some(text) = e.clipboard_data().and_then(|d| d.get_data("text").ok()) {
                e.prevent_default();
                let _ = proxy.send_event(WebEvent::Paste(text));
            }
        });
    let _ = page.add_event_listener_with_callback("paste", paste.as_ref().unchecked_ref());
    paste.forget();
}

/// Whether a key press belongs to the browser rather than the app.
fn browser_key(e: &web_sys::KeyboardEvent) -> bool {
    // By physical key: Option on a Mac changes the character typed.
    let code = e.code();
    // Ctrl on Windows and Linux, Cmd on a Mac.
    let command = e.ctrl_key() || e.meta_key();
    match code.as_str() {
        // Developer tools, full screen.
        "F12" | "F11" => true,
        // Developer tools (Ctrl+Shift+I/J/C, Cmd+Option+I/J/C on a Mac).
        "KeyI" | "KeyJ" | "KeyC" if command && (e.shift_key() || e.alt_key()) => true,
        // Reload the page (F5 reloads the model), paste, zoom the page.
        "KeyR" | "KeyV" | "Equal" | "Minus" | "Digit0" | "NumpadAdd" | "NumpadSubtract"
            if command =>
        {
            true
        }
        _ => false,
    }
}

/// Files, folders and links dropped anywhere on the page: a model opens
/// (with the files dropped beside it), an `.hdr` image lights it.
fn listen_for_drops(proxy: EventLoopProxy<WebEvent>) {
    let Some(window) = web_sys::window() else {
        return;
    };
    let over = Closure::<dyn FnMut(web_sys::DragEvent)>::new(|e: web_sys::DragEvent| {
        e.prevent_default();
    });
    let _ = window.add_event_listener_with_callback("dragover", over.as_ref().unchecked_ref());
    over.forget();
    let drop = Closure::<dyn FnMut(web_sys::DragEvent)>::new(move |e: web_sys::DragEvent| {
        e.prevent_default();
        let Some(data) = e.data_transfer() else {
            return;
        };
        // What was dropped, as file system entries (which also open
        // folders); taken now, as they can only be had during the event.
        let items = data.items();
        let entries: Vec<web_sys::FileSystemEntry> = (0..items.length())
            .filter_map(|i| items.get(i)?.webkit_get_as_entry().ok().flatten())
            .collect();
        let files = data.files().filter(|f| f.length() > 0);
        if !entries.is_empty() {
            let proxy = proxy.clone();
            spawn_local(async move {
                let files = walk(entries).await;
                if files.is_empty() {
                    let _ = proxy.send_event(WebEvent::Notice("Nothing to open there".into()));
                } else {
                    open_files(files, proxy);
                }
            });
        } else if let Some(files) = files {
            let files = (0..files.length())
                .filter_map(|i| files.get(i))
                .map(|f| (f.name(), f))
                .collect();
            open_files(files, proxy.clone());
        } else if let Ok(links) = data.get_data("text/uri-list") {
            // A link dragged from another tab.
            if let Some(link) = links.lines().find(|l| remote::is_url(l)) {
                let _ = proxy.send_event(WebEvent::OpenLink(link.trim().to_string()));
            }
        }
    });
    let _ = window.add_event_listener_with_callback("drop", drop.as_ref().unchecked_ref());
    drop.forget();
}

/// At most this many files are listed from dropped folders.
const MAX_DROPPED: usize = 10_000;

/// The files among dropped entries and inside dropped folders, by path
/// ('/' separators, starting with the dropped item's name).
async fn walk(entries: Vec<web_sys::FileSystemEntry>) -> Vec<(String, web_sys::File)> {
    let mut files = Vec::new();
    let mut stack = entries;
    while let Some(entry) = stack.pop() {
        if files.len() >= MAX_DROPPED {
            break;
        }
        if entry.is_directory() {
            let reader = entry
                .unchecked_into::<web_sys::FileSystemDirectoryEntry>()
                .create_reader();
            // A folder lists its entries in batches, until an empty one.
            loop {
                let batch = callback_promise(|done, failed| {
                    let _ = reader.read_entries_with_callback_and_error_callback(done, failed);
                })
                .await;
                let Ok(batch) = batch.map(|b| js_sys::Array::from(&b)) else {
                    break;
                };
                if batch.length() == 0 {
                    break;
                }
                stack.extend(batch.iter().map(|e| e.unchecked_into()));
            }
        } else if entry.is_file() {
            let path = entry.full_path().trim_start_matches('/').to_string();
            let file_entry = entry.unchecked_into::<web_sys::FileSystemFileEntry>();
            let file = callback_promise(|done, failed| {
                file_entry.file_with_callback_and_error_callback(done, failed);
            })
            .await;
            if let Ok(file) = file {
                files.push((path, file.unchecked_into()));
            }
        }
    }
    files
}

/// Awaits a browser function that reports through callbacks: `call` is
/// given the success and the error callback.
async fn callback_promise(
    call: impl FnOnce(&js_sys::Function, &web_sys::ErrorCallback),
) -> Result<JsValue, JsValue> {
    let mut call = Some(call);
    let promise = js_sys::Promise::new(&mut |resolve, reject| {
        let failed = web_sys::ErrorCallback::new();
        failed.set_handle_event(&reject);
        if let Some(call) = call.take() {
            call(&resolve, &failed);
        }
    });
    JsFuture::from(promise).await
}
