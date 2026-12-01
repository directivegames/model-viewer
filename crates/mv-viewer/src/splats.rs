//! Gaussian splats on the GPU: their buffers, the pipeline that draws them
//! (`splat.wgsl`) and the back-to-front order they are drawn in.
//!
//! The order is sorted on the CPU ([`mv_core::splat::sort_back_to_front`])
//! whenever the view changes: on a worker thread on the desktop, so moving
//! the camera never waits for it (the previous order is drawn until the new
//! one arrives), and right away in the browser, which has no threads.

use std::sync::Arc;

use bytemuck::{Pod, Zeroable};
use glam::{Mat3, Mat4, Vec3, Vec4};
use mv_core::splat::Splats;
use wgpu::util::DeviceExt;

use crate::renderer::{DEPTH_FORMAT, SAMPLE_COUNT};

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct GpuSplat {
    position: [f32; 3],
    /// xx, xy, xz, yy, yz, zz.
    covariance: [f32; 6],
    /// RGBA as 16-bit fractions (see [`pack_color`]).
    color: [u32; 2],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Uniforms {
    view: [[f32; 4]; 4],
    proj: [[f32; 4]; 4],
    eye: [f32; 4],
    viewport: [f32; 4],
    params: [u32; 4],
    factors: [f32; 4],
}

/// The splat pipeline, made once with the renderer.
pub struct SplatPipeline {
    pipeline: wgpu::RenderPipeline,
    layout: wgpu::BindGroupLayout,
}

impl SplatPipeline {
    pub fn new(device: &wgpu::Device, format: wgpu::TextureFormat) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("splat shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("splat.wgsl").into()),
        });
        let storage = |binding| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::VERTEX,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Storage { read_only: true },
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        };
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("splats"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                storage(1),
                storage(2),
                storage(3),
            ],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("splats"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        // Premultiplied colour, blended over what is behind.
        let blend = wgpu::BlendComponent {
            src_factor: wgpu::BlendFactor::One,
            dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha,
            operation: wgpu::BlendOperation::Add,
        };
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("splats"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_splat"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleStrip,
                ..Default::default()
            },
            // Hidden behind meshes, but writing no depth themselves.
            depth_stencil: Some(wgpu::DepthStencilState {
                format: DEPTH_FORMAT,
                depth_write_enabled: Some(false),
                depth_compare: Some(wgpu::CompareFunction::Less),
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample: wgpu::MultisampleState {
                count: SAMPLE_COUNT,
                ..Default::default()
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_splat"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: Some(wgpu::BlendState {
                        color: blend,
                        alpha: blend,
                    }),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            multiview_mask: None,
            cache: None,
        });
        Self { pipeline, layout }
    }

    /// Uploads a model's splats. Those beyond what the GPU can hold in one
    /// buffer are left out, and the view-dependent colour too if it does
    /// not fit; the returned message says so.
    pub fn upload(&self, device: &wgpu::Device, splats: &Splats) -> (GpuSplats, Option<String>) {
        let limits = device.limits();
        let max_bytes = limits
            .max_storage_buffer_binding_size
            .min(limits.max_buffer_size) as usize;
        let mut note = None;
        let mut count = splats.len();
        let per_splat = std::mem::size_of::<GpuSplat>();
        if count * per_splat > max_bytes {
            count = max_bytes / per_splat;
            note = Some(format!(
                "the GPU can draw {count} of the {} splats",
                splats.len()
            ));
        }
        let k = splats.sh_coefficients();
        let mut sh_words = (k * 3).div_ceil(4);
        if sh_words * 4 * count > max_bytes {
            sh_words = 0;
            note.get_or_insert_with(|| {
                "the splats' colour is drawn the same from every side (too large for the GPU)"
                    .to_owned()
            });
        }

        let data: Vec<GpuSplat> = (0..count)
            .map(|i| {
                let r = Mat3::from_quat(splats.rotations[i]);
                let m = r * Mat3::from_diagonal(splats.scales[i]);
                let cov = m * m.transpose();
                let c = splats.colors[i];
                GpuSplat {
                    position: splats.positions[i].into(),
                    covariance: [
                        cov.x_axis.x,
                        cov.y_axis.x,
                        cov.z_axis.x,
                        cov.y_axis.y,
                        cov.z_axis.y,
                        cov.z_axis.z,
                    ],
                    color: pack_color(c),
                }
            })
            .collect();
        let splat_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("splats"),
            contents: bytemuck::cast_slice(&data),
            usage: wgpu::BufferUsages::STORAGE,
        });
        drop(data);
        let mut sh: Vec<u32> = Vec::new();
        if sh_words > 0 {
            sh = vec![0; sh_words * count];
            let bytes: &mut [u8] = bytemuck::cast_slice_mut(&mut sh);
            for (i, values) in splats.sh.chunks_exact(k * 3).take(count).enumerate() {
                let out = &mut bytes[i * sh_words * 4..];
                for (o, v) in out.iter_mut().zip(values) {
                    *o = *v as u8;
                }
            }
        } else {
            sh.push(0);
        }
        let sh_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("splat colours"),
            contents: bytemuck::cast_slice(&sh),
            usage: wgpu::BufferUsages::STORAGE,
        });
        let order_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("splat order"),
            size: (count.max(1) * 4) as u64,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let uniform_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("splat uniforms"),
            size: std::mem::size_of::<Uniforms>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("splats"),
            layout: &self.layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: uniform_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: splat_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: order_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: sh_buf.as_entire_binding(),
                },
            ],
        });
        let positions: Arc<[Vec3]> = splats.positions[..count].into();
        (
            GpuSplats {
                count: count as u32,
                sh_words: sh_words as u32,
                sh_coefficients: if sh_words > 0 { k as u32 } else { 0 },
                sh_scale: splats.sh_scale,
                antialiased: splats.antialiased,
                uniform_buf,
                order_buf,
                bind_group,
                sorter: Sorter::new(positions),
                sorted_for: None,
                _buffers: (splat_buf, sh_buf),
            },
            note,
        )
    }

    /// Draws the splats into the scene pass (after everything else).
    #[allow(clippy::too_many_arguments)]
    pub fn draw(
        &self,
        queue: &wgpu::Queue,
        pass: &mut wgpu::RenderPass,
        splats: &GpuSplats,
        view: Mat4,
        proj: Mat4,
        eye: Vec3,
        viewport: [f32; 4],
        exposure: f32,
    ) {
        if splats.count == 0 || splats.sorted_for.is_none() {
            return;
        }
        let uniforms = Uniforms {
            view: view.to_cols_array_2d(),
            proj: proj.to_cols_array_2d(),
            eye: eye.extend(1.0).into(),
            viewport: [viewport[2], viewport[3], 0.0, 0.0],
            params: [
                splats.sh_words,
                splats.sh_coefficients,
                splats.antialiased as u32,
                0,
            ],
            // The shader's unpack4x8snorm already divides by 127.
            factors: [splats.sh_scale, exposure, 0.0, 0.0],
        };
        queue.write_buffer(&splats.uniform_buf, 0, bytemuck::bytes_of(&uniforms));
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &splats.bind_group, &[]);
        pass.draw(0..4, 0..splats.count);
    }
}

/// A splat's colour as the shader reads it: the base colour may go past
/// 0..1 (the view-dependent part brings it back), so it is kept as
/// `(v + 1.5) / 4`; opacity as is.
fn pack_color(c: Vec4) -> [u32; 2] {
    let unorm = |v: f32| (v.clamp(0.0, 1.0) * 65535.0).round() as u32;
    let rgb = |v: f32| unorm((v + 1.5) / 4.0);
    [rgb(c.x) | (rgb(c.y) << 16), rgb(c.z) | (unorm(c.w) << 16)]
}

/// A model's splats on the GPU.
pub struct GpuSplats {
    pub count: u32,
    sh_words: u32,
    sh_coefficients: u32,
    sh_scale: f32,
    antialiased: bool,
    uniform_buf: wgpu::Buffer,
    order_buf: wgpu::Buffer,
    bind_group: wgpu::BindGroup,
    sorter: Sorter,
    /// The view (see [`depth_row`]) the uploaded order is for.
    sorted_for: Option<Vec4>,
    _buffers: (wgpu::Buffer, wgpu::Buffer),
}

/// What [`mv_core::splat::sort_back_to_front`] needs of a view: the
/// distance in front of the eye as a function of the position.
pub fn depth_row(view: &Mat4) -> Vec4 {
    -view.row(2)
}

impl GpuSplats {
    /// Brings the drawing order up to date for `view`: takes a finished
    /// sort and asks for a new one if the view changed. With `wait` (or
    /// before the first order), sorts right away instead, so the next frame
    /// is drawn in the right order (screenshots, copying the view).
    pub fn update(&mut self, queue: &wgpu::Queue, view: &Mat4, wait: bool) {
        let want = depth_row(view);
        if let Some((key, order)) = self.sorter.take() {
            queue.write_buffer(&self.order_buf, 0, bytemuck::cast_slice(&order));
            self.sorted_for = Some(key);
        }
        if self.sorted_for.is_some_and(|k| same_view(k, want)) {
            return;
        }
        if wait || self.sorted_for.is_none() {
            let order = self.sorter.sort_now(want);
            queue.write_buffer(&self.order_buf, 0, bytemuck::cast_slice(&order));
            self.sorted_for = Some(want);
        } else {
            self.sorter.request(want);
        }
    }
}

fn same_view(a: Vec4, b: Vec4) -> bool {
    (a - b).abs().max_element() <= 1e-6 * (1.0 + a.w.abs().max(b.w.abs()))
}

/// Sorts splats back to front for a view.
struct Sorter {
    positions: Arc<[Vec3]>,
    /// The view last asked for and not yet delivered.
    #[cfg(not(target_arch = "wasm32"))]
    pending: Option<Vec4>,
    #[cfg(not(target_arch = "wasm32"))]
    worker: Option<Worker>,
    /// The browser sorts as soon as asked; the result waits here.
    #[cfg(target_arch = "wasm32")]
    done: Option<(Vec4, Vec<u32>)>,
}

#[cfg(not(target_arch = "wasm32"))]
struct Worker {
    requests: std::sync::mpsc::Sender<Vec4>,
    results: std::sync::mpsc::Receiver<(Vec4, Vec<u32>)>,
}

impl Sorter {
    fn new(positions: Arc<[Vec3]>) -> Self {
        Self {
            positions,
            #[cfg(not(target_arch = "wasm32"))]
            pending: None,
            #[cfg(not(target_arch = "wasm32"))]
            worker: None,
            #[cfg(target_arch = "wasm32")]
            done: None,
        }
    }

    fn sort_now(&mut self, view: Vec4) -> Vec<u32> {
        let mut order = Vec::new();
        mv_core::splat::sort_back_to_front(&self.positions, view, &mut order);
        order
    }

    #[cfg(target_arch = "wasm32")]
    fn request(&mut self, view: Vec4) {
        let order = self.sort_now(view);
        self.done = Some((view, order));
    }

    #[cfg(target_arch = "wasm32")]
    fn take(&mut self) -> Option<(Vec4, Vec<u32>)> {
        self.done.take()
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn request(&mut self, view: Vec4) {
        if self.pending.is_some_and(|p| same_view(p, view)) {
            return;
        }
        let worker = self.worker.get_or_insert_with(|| {
            let (requests, inbox) = std::sync::mpsc::channel::<Vec4>();
            let (outbox, results) = std::sync::mpsc::channel();
            let positions = self.positions.clone();
            std::thread::Builder::new()
                .name("splat sort".into())
                .spawn(move || {
                    while let Ok(mut view) = inbox.recv() {
                        // Only the latest view matters.
                        while let Ok(newer) = inbox.try_recv() {
                            view = newer;
                        }
                        let mut order = Vec::new();
                        mv_core::splat::sort_back_to_front(&positions, view, &mut order);
                        if outbox.send((view, order)).is_err() {
                            break;
                        }
                    }
                })
                .expect("cannot start the splat sorting thread");
            Worker { requests, results }
        });
        if worker.requests.send(view).is_ok() {
            self.pending = Some(view);
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn take(&mut self) -> Option<(Vec4, Vec<u32>)> {
        let worker = self.worker.as_ref()?;
        let mut latest = None;
        while let Ok(result) = worker.results.try_recv() {
            latest = Some(result);
        }
        if let (Some((key, _)), Some(p)) = (&latest, self.pending)
            && same_view(*key, p)
        {
            self.pending = None;
        }
        latest
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn shader_is_valid() {
        let source = include_str!("splat.wgsl");
        let module = naga::front::wgsl::parse_str(source)
            .unwrap_or_else(|e| panic!("{}", e.emit_to_string(source)));
        naga::valid::Validator::new(
            naga::valid::ValidationFlags::all(),
            naga::valid::Capabilities::empty(),
        )
        .validate(&module)
        .unwrap_or_else(|e| panic!("{}", e.emit_to_string(source)));
    }

    #[test]
    fn uniforms_match_the_shader() {
        // view, proj (64 each) and four vec4s.
        assert_eq!(std::mem::size_of::<super::Uniforms>(), 64 * 2 + 16 * 4);
        assert_eq!(std::mem::size_of::<super::GpuSplat>(), 44);
    }
}
