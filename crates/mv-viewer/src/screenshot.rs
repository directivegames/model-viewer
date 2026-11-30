//! Headless mode: render one frame of the viewer (scene + UI) to a PNG
//! without opening a window. Used for checks and documentation.

use std::path::Path;

use crate::gpu;
use crate::prepare;
use crate::renderer::{DebugView, Shading, SkeletonMode};
use crate::viewer::Viewer;

pub struct ShotOptions {
    pub width: u32,
    pub height: u32,
    pub ui: bool,
    pub shading: Shading,
    pub wireframe: bool,
    pub skeleton: SkeletonMode,
    /// The debug view, and the row picked in its list (highlighted).
    pub debug: DebugView,
    pub pick: Option<usize>,
    /// Camera angles in degrees; `None` keeps the home view.
    pub yaw: Option<f32>,
    pub pitch: Option<f32>,
    /// The animation to pose (`Some(None)`: the rest pose); `None` keeps
    /// the viewer's default (the first animation).
    pub animation: Option<Option<usize>>,
    /// Seconds into the animation.
    pub time: f32,
    /// A click at this pixel of the image, selecting what is under it.
    pub click: Option<(f32, f32)>,
    /// Select this node (as if picked in the hierarchy).
    pub node: Option<usize>,
    /// The picked texture's channel and UV layout (textures view).
    pub channel: crate::ui::textures::Channel,
    pub uv: bool,
    /// Only the 3D view, with a transparent background (as Save View with
    /// Transparent Background writes it).
    pub transparent: bool,
    /// View from the file's camera n.
    pub camera: Option<usize>,
    /// Light with the file's lights.
    pub file_lights: bool,
    /// The environment: `None` the studio, else an .hdr image, or off.
    pub environment: Option<std::path::PathBuf>,
    pub no_environment: bool,
    /// Exposure in stops.
    pub exposure: f32,
}

impl Default for ShotOptions {
    fn default() -> Self {
        Self {
            width: 1280,
            height: 800,
            ui: true,
            shading: Shading::Shaded,
            wireframe: false,
            skeleton: SkeletonMode::Off,
            debug: DebugView::Off,
            pick: None,
            yaw: None,
            pitch: None,
            animation: None,
            time: 0.0,
            click: None,
            node: None,
            channel: Default::default(),
            uv: false,
            transparent: false,
            camera: None,
            file_lights: false,
            environment: None,
            no_environment: false,
            exposure: 0.0,
        }
    }
}

const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8UnormSrgb;

pub fn run(model: &Path, out: &Path, opts: &ShotOptions) -> Result<(), String> {
    let gpu = gpu::open(gpu::instance(), None)?;
    let (device, queue) = (&gpu.device, &gpu.queue);
    let size = (opts.width.max(1), opts.height.max(1));

    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("screenshot"),
        size: wgpu::Extent3d {
            width: size.0,
            height: size.1,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: FORMAT,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let view = texture.create_view(&Default::default());

    let mut viewer = Viewer::new(device, queue, FORMAT);
    viewer.ui_visible = opts.ui;
    viewer.settings.shading = opts.shading;
    viewer.settings.wireframe = opts.wireframe;
    viewer.settings.skeleton = opts.skeleton;
    viewer.settings.debug = opts.debug;
    viewer.settings.file_lights = opts.file_lights;
    viewer.settings.environment = !opts.no_environment;
    viewer.settings.exposure = opts.exposure;
    viewer.environment = opts
        .environment
        .as_deref()
        .and_then(|p| p.file_name())
        .map(|n| n.to_string_lossy().into_owned());
    let env = match &opts.environment {
        Some(path) => crate::env::load_hdr(path).map_err(|e| format!("{}: {e}", path.display()))?,
        None => crate::env::studio(crate::camera::OrbitCamera::key_light()),
    };
    viewer
        .renderer
        .set_environment(device, queue, &crate::env::prepare(&env));
    viewer.texture_view.channel = opts.channel;
    viewer.texture_view.uv = opts.uv;

    let input = || egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(size.0 as f32, size.1 as f32),
        )),
        ..Default::default()
    };
    // One frame lays out the UI and fixes the 3D viewport before framing.
    viewer.frame(device, queue, &view, size, input());
    let prepared =
        prepare::load(model, &mut |_| {}).map_err(|e| format!("{}: {e}", model.display()))?;
    for w in &prepared.scene.warnings {
        eprintln!("warning: {w}");
    }
    viewer.set_model(device, queue, prepared, false);
    match opts.debug {
        DebugView::Materials => viewer.material_pick.selected = opts.pick,
        DebugView::Textures => viewer.texture_pick.selected = opts.pick,
        _ => {}
    }
    // A still frame: no playback, the requested moment.
    if let Some(a) = opts.animation {
        viewer.anim.current = a.filter(|&i| {
            viewer
                .model
                .as_ref()
                .is_some_and(|m| i < m.animations.len())
        });
    }
    viewer.anim.playing = false;
    viewer.anim.time = opts.time;
    viewer.anim.dirty = true;
    if let Some(y) = opts.yaw {
        viewer.camera.yaw = y.to_radians();
    }
    if let Some(p) = opts.pitch {
        viewer.camera.pitch = p.to_radians();
    }
    // egui settles its layout over a couple of frames.
    for _ in 0..3 {
        viewer.frame(device, queue, &view, size, input());
    }
    if let Some(c) = opts.camera {
        viewer.view_from_camera(c);
        // Past the glide.
        std::thread::sleep(std::time::Duration::from_millis(350));
        for _ in 0..2 {
            viewer.frame(device, queue, &view, size, input());
        }
    }
    if let Some((x, y)) = opts.click {
        let [vx, vy, vw, vh] = viewer.viewport;
        let ndc = glam::Vec2::new(
            (x - vx) / vw.max(1.0) * 2.0 - 1.0,
            1.0 - (y - vy) / vh.max(1.0) * 2.0,
        );
        viewer.click(ndc);
    }
    if let Some(node) = opts.node {
        viewer.selection = Some(crate::viewer::Selection { node, draw: None });
    }
    if opts.click.is_some() || opts.node.is_some() {
        for _ in 0..2 {
            viewer.frame(device, queue, &view, size, input());
        }
    }

    let pixels = if opts.transparent {
        viewer.capture_view(device, queue, true)?.2
    } else {
        read_texture(device, queue, &texture, size)?
    };
    image::save_buffer(
        out,
        &pixels,
        size.0,
        size.1,
        image::ExtendedColorType::Rgba8,
    )
    .map_err(|e| format!("{}: {e}", out.display()))
}

/// Copies a texture of 4-byte pixels back from the GPU, rows packed.
pub(crate) fn read_texture(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    texture: &wgpu::Texture,
    size: (u32, u32),
) -> Result<Vec<u8>, String> {
    let row = size.0 * 4;
    let padded =
        row.div_ceil(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT) * wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
    let buffer = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("readback"),
        size: (padded * size.1) as u64,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut encoder = device.create_command_encoder(&Default::default());
    encoder.copy_texture_to_buffer(
        wgpu::TexelCopyTextureInfo {
            texture,
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        wgpu::TexelCopyBufferInfo {
            buffer: &buffer,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(padded),
                rows_per_image: Some(size.1),
            },
        },
        wgpu::Extent3d {
            width: size.0,
            height: size.1,
            depth_or_array_layers: 1,
        },
    );
    queue.submit(Some(encoder.finish()));
    let (tx, rx) = std::sync::mpsc::channel();
    buffer.map_async(wgpu::MapMode::Read, .., move |r| {
        let _ = tx.send(r);
    });
    device
        .poll(wgpu::PollType::wait_indefinitely())
        .map_err(|e| format!("GPU readback failed: {e}"))?;
    rx.recv()
        .map_err(|e| e.to_string())?
        .map_err(|e| format!("GPU readback failed: {e}"))?;
    let data = buffer.get_mapped_range(..).map_err(|e| e.to_string())?;
    let mut pixels = Vec::with_capacity((row * size.1) as usize);
    for y in 0..size.1 as usize {
        let start = y * padded as usize;
        pixels.extend_from_slice(&data[start..start + row as usize]);
    }
    Ok(pixels)
}
