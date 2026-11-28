//! The viewer state shared by the window and the headless screenshot mode:
//! the loaded model, camera, settings, and one frame of scene + UI rendering.

use crate::camera::OrbitCamera;
use crate::prepare::Prepared;
use std::time::{Duration, Instant};

use crate::renderer::{FrameStats, GpuScene, Renderer, Settings};
use crate::stats::FrameTimer;
use crate::ui::{self, Integration, ModelSummary, StatsView, UiAction, UiModel};

pub struct Viewer {
    pub renderer: Renderer,
    pub scene: Option<GpuScene>,
    pub summary: Option<ModelSummary>,
    pub camera: OrbitCamera,
    pub settings: Settings,
    pub show_panel: bool,
    /// `false` hides the toolbar and panel entirely (screenshots).
    pub ui_visible: bool,
    /// File name being loaded, if any.
    pub loading: Option<String>,
    pub error: Option<String>,
    /// The panel's Explorer section (window mode on Windows).
    pub integration: Option<Integration>,
    pub egui_ctx: egui::Context,
    egui_renderer: egui_wgpu::Renderer,
    /// The 3D viewport (the area not covered by panels), in pixels.
    pub viewport: [f32; 4],
    /// What the previous frame drew, for the stats overlay.
    frame_stats: FrameStats,
    /// Measures the frame rate; off in screenshot mode.
    pub measure_fps: bool,
    timer: FrameTimer,
}

pub struct FrameOutput {
    pub actions: Vec<UiAction>,
    pub platform_output: egui::PlatformOutput,
    /// When egui wants the next frame (zero = immediately).
    pub repaint_delay: std::time::Duration,
}

impl Viewer {
    pub fn new(device: &wgpu::Device, queue: &wgpu::Queue, format: wgpu::TextureFormat) -> Self {
        let egui_ctx = egui::Context::default();
        egui_ctx.set_theme(egui::Theme::Dark);
        Self {
            renderer: Renderer::new(device, queue, format),
            scene: None,
            summary: None,
            camera: OrbitCamera::default(),
            settings: Settings::default(),
            show_panel: true,
            ui_visible: true,
            loading: None,
            error: None,
            integration: None,
            egui_ctx,
            egui_renderer: egui_wgpu::Renderer::new(
                device,
                format,
                egui_wgpu::RendererOptions {
                    msaa_samples: 1,
                    depth_stencil_format: None,
                    dithering: true,
                    predictable_texture_filtering: false,
                },
            ),
            viewport: [0.0, 0.0, 1.0, 1.0],
            frame_stats: FrameStats::default(),
            measure_fps: false,
            timer: FrameTimer::default(),
        }
    }

    pub fn aspect(&self) -> f32 {
        self.viewport[2].max(1.0) / self.viewport[3].max(1.0)
    }

    /// Shows a freshly loaded model in the home view.
    pub fn set_model(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, prepared: Prepared) {
        let scene = self.renderer.upload(device, queue, &prepared);
        self.camera = OrbitCamera::home(&scene.bounds, self.aspect());
        self.summary = Some(ModelSummary {
            file_name: prepared
                .path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default(),
            info: prepared.scene.info.clone(),
            size: prepared.scene.bounds.size(),
            warnings: prepared
                .scene
                .warnings
                .iter()
                .map(|w| w.0.clone())
                .collect(),
            load_ms: prepared.load_ms,
        });
        self.scene = Some(scene);
        self.loading = None;
        self.error = None;
    }

    pub fn frame_model(&mut self) {
        if let Some(scene) = &self.scene {
            let aspect = self.aspect();
            self.camera.frame(&scene.bounds, aspect);
        }
    }

    pub fn reset_view(&mut self) {
        if let Some(scene) = &self.scene {
            self.camera = OrbitCamera::home(&scene.bounds, self.aspect());
        }
    }

    /// Runs the UI and renders one frame into `target`.
    pub fn frame(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        target: &wgpu::TextureView,
        size: (u32, u32),
        raw_input: egui::RawInput,
    ) -> FrameOutput {
        let mut actions = Vec::new();
        let mut central = egui::Rect::NOTHING;
        let ctx = self.egui_ctx.clone();
        let ui_visible = self.ui_visible;
        let now = Instant::now();
        let stats = (self.settings.stats && self.scene.is_some()).then(|| StatsView {
            rate: if self.measure_fps {
                self.timer.rate(now)
            } else {
                None
            },
            frame: self.frame_stats,
        });
        // While frames are coming, ask for one more after activity stops, so
        // the overlay then says the viewer is idle instead of a stale rate.
        // (Requested inside the pass: egui drops requests made between passes.)
        let idle_check = stats.as_ref().is_some_and(|s| s.rate.is_some());
        let mut full = ctx.run_ui(raw_input, |ui| {
            if idle_check {
                ui.ctx().request_repaint_after(Duration::from_millis(600));
            }
            if !ui_visible {
                central = ui.available_rect_before_wrap();
                return;
            }
            actions = ui::draw(
                ui,
                UiModel {
                    model: self.summary.as_ref(),
                    settings: &mut self.settings,
                    show_panel: &mut self.show_panel,
                    loading: self.loading.as_deref(),
                    error: self.error.as_deref(),
                    wireframe_supported: self.renderer.wireframe_supported,
                    integration: self.integration.as_ref(),
                    stats: stats.as_ref(),
                },
            );
            central = ui.available_rect_before_wrap();
        });
        let ppp = full.pixels_per_point;
        let old_aspect = self.aspect();
        self.viewport = [
            central.min.x * ppp,
            central.min.y * ppp,
            central.width() * ppp,
            central.height() * ppp,
        ];
        // Keep the model filling the view when the panel opens or the window resizes.
        if (self.aspect() - old_aspect).abs() > 1e-3 && self.scene.is_some() {
            let s = (old_aspect.min(1.0) / self.aspect().min(1.0)).max(1e-3);
            self.camera.distance *= s;
        }

        for action in &actions {
            match action {
                UiAction::Frame => self.frame_model(),
                UiAction::Reset => self.reset_view(),
                // Handled by the window.
                _ => {}
            }
        }

        let paint_jobs = ctx.tessellate(full.shapes, ppp);
        for (id, deltas) in &full.textures_delta.set {
            for delta in deltas {
                self.egui_renderer.update_texture(device, queue, *id, delta);
            }
        }
        let screen = egui_wgpu::ScreenDescriptor {
            size_in_pixels: [size.0, size.1],
            pixels_per_point: ppp,
        };

        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("frame"),
        });
        self.frame_stats = self.renderer.render(
            device,
            queue,
            &mut encoder,
            target,
            size,
            self.viewport,
            self.scene.as_ref(),
            &self.camera,
            &self.settings,
        );
        let extra =
            self.egui_renderer
                .update_buffers(device, queue, &mut encoder, &paint_jobs, &screen);
        {
            let pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("egui"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: target,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    },
                })],
                ..Default::default()
            });
            self.egui_renderer
                .render(&mut pass.forget_lifetime(), &paint_jobs, &screen);
        }
        queue.submit(extra.into_iter().chain(std::iter::once(encoder.finish())));
        for id in &full.textures_delta.free {
            self.egui_renderer.free_texture(id);
        }
        // Every delta has been applied above.
        full.textures_delta.clear();

        if self.measure_fps {
            self.timer.tick(Instant::now());
        }

        let repaint_delay = full
            .viewport_output
            .get(&egui::ViewportId::ROOT)
            .map_or(std::time::Duration::MAX, |v| v.repaint_delay);
        FrameOutput {
            actions,
            platform_output: full.platform_output,
            repaint_delay,
        }
    }
}
