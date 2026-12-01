//! wgpu renderer for loaded models: uploads a [`Prepared`] model and draws it
//! with MSAA into any colour target (the window surface or an offscreen
//! texture for screenshots).

use std::collections::HashMap;

use bytemuck::{Pod, Zeroable};
use glam::{Mat4, Vec3, Vec4};
use mv_core::anim::{self, Pose};
use mv_core::{AlphaMode, Material, Sampler, Scene, TexRef, Wrap};
use wgpu::util::DeviceExt;

use crate::camera::OrbitCamera;
use crate::prepare::Prepared;
use crate::splats::{GpuSplats, SplatPipeline};

pub const SAMPLE_COUNT: u32 = 4;
pub const DEPTH_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;
/// Width and height of the key light's shadow map.
const SHADOW_SIZE: u32 = 2048;
/// Opacity of the model's shadow on the ground at its darkest.
const GROUND_SHADOW: f32 = 0.5;
/// File lights used at most (the rest are left out).
pub const MAX_LIGHTS: usize = 16;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SkeletonMode {
    Off,
    /// Joints and bones.
    Bones,
    /// Joints, bones and the joints' names.
    Names,
}

impl SkeletonMode {
    /// The next state for B: off, bones, bones and names, off again;
    /// without `allow_off`, bones and names only.
    pub fn next(self, allow_off: bool) -> SkeletonMode {
        match self {
            SkeletonMode::Off => SkeletonMode::Bones,
            SkeletonMode::Bones => SkeletonMode::Names,
            SkeletonMode::Names if allow_off => SkeletonMode::Off,
            SkeletonMode::Names => SkeletonMode::Bones,
        }
    }

    /// What is shown: never off when `forced` (an animation-only file).
    pub fn shown(self, forced: bool) -> SkeletonMode {
        if forced && self == SkeletonMode::Off {
            SkeletonMode::Names
        } else {
            self
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shading {
    Shaded,
    BaseColor,
    Normals,
    /// A checkerboard from the first UV set, for stretching and seams.
    UvChecker,
}

/// What one frame drew.
#[derive(Debug, Clone, Copy, Default)]
pub struct FrameStats {
    /// Draw calls of the scene pass (model, grid, wireframe overlay).
    pub draw_calls: u32,
    /// Triangles and vertices of the model's draws (once, not counting the
    /// wireframe overlay).
    pub triangles: u64,
    pub vertices: u64,
    /// Gaussian splats drawn.
    pub splats: u64,
}

/// User-visible render settings. The window saves them between runs
/// (`prefs::save_view`); screenshot mode uses the defaults and its flags.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Settings {
    pub shading: Shading,
    pub lighting: bool,
    /// The key light casts shadows on the model and the ground (with
    /// lighting on, in the Shaded view).
    pub shadows: bool,
    pub wireframe: bool,
    pub grid: bool,
    /// The debug view: the materials or textures list (picking an entry
    /// highlights where it is used), or draw call colours. One at a time.
    pub debug: DebugView,
    /// The skeleton overlay of skinned models (drawn by the UI over the
    /// view).
    pub skeleton: SkeletonMode,
    /// Wait for the display's refresh when presenting (the window only;
    /// the renderer itself ignores it).
    pub vsync: bool,
    /// Reload the model when its file changes (the window only).
    pub auto_reload: bool,
    /// Light the model with the file's own lights (`KHR_lights_punctual`)
    /// instead of the viewer's key light, when it has any.
    pub file_lights: bool,
    /// Ambient light and reflections from the environment image (else a
    /// plain sky-and-ground gradient).
    pub environment: bool,
    /// Exposure in stops (EV): 0 as is, +1 twice as bright.
    pub exposure: f32,
    /// Draw the environment behind the model (with `environment`); else
    /// the plain background colour.
    pub environment_background: bool,
    /// Linear RGB.
    pub background: [f32; 3],
    /// Fly mode (F): WASD move through the scene and dragging looks
    /// around. Not saved: the viewer always starts orbiting.
    pub fly: bool,
}

/// The debug views (M, T, D); one at a time.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DebugView {
    Off,
    /// The materials list.
    Materials,
    /// The textures list.
    Textures,
    /// Each draw call in its own colour, whatever the shading.
    DrawCalls,
}

impl DebugView {
    /// `view` turned on (replacing any other), or off if it was on.
    pub fn toggle(self, view: DebugView) -> DebugView {
        if self == view { DebugView::Off } else { view }
    }
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            shading: Shading::Shaded,
            lighting: true,
            shadows: true,
            wireframe: false,
            grid: true,
            debug: DebugView::Off,
            skeleton: SkeletonMode::Off,
            vsync: true,
            auto_reload: true,
            file_lights: false,
            environment: true,
            exposure: 0.0,
            environment_background: true,
            background: [0.045, 0.05, 0.06],
            fly: false,
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Vertex {
    position: [f32; 3],
    normal: [f32; 3],
    tangent: [f32; 4],
    uv0: [f32; 2],
    uv1: [f32; 2],
    color: [f32; 4],
    /// Skin weights and joint indices (zero when not skinned).
    weights: [f32; 4],
    joints: [u16; 4],
}

const VERTEX_ATTRIBUTES: [wgpu::VertexAttribute; 8] = wgpu::vertex_attr_array![
    0 => Float32x3, 1 => Float32x3, 2 => Float32x4, 3 => Float32x2, 4 => Float32x2, 5 => Float32x4,
    6 => Float32x4, 7 => Uint16x4
];

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Globals {
    view_proj: [[f32; 4]; 4],
    eye: [f32; 4],
    light_dir: [f32; 4],
    light_color: [f32; 4],
    sky: [f32; 4],
    ground: [f32; 4],
    mode: [u32; 4],
    grid: [f32; 4],
    grid_color: [f32; 4],
    grid_center: [f32; 4],
    light_view_proj: [[f32; 4]; 4],
    /// x: shadow map texel in world units, y: ground shadow opacity.
    shadow: [f32; 4],
    /// x: 1 = highlight the draws flagged in the draw group's
    /// `highlighted` buffer, y: 1 = draw call colours.
    debug: [u32; 4],
    /// x: exposure factor, y: 1 = environment lighting, z: the reflection
    /// map's last level.
    env: [f32; 4],
    /// The environment's diffuse light (SH, rgb).
    sh: [[f32; 4]; 9],
    /// Clip space back to world space (for the background's directions).
    inv_view_proj: [[f32; 4]; 4],
}

/// One of the file's lights in world space, as the shader reads it.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable, Debug, PartialEq)]
pub struct GpuLight {
    /// xyz position; w: 0 directional, 1 point, 2 spot.
    position: [f32; 4],
    /// xyz the direction the light shines; w: range (0: none).
    direction: [f32; 4],
    /// rgb colour times intensity.
    color: [f32; 4],
    /// Spot cone: x scale, y offset (KHR_lights_punctual's formula).
    cone: [f32; 4],
}

impl GpuLight {
    /// A light placed by its node's world transform `world`.
    fn new(light: &mv_core::Light, world: Mat4) -> GpuLight {
        let position = world.transform_point3(Vec3::ZERO);
        let direction = (-world.transform_vector3(Vec3::Z)).normalize_or(Vec3::NEG_Z);
        let (kind, cone) = match light.kind {
            mv_core::LightKind::Directional => (0.0, [0.0; 4]),
            mv_core::LightKind::Point => (1.0, [0.0; 4]),
            mv_core::LightKind::Spot { inner, outer } => {
                let scale = 1.0 / (inner.cos() - outer.cos()).max(1e-3);
                (2.0, [scale, -outer.cos() * scale, 0.0, 0.0])
            }
        };
        GpuLight {
            position: position.extend(kind).into(),
            direction: direction.extend(light.range.unwrap_or(0.0)).into(),
            color: (light.color * light.intensity).extend(0.0).into(),
            cone,
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct DrawUniform {
    model: [[f32; 4]; 4],
    normal: [[f32; 4]; 4],
    /// x: 1 when skinned, y: first joint matrix of the skin, z: the draw's
    /// index (its debug colour), w: its material.
    skin: [u32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct MaterialUniform {
    base_color: [f32; 4],
    emissive: [f32; 4],
    params: [f32; 4],
    flags: [u32; 4],
    uv_sets: [u32; 4],
    uv_sets2: [u32; 4],
    base_tf: [[f32; 4]; 2],
    mr_tf: [[f32; 4]; 2],
    em_tf: [[f32; 4]; 2],
    /// Dielectric reflectance at normal incidence (rgb).
    specular_f0: [f32; 4],
}

/// Pipeline variants: blending, culling and winding differ per draw.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct PipelineKey {
    blend: bool,
    cull: bool,
    /// Mirrored instances (negative determinant) flip the winding.
    clockwise: bool,
    wire: bool,
    /// The highlighted material's parts hidden behind others, see-through.
    xray: bool,
}

const WIRE: PipelineKey = PipelineKey {
    blend: false,
    cull: false,
    clockwise: false,
    wire: true,
    xray: false,
};
const XRAY: PipelineKey = PipelineKey {
    blend: false,
    cull: false,
    clockwise: false,
    wire: false,
    xray: true,
};

struct Targets {
    size: (u32, u32),
    msaa: wgpu::TextureView,
    depth: wgpu::TextureView,
}

pub struct Renderer {
    format: wgpu::TextureFormat,
    shader: wgpu::ShaderModule,
    pipeline_layout: wgpu::PipelineLayout,
    material_layout: wgpu::BindGroupLayout,
    draw_layout: wgpu::BindGroupLayout,
    globals_buf: wgpu::Buffer,
    /// The file's lights, [`MAX_LIGHTS`] slots.
    lights_buf: wgpu::Buffer,
    globals_bg: wgpu::BindGroup,
    grid_pipeline: wgpu::RenderPipeline,
    /// The model's shadow on the ground plane.
    ground_pipeline: wgpu::RenderPipeline,
    /// The environment behind everything.
    background_pipeline: wgpu::RenderPipeline,
    pipelines: HashMap<PipelineKey, wgpu::RenderPipeline>,
    /// Shadow pass: depth only (opaque), and with an alpha test (masked
    /// and blended materials).
    shadow_opaque: wgpu::RenderPipeline,
    shadow_alpha: wgpu::RenderPipeline,
    shadow_view: wgpu::TextureView,
    shadow_sampler: wgpu::Sampler,
    shadow_layout: wgpu::BindGroupLayout,
    /// The shadow map and the environment (group 3).
    shadow_bg: wgpu::BindGroup,
    /// The environment: reflection levels, BRDF table, sampler, diffuse SH.
    env_view: wgpu::TextureView,
    env_levels: usize,
    /// The environment is prepared (until then the plain gradient lights).
    env_ready: bool,
    lut_view: wgpu::TextureView,
    env_sampler: wgpu::Sampler,
    env_sh: [Vec3; 9],
    /// Fills the ground shadow pipeline's unused groups 1 and 2.
    empty_bg: wgpu::BindGroup,
    targets: Option<Targets>,
    white: wgpu::Texture,
    flat_normal: wgpu::Texture,
    /// The GPU draws triangles as outlines (`POLYGON_MODE_LINE`) for the
    /// wireframe; without it (WebGPU), each primitive gets a line list of
    /// its triangles' edges instead.
    polygon_lines: bool,
    splats: SplatPipeline,
}

/// One primitive's GPU buffers.
struct GpuPrimitive {
    vertices: wgpu::Buffer,
    indices: wgpu::Buffer,
    index_count: u32,
    /// The triangles' edges as a line list, for the wireframe where the
    /// GPU cannot draw outlines (see `Renderer::polygon_lines`).
    edges: Option<wgpu::Buffer>,
    vertex_count: u32,
    /// Stored vertices of a primitive with morph targets, to rebuild the
    /// buffer from when the weights change; and the weights last applied.
    morph_base: Option<Vec<Vertex>>,
    morph_applied: Vec<f32>,
}

struct GpuDraw {
    primitive: usize,
    /// Which instance and which of its mesh's primitives this draws.
    instance: usize,
    mesh_primitive: usize,
    material: usize,
    /// Byte offset into the draw uniform buffer.
    offset: u32,
    key_blend: bool,
    /// Masked or blended: the shadow pass tests alpha.
    alpha_test: bool,
    cull: bool,
    clockwise: bool,
    /// World-space centre, for sorting transparent draws.
    center: Vec3,
}

/// A model uploaded to the GPU.
pub struct GpuScene {
    primitives: Vec<GpuPrimitive>,
    materials: Vec<wgpu::BindGroup>,
    draws: Vec<GpuDraw>,
    draw_bg: wgpu::BindGroup,
    draw_buf: wgpu::Buffer,
    /// Stride of one draw's uniforms in `draw_buf`.
    draw_stride: usize,
    joint_buf: wgpu::Buffer,
    /// One u32 per draw: 1 when highlighted. Written by `render`.
    highlight_buf: wgpu::Buffer,
    /// Index of each skin's first matrix in `joint_buf`.
    skin_bases: Vec<u32>,
    /// The file's lights in the current pose.
    pub lights: Vec<GpuLight>,
    pub bounds: mv_core::Aabb,
    /// The model's Gaussian splats, if it has any.
    pub splats: Option<GpuSplats>,
    /// What could not be uploaded (splats beyond what the GPU holds).
    pub upload_note: Option<String>,
}

impl Renderer {
    pub fn new(device: &wgpu::Device, queue: &wgpu::Queue, format: wgpu::TextureFormat) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("model shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("shader.wgsl").into()),
        });

        let uniform_entry = |binding, dynamic| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Uniform,
                has_dynamic_offset: dynamic,
                min_binding_size: None,
            },
            count: None,
        };
        let globals_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("globals"),
            entries: &[
                uniform_entry(0, false),
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: true },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
            ],
        });
        let draw_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("draw"),
            entries: &[
                uniform_entry(0, true),
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::VERTEX,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: true },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: true },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
            ],
        });
        let mut material_entries = vec![uniform_entry(0, false)];
        for i in 0..5 {
            material_entries.push(wgpu::BindGroupLayoutEntry {
                binding: 1 + i,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable: true },
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
                count: None,
            });
        }
        for i in 0..5 {
            material_entries.push(wgpu::BindGroupLayoutEntry {
                binding: 6 + i,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                count: None,
            });
        }
        let material_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("material"),
            entries: &material_entries,
        });
        // The shadow map, read by the model and ground passes (group 3);
        // the shadow pass that writes it leaves group 3 out.
        let shadow_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("shadow map"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Depth,
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Comparison),
                    count: None,
                },
                // The environment's reflection levels and the BRDF table.
                float_texture(2),
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
                float_texture(4),
            ],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("model"),
            bind_group_layouts: &[
                Some(&globals_layout),
                Some(&draw_layout),
                Some(&material_layout),
                Some(&shadow_layout),
            ],
            immediate_size: 0,
        });
        let shadow_pass_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("shadow pass"),
            bind_group_layouts: &[
                Some(&globals_layout),
                Some(&draw_layout),
                Some(&material_layout),
            ],
            immediate_size: 0,
        });
        // Groups 1 and 2 are unused by the ground shadow; they get an empty
        // layout, not `None` (with gaps, DX12 read the shadow map as zeros).
        let empty_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("empty"),
            entries: &[],
        });
        let empty_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("empty"),
            layout: &empty_layout,
            entries: &[],
        });
        let ground_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("ground shadow"),
            bind_group_layouts: &[
                Some(&globals_layout),
                Some(&empty_layout),
                Some(&empty_layout),
                Some(&shadow_layout),
            ],
            immediate_size: 0,
        });

        let shadow_view = device
            .create_texture(&wgpu::TextureDescriptor {
                label: Some("shadow map"),
                size: wgpu::Extent3d {
                    width: SHADOW_SIZE,
                    height: SHADOW_SIZE,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: DEPTH_FORMAT,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                    | wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            })
            .create_view(&Default::default());
        // Lit where the point is no farther from the light than the
        // nearest caster; linear filtering blends four such tests.
        let shadow_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("shadow map"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            compare: Some(wgpu::CompareFunction::LessEqual),
            ..Default::default()
        });
        let env_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("environment"),
            address_mode_u: wgpu::AddressMode::Repeat,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            ..Default::default()
        });
        let lut_view = upload_lut(device, queue);
        // The studio takes a moment to prepare: the window does it on a
        // worker thread and calls `set_environment`.
        let studio = crate::env::placeholder();
        let env_view = upload_env(device, queue, &studio);
        let shadow_bg = group3(
            device,
            &shadow_layout,
            &shadow_view,
            &shadow_sampler,
            &env_view,
            &env_sampler,
            &lut_view,
        );
        let shadow_pipeline = |alpha_test: bool| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("shadow pass"),
                layout: Some(&shadow_pass_layout),
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some("vs_shadow"),
                    compilation_options: Default::default(),
                    buffers: &[Some(wgpu::VertexBufferLayout {
                        array_stride: std::mem::size_of::<Vertex>() as u64,
                        step_mode: wgpu::VertexStepMode::Vertex,
                        attributes: &VERTEX_ATTRIBUTES,
                    })],
                },
                // Both faces cast: single-sided and open meshes too.
                primitive: wgpu::PrimitiveState::default(),
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: DEPTH_FORMAT,
                    depth_write_enabled: Some(true),
                    depth_compare: Some(wgpu::CompareFunction::Less),
                    stencil: Default::default(),
                    // Keeps lit surfaces from shadowing themselves (acne),
                    // more where they face away from the light.
                    bias: wgpu::DepthBiasState {
                        constant: 2,
                        slope_scale: 2.0,
                        clamp: 0.0,
                    },
                }),
                multisample: Default::default(),
                fragment: alpha_test.then(|| wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some("fs_shadow"),
                    compilation_options: Default::default(),
                    targets: &[],
                }),
                multiview_mask: None,
                cache: None,
            })
        };
        let shadow_opaque = shadow_pipeline(false);
        let shadow_alpha = shadow_pipeline(true);

        let globals_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("globals"),
            size: std::mem::size_of::<Globals>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let lights_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("file lights"),
            size: (MAX_LIGHTS * std::mem::size_of::<GpuLight>()) as u64,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let globals_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("globals"),
            layout: &globals_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: globals_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: lights_buf.as_entire_binding(),
                },
            ],
        });

        let grid_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("grid"),
            bind_group_layouts: &[Some(&globals_layout)],
            immediate_size: 0,
        });
        // The grid and the ground shadow: the same quad on the ground plane,
        // blended over the scene without writing depth.
        let ground_quad = |layout: &wgpu::PipelineLayout, fragment: &str| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(fragment),
                layout: Some(layout),
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some("vs_grid"),
                    compilation_options: Default::default(),
                    buffers: &[],
                },
                primitive: wgpu::PrimitiveState::default(),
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
                    entry_point: Some(fragment),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format,
                        blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                }),
                multiview_mask: None,
                cache: None,
            })
        };
        let grid_pipeline = ground_quad(&grid_layout, "fs_grid");
        let ground_pipeline = ground_quad(&ground_layout, "fs_ground");
        // One triangle over the view, behind everything, writing no depth.
        let background_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("environment background"),
            layout: Some(&ground_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_background"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: Some(wgpu::DepthStencilState {
                format: DEPTH_FORMAT,
                depth_write_enabled: Some(false),
                depth_compare: Some(wgpu::CompareFunction::Always),
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample: wgpu::MultisampleState {
                count: SAMPLE_COUNT,
                ..Default::default()
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_background"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            multiview_mask: None,
            cache: None,
        });

        let white = solid_texture(device, queue, [255, 255, 255, 255]);
        let flat_normal = solid_texture(device, queue, [128, 128, 255, 255]);

        Self {
            format,
            shader,
            pipeline_layout,
            material_layout,
            draw_layout,
            globals_buf,
            lights_buf,
            globals_bg,
            grid_pipeline,
            ground_pipeline,
            background_pipeline,
            pipelines: HashMap::new(),
            shadow_opaque,
            shadow_alpha,
            shadow_view,
            shadow_sampler,
            shadow_layout,
            shadow_bg,
            env_view,
            env_levels: studio.levels.len(),
            env_ready: false,
            lut_view,
            env_sampler,
            env_sh: studio.sh,
            empty_bg,
            targets: None,
            white,
            flat_normal,
            polygon_lines: device
                .features()
                .contains(wgpu::Features::POLYGON_MODE_LINE),
            splats: SplatPipeline::new(device, format),
        }
    }

    /// Lights with a new environment (built-in studio or a loaded image).
    pub fn set_environment(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        env: &crate::env::Prepared,
    ) {
        self.env_view = upload_env(device, queue, env);
        self.env_levels = env.levels.len();
        self.env_sh = env.sh;
        self.env_ready = true;
        self.shadow_bg = group3(
            device,
            &self.shadow_layout,
            &self.shadow_view,
            &self.shadow_sampler,
            &self.env_view,
            &self.env_sampler,
            &self.lut_view,
        );
    }

    /// The colour format this renderer draws to.
    #[cfg_attr(target_arch = "wasm32", allow(dead_code))]
    pub fn format(&self) -> wgpu::TextureFormat {
        self.format
    }

    fn pipeline(&mut self, device: &wgpu::Device, key: PipelineKey) -> &wgpu::RenderPipeline {
        // The wireframe as a line list (no depth bias on lines: the vertex
        // shader pulls them forward instead).
        let lines = key.wire && !self.polygon_lines;
        self.pipelines.entry(key).or_insert_with(|| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("model"),
                layout: Some(&self.pipeline_layout),
                vertex: wgpu::VertexState {
                    module: &self.shader,
                    entry_point: Some(if lines { "vs_wire_lines" } else { "vs_main" }),
                    compilation_options: Default::default(),
                    buffers: &[Some(wgpu::VertexBufferLayout {
                        array_stride: std::mem::size_of::<Vertex>() as u64,
                        step_mode: wgpu::VertexStepMode::Vertex,
                        attributes: &VERTEX_ATTRIBUTES,
                    })],
                },
                primitive: wgpu::PrimitiveState {
                    topology: if lines {
                        wgpu::PrimitiveTopology::LineList
                    } else {
                        wgpu::PrimitiveTopology::TriangleList
                    },
                    front_face: if key.clockwise {
                        wgpu::FrontFace::Cw
                    } else {
                        wgpu::FrontFace::Ccw
                    },
                    cull_mode: (key.cull && !key.xray).then_some(wgpu::Face::Back),
                    polygon_mode: if key.wire && !lines {
                        wgpu::PolygonMode::Line
                    } else {
                        wgpu::PolygonMode::Fill
                    },
                    ..Default::default()
                },
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: DEPTH_FORMAT,
                    depth_write_enabled: Some(!key.blend && !key.wire && !key.xray),
                    depth_compare: Some(if key.xray {
                        // Only where something else is in front.
                        wgpu::CompareFunction::Greater
                    } else if key.wire {
                        wgpu::CompareFunction::LessEqual
                    } else {
                        wgpu::CompareFunction::Less
                    }),
                    stencil: Default::default(),
                    bias: if key.wire && !lines {
                        wgpu::DepthBiasState {
                            constant: -4,
                            slope_scale: -1.0,
                            clamp: 0.0,
                        }
                    } else {
                        Default::default()
                    },
                }),
                multisample: wgpu::MultisampleState {
                    count: SAMPLE_COUNT,
                    ..Default::default()
                },
                fragment: Some(wgpu::FragmentState {
                    module: &self.shader,
                    entry_point: Some(if key.xray {
                        "fs_xray"
                    } else if key.wire {
                        "fs_wire"
                    } else {
                        "fs_main"
                    }),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: self.format,
                        blend: (key.blend || key.xray).then_some(wgpu::BlendState::ALPHA_BLENDING),
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                }),
                multiview_mask: None,
                cache: None,
            })
        })
    }

    /// Uploads a prepared model.
    pub fn upload(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        prepared: &Prepared,
    ) -> GpuScene {
        let scene = &prepared.scene;

        // Textures: stored as Rgba8Unorm with an sRGB view format, so one
        // image can serve both colour and data slots.
        let images: Vec<Option<wgpu::Texture>> = prepared
            .mips
            .iter()
            .map(|chain| {
                let chain = chain.as_ref()?;
                let texture = device.create_texture(&wgpu::TextureDescriptor {
                    label: Some("model texture"),
                    size: wgpu::Extent3d {
                        width: chain.width,
                        height: chain.height,
                        depth_or_array_layers: 1,
                    },
                    mip_level_count: chain.levels.len() as u32,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format: wgpu::TextureFormat::Rgba8Unorm,
                    usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                    view_formats: &[wgpu::TextureFormat::Rgba8UnormSrgb],
                });
                for (level, data) in chain.levels.iter().enumerate() {
                    let w = (chain.width >> level).max(1);
                    let h = (chain.height >> level).max(1);
                    queue.write_texture(
                        wgpu::TexelCopyTextureInfo {
                            texture: &texture,
                            mip_level: level as u32,
                            origin: wgpu::Origin3d::ZERO,
                            aspect: wgpu::TextureAspect::All,
                        },
                        data,
                        wgpu::TexelCopyBufferLayout {
                            offset: 0,
                            bytes_per_row: Some(w * 4),
                            rows_per_image: Some(h),
                        },
                        wgpu::Extent3d {
                            width: w,
                            height: h,
                            depth_or_array_layers: 1,
                        },
                    );
                }
                Some(texture)
            })
            .collect();

        let mut samplers: HashMap<(Wrap, Wrap, bool), wgpu::Sampler> = HashMap::new();
        let mut sampler_for = |s: &Sampler| {
            samplers
                .entry((s.wrap_u, s.wrap_v, s.nearest))
                .or_insert_with(|| make_sampler(device, s))
                .clone()
        };
        let default_sampler = sampler_for(&Sampler::default());

        // Resolves a material texture slot to (view, sampler), or the fallback.
        let mut slot = |tex: &Option<TexRef>, srgb: bool, fallback: &wgpu::Texture| {
            let format = srgb.then_some(wgpu::TextureFormat::Rgba8UnormSrgb);
            let found = tex.as_ref().and_then(|r| {
                let t = scene.textures.get(r.texture)?;
                let texture = images.get(t.image?)?.as_ref()?;
                Some((texture.clone(), sampler_for(&t.sampler)))
            });
            let (texture, sampler) =
                found.unwrap_or_else(|| (fallback.clone(), default_sampler.clone()));
            let view = texture.create_view(&wgpu::TextureViewDescriptor {
                format: format.or(Some(wgpu::TextureFormat::Rgba8Unorm)),
                ..Default::default()
            });
            (view, sampler)
        };

        let mut materials: Vec<&Material> = scene.materials.iter().collect();
        materials.push(&mv_core::DEFAULT_MATERIAL);
        let material_bgs: Vec<wgpu::BindGroup> = materials
            .iter()
            .map(|m| {
                let uniform = material_uniform(m);
                let buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("material"),
                    contents: bytemuck::bytes_of(&uniform),
                    usage: wgpu::BufferUsages::UNIFORM,
                });
                let slots = [
                    slot(&m.base_color_texture, true, &self.white),
                    slot(&m.metallic_roughness_texture, false, &self.white),
                    slot(&m.normal_texture, false, &self.flat_normal),
                    slot(&m.occlusion_texture, false, &self.white),
                    slot(&m.emissive_texture, true, &self.white),
                ];
                let mut entries = vec![wgpu::BindGroupEntry {
                    binding: 0,
                    resource: buf.as_entire_binding(),
                }];
                for (i, (view, _)) in slots.iter().enumerate() {
                    entries.push(wgpu::BindGroupEntry {
                        binding: 1 + i as u32,
                        resource: wgpu::BindingResource::TextureView(view),
                    });
                }
                for (i, (_, sampler)) in slots.iter().enumerate() {
                    entries.push(wgpu::BindGroupEntry {
                        binding: 6 + i as u32,
                        resource: wgpu::BindingResource::Sampler(sampler),
                    });
                }
                device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("material"),
                    layout: &self.material_layout,
                    entries: &entries,
                })
            })
            .collect();
        let default_material = materials.len() - 1;

        // Geometry: one buffer pair per primitive, indexed by (mesh, primitive).
        let mut primitives = Vec::new();
        let mut prim_index: Vec<Vec<usize>> = Vec::new();
        for mesh in &scene.meshes {
            let mut ids = Vec::new();
            for p in &mesh.primitives {
                let vertices = vertices_of(p, None);
                let morphs = !p.targets.is_empty();
                ids.push(primitives.len());
                primitives.push(GpuPrimitive {
                    vertices: device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                        label: Some("vertices"),
                        contents: bytemuck::cast_slice(&vertices),
                        usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                    }),
                    indices: device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                        label: Some("indices"),
                        contents: bytemuck::cast_slice(&p.indices),
                        usage: wgpu::BufferUsages::INDEX,
                    }),
                    index_count: p.indices.len() as u32,
                    edges: (!self.polygon_lines).then(|| {
                        device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                            label: Some("edges"),
                            contents: bytemuck::cast_slice(&edge_list(&p.indices)),
                            usage: wgpu::BufferUsages::INDEX,
                        })
                    }),
                    vertex_count: p.positions.len() as u32,
                    morph_base: morphs.then_some(vertices),
                    morph_applied: Vec::new(),
                });
            }
            prim_index.push(ids);
        }

        // Draws: every primitive of every instance, with its own uniform
        // slot; `update` fills the uniforms for a pose.
        let draw_stride = device.limits().min_uniform_buffer_offset_alignment.max(256) as usize;
        let mut draws = Vec::new();
        for (ii, inst) in scene.instances.iter().enumerate() {
            for (pi, p) in scene.meshes[inst.mesh].primitives.iter().enumerate() {
                let material_idx = p.material.filter(|&i| i < scene.materials.len());
                let m = material_idx.map_or(&mv_core::DEFAULT_MATERIAL, |i| &scene.materials[i]);
                draws.push(GpuDraw {
                    primitive: prim_index[inst.mesh][pi],
                    instance: ii,
                    mesh_primitive: pi,
                    material: material_idx.unwrap_or(default_material),
                    offset: (draws.len() * draw_stride) as u32,
                    key_blend: m.alpha_mode == AlphaMode::Blend,
                    alpha_test: m.alpha_mode != AlphaMode::Opaque,
                    cull: !m.double_sided,
                    clockwise: false,
                    center: Vec3::ZERO,
                });
            }
        }
        let draw_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("draw uniforms"),
            size: (draws.len().max(1) * draw_stride) as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let mut skin_bases = Vec::new();
        let mut joint_count = 0u32;
        for s in &scene.skins {
            skin_bases.push(joint_count);
            joint_count += s.joints.len() as u32;
        }
        let joint_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("joint matrices"),
            size: (joint_count.max(1) as u64) * 64,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let highlight_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("highlighted draws"),
            size: (draws.len().max(1) * 4) as u64,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let draw_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("draw"),
            layout: &self.draw_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                        buffer: &draw_buf,
                        offset: 0,
                        size: wgpu::BufferSize::new(std::mem::size_of::<DrawUniform>() as u64),
                    }),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: joint_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: highlight_buf.as_entire_binding(),
                },
            ],
        });

        let (splats, upload_note) = match &scene.splats {
            Some(s) => {
                let (gpu, note) = self.splats.upload(device, s);
                (Some(gpu), note)
            }
            None => (None, None),
        };
        let mut gpu = GpuScene {
            primitives,
            materials: material_bgs,
            draws,
            draw_bg,
            draw_buf,
            draw_stride,
            joint_buf,
            highlight_buf,
            skin_bases,
            lights: Vec::new(),
            bounds: scene.bounds,
            splats,
            upload_note,
        };
        gpu.update(queue, scene, &Pose::rest(scene));
        gpu
    }
    fn ensure_targets(&mut self, device: &wgpu::Device, size: (u32, u32)) {
        if self.targets.as_ref().is_some_and(|t| t.size == size) {
            return;
        }
        let extent = wgpu::Extent3d {
            width: size.0.max(1),
            height: size.1.max(1),
            depth_or_array_layers: 1,
        };
        let make = |format, label| {
            device
                .create_texture(&wgpu::TextureDescriptor {
                    label: Some(label),
                    size: extent,
                    mip_level_count: 1,
                    sample_count: SAMPLE_COUNT,
                    dimension: wgpu::TextureDimension::D2,
                    format,
                    usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
                    view_formats: &[],
                })
                .create_view(&Default::default())
        };
        self.targets = Some(Targets {
            size,
            msaa: make(self.format, "msaa colour"),
            depth: make(DEPTH_FORMAT, "depth"),
        });
    }

    /// Draws the scene (or just the background) into `target`, which must
    /// have this renderer's format and the given size. The model is drawn
    /// inside `viewport` (x, y, width, height in pixels); the rest is cleared.
    /// With `highlight` (one flag per draw, in upload order), the flagged
    /// draws stand out and the rest is dimmed.
    #[allow(clippy::too_many_arguments)]
    pub fn render(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        target: &wgpu::TextureView,
        size: (u32, u32),
        viewport: [f32; 4],
        scene: Option<&GpuScene>,
        camera: &OrbitCamera,
        settings: &Settings,
        highlight: Option<&[u32]>,
    ) -> FrameStats {
        self.ensure_targets(device, size);
        let viewport = clamp_viewport(viewport, size);
        let aspect = viewport[2] / viewport[3];
        let view_proj = camera.proj(aspect) * camera.view();
        // The key light stays put in the world while the camera orbits.
        let light_dir = OrbitCamera::key_light();

        let bounds = scene.map(|s| s.bounds).unwrap_or_default();
        let radius = bounds.radius().max(1e-3);
        let cell = 10f32.powf((radius * 0.25).log10().round());

        // The file's lights replace the key light (and its shadow).
        let file_lights = match scene {
            Some(s) if settings.file_lights && settings.lighting && !s.lights.is_empty() => {
                let n = s.lights.len().min(MAX_LIGHTS);
                queue.write_buffer(&self.lights_buf, 0, bytemuck::cast_slice(&s.lights[..n]));
                n as u32
            }
            _ => 0,
        };
        // Shadows follow the key light. Its view is an orthographic box
        // around the model's bounding sphere, with some room for animation
        // to move outside the rest-pose bounds.
        let shadows = scene.is_some()
            && file_lights == 0
            && settings.shadows
            && settings.lighting
            && settings.debug != DebugView::DrawCalls
            && settings.shading == Shading::Shaded;
        let reach = radius * 1.25;
        let light_view_proj = light_view_proj(bounds.center(), light_dir, reach);
        // The ground only catches light from above; fade its shadow out as
        // the light gets low (it also moves with the camera).
        let ground_shadow = if shadows {
            GROUND_SHADOW * smoothstep(0.05, 0.3, light_dir.y)
        } else {
            0.0
        };
        let globals = Globals {
            view_proj: view_proj.to_cols_array_2d(),
            eye: camera.eye().extend(1.0).into(),
            light_dir: light_dir.extend(0.0).into(),
            light_color: [2.6, 2.55, 2.45, 0.0],
            sky: [0.55, 0.57, 0.62, 0.0],
            ground: [0.22, 0.20, 0.18, 0.0],
            mode: [
                match settings.shading {
                    Shading::Shaded => 0,
                    Shading::BaseColor => 1,
                    Shading::Normals => 2,
                    Shading::UvChecker => 3,
                },
                settings.lighting as u32,
                shadows as u32,
                file_lights,
            ],
            grid: [bounds.min.y, cell, radius * 4.0, 0.0],
            grid_color: [0.55, 0.58, 0.62, 1.0],
            grid_center: [bounds.center().x, bounds.center().z, 0.0, 0.0],
            light_view_proj: light_view_proj.to_cols_array_2d(),
            shadow: [2.0 * reach / SHADOW_SIZE as f32, ground_shadow, 0.0, 0.0],
            debug: [
                highlight.is_some() as u32,
                (settings.debug == DebugView::DrawCalls) as u32,
                0,
                0,
            ],
            env: [
                2f32.powf(settings.exposure),
                (settings.environment && self.env_ready) as u32 as f32,
                (self.env_levels.max(1) - 1) as f32,
                0.0,
            ],
            sh: self.env_sh.map(|c| c.extend(0.0).into()),
            inv_view_proj: view_proj.inverse().to_cols_array_2d(),
        };
        queue.write_buffer(&self.globals_buf, 0, bytemuck::bytes_of(&globals));

        // Order: opaque and masked, grid, transparent far-to-near, wireframe.
        let mut order: Vec<&GpuDraw> = Vec::new();
        let mut blended: Vec<(&GpuDraw, f32)> = Vec::new();
        if let Some(scene) = scene {
            let eye = camera.eye();
            for d in &scene.draws {
                if d.key_blend {
                    blended.push((d, d.center.distance_squared(eye)));
                } else {
                    order.push(d);
                }
            }
            blended.sort_by(|a, b| b.1.total_cmp(&a.1));
        }
        // Build every pipeline needed before the pass borrows `self`.
        let mut keys: Vec<PipelineKey> = order
            .iter()
            .chain(blended.iter().map(|(d, _)| d))
            .map(|d| PipelineKey {
                blend: d.key_blend,
                cull: d.cull,
                clockwise: d.clockwise,
                wire: false,
                xray: false,
            })
            .collect();
        let wire = settings.wireframe;
        if wire {
            keys.push(WIRE);
        }
        // The highlighted draws, drawn again where hidden.
        let xray: Vec<&GpuDraw> = match (scene, highlight) {
            (Some(scene), Some(set)) => {
                let mut flags = vec![0u32; scene.draws.len().max(1)];
                for (f, &s) in flags.iter_mut().zip(set) {
                    *f = s;
                }
                queue.write_buffer(&scene.highlight_buf, 0, bytemuck::cast_slice(&flags));
                let lit: Vec<&GpuDraw> = scene
                    .draws
                    .iter()
                    .enumerate()
                    .filter(|(i, _)| flags[*i] != 0)
                    .map(|(_, d)| d)
                    .collect();
                // With nothing else to hide behind, the see-through pass
                // would only show the parts' own insides.
                if lit.len() == scene.draws.len() {
                    Vec::new()
                } else {
                    lit
                }
            }
            _ => Vec::new(),
        };
        if !xray.is_empty() {
            keys.push(XRAY);
        }
        for k in keys {
            self.pipeline(device, k);
        }

        // Shadow pass: every model draw's depth as seen from the light.
        if shadows && let Some(scene) = scene {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("shadow map"),
                color_attachments: &[],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &self.shadow_view,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.0),
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                ..Default::default()
            });
            pass.set_bind_group(0, &self.globals_bg, &[]);
            for d in &scene.draws {
                let p = &scene.primitives[d.primitive];
                pass.set_pipeline(if d.alpha_test {
                    &self.shadow_alpha
                } else {
                    &self.shadow_opaque
                });
                pass.set_bind_group(1, &scene.draw_bg, &[d.offset]);
                pass.set_bind_group(2, &scene.materials[d.material], &[]);
                pass.set_vertex_buffer(0, p.vertices.slice(..));
                pass.set_index_buffer(p.indices.slice(..), wgpu::IndexFormat::Uint32);
                pass.draw_indexed(0..p.index_count, 0, 0..1);
            }
        }

        let targets = self.targets.as_ref().unwrap();
        let [r, g, b] = settings.background;
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("scene"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &targets.msaa,
                depth_slice: None,
                resolve_target: Some(target),
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color {
                        r: r as f64,
                        g: g as f64,
                        b: b as f64,
                        a: 1.0,
                    }),
                    store: wgpu::StoreOp::Discard,
                },
            })],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: &targets.depth,
                depth_ops: Some(wgpu::Operations {
                    load: wgpu::LoadOp::Clear(1.0),
                    store: wgpu::StoreOp::Discard,
                }),
                stencil_ops: None,
            }),
            ..Default::default()
        });
        pass.set_bind_group(0, &self.globals_bg, &[]);
        pass.set_bind_group(3, &self.shadow_bg, &[]);
        pass.set_viewport(viewport[0], viewport[1], viewport[2], viewport[3], 0.0, 1.0);
        if settings.environment && settings.environment_background && self.env_ready {
            pass.set_pipeline(&self.background_pipeline);
            pass.set_bind_group(1, &self.empty_bg, &[]);
            pass.set_bind_group(2, &self.empty_bg, &[]);
            pass.draw(0..3, 0..1);
        }

        let Some(scene) = scene else {
            return FrameStats::default();
        };
        let draw_one =
            |pass: &mut wgpu::RenderPass, d: &GpuDraw, pipeline: &wgpu::RenderPipeline| {
                let p = &scene.primitives[d.primitive];
                pass.set_pipeline(pipeline);
                pass.set_bind_group(1, &scene.draw_bg, &[d.offset]);
                pass.set_bind_group(2, &scene.materials[d.material], &[]);
                pass.set_vertex_buffer(0, p.vertices.slice(..));
                pass.set_index_buffer(p.indices.slice(..), wgpu::IndexFormat::Uint32);
                pass.draw_indexed(0..p.index_count, 0, 0..1);
            };
        let key_of = |d: &GpuDraw| PipelineKey {
            blend: d.key_blend,
            cull: d.cull,
            clockwise: d.clockwise,
            wire: false,
            xray: false,
        };
        for d in &order {
            draw_one(&mut pass, d, &self.pipelines[&key_of(d)]);
        }
        let ground = ground_shadow > 0.0;
        if ground {
            pass.set_pipeline(&self.ground_pipeline);
            pass.set_bind_group(1, &self.empty_bg, &[]);
            pass.set_bind_group(2, &self.empty_bg, &[]);
            pass.draw(0..6, 0..1);
        }
        if settings.grid {
            pass.set_pipeline(&self.grid_pipeline);
            pass.set_bind_group(0, &self.globals_bg, &[]);
            pass.draw(0..6, 0..1);
        }
        for (d, _) in &blended {
            draw_one(&mut pass, d, &self.pipelines[&key_of(d)]);
        }
        let splats = scene.splats.as_ref().map_or(0, |s| s.count);
        if let Some(s) = &scene.splats {
            self.splats.draw(
                queue,
                &mut pass,
                s,
                camera.view(),
                camera.proj(aspect),
                camera.eye(),
                viewport,
                2f32.powf(settings.exposure),
            );
        }
        if wire {
            let pipeline = &self.pipelines[&WIRE];
            for d in order.iter().chain(blended.iter().map(|(d, _)| d)) {
                let p = &scene.primitives[d.primitive];
                match &p.edges {
                    Some(edges) => {
                        pass.set_pipeline(pipeline);
                        pass.set_bind_group(1, &scene.draw_bg, &[d.offset]);
                        pass.set_bind_group(2, &scene.materials[d.material], &[]);
                        pass.set_vertex_buffer(0, p.vertices.slice(..));
                        pass.set_index_buffer(edges.slice(..), wgpu::IndexFormat::Uint32);
                        pass.draw_indexed(0..p.index_count * 2, 0, 0..1);
                    }
                    None => draw_one(&mut pass, d, pipeline),
                }
            }
        }
        if !xray.is_empty() {
            let pipeline = &self.pipelines[&XRAY];
            for d in &xray {
                draw_one(&mut pass, d, pipeline);
            }
        }

        let model_draws = (order.len() + blended.len()) as u32;
        let mut stats = FrameStats {
            draw_calls: model_draws * (1 + wire as u32 + shadows as u32)
                + xray.len() as u32
                + settings.grid as u32
                + ground as u32
                + (splats > 0) as u32,
            splats: splats as u64,
            ..Default::default()
        };
        for d in order.iter().chain(blended.iter().map(|(d, _)| d)) {
            let p = &scene.primitives[d.primitive];
            stats.triangles += (p.index_count / 3) as u64;
            stats.vertices += p.vertex_count as u64;
        }
        stats
    }
}

/// A float texture binding of group 3.
fn float_texture(binding: u32) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::FRAGMENT,
        ty: wgpu::BindingType::Texture {
            sample_type: wgpu::TextureSampleType::Float { filterable: true },
            view_dimension: wgpu::TextureViewDimension::D2,
            multisampled: false,
        },
        count: None,
    }
}

/// Group 3: the shadow map and the environment.
fn group3(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    shadow_view: &wgpu::TextureView,
    shadow_sampler: &wgpu::Sampler,
    env_view: &wgpu::TextureView,
    env_sampler: &wgpu::Sampler,
    lut_view: &wgpu::TextureView,
) -> wgpu::BindGroup {
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("shadow map and environment"),
        layout,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(shadow_view),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::Sampler(shadow_sampler),
            },
            wgpu::BindGroupEntry {
                binding: 2,
                resource: wgpu::BindingResource::TextureView(env_view),
            },
            wgpu::BindGroupEntry {
                binding: 3,
                resource: wgpu::BindingResource::Sampler(env_sampler),
            },
            wgpu::BindGroupEntry {
                binding: 4,
                resource: wgpu::BindingResource::TextureView(lut_view),
            },
        ],
    })
}

/// The environment's reflection levels as one Rgba16Float texture, a level
/// per mip.
/// The edges of a triangle list as a line list: each triangle's three
/// edges (shared edges twice, which draws the same).
fn edge_list(indices: &[u32]) -> Vec<u32> {
    indices
        .as_chunks::<3>()
        .0
        .iter()
        .flat_map(|&[a, b, c]| [a, b, b, c, c, a])
        .collect()
}

fn upload_env(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    env: &crate::env::Prepared,
) -> wgpu::TextureView {
    let first = &env.levels[0];
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("environment"),
        size: wgpu::Extent3d {
            width: first.width as u32,
            height: first.height as u32,
            depth_or_array_layers: 1,
        },
        mip_level_count: env.levels.len() as u32,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba16Float,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    for (mip, level) in env.levels.iter().enumerate() {
        // Mip sizes halve from the first; the blurred levels were made at
        // those sizes.
        let w = (first.width as u32 >> mip).max(1);
        let h = (first.height as u32 >> mip).max(1);
        let mut data = Vec::with_capacity((w * h * 8) as usize);
        for y in 0..h as usize {
            for x in 0..w as usize {
                let t =
                    level.texels[y.min(level.height - 1) * level.width + x.min(level.width - 1)];
                for c in [t.x, t.y, t.z, 1.0] {
                    data.extend_from_slice(&crate::env::f16_bits(c).to_le_bytes());
                }
            }
        }
        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &texture,
                mip_level: mip as u32,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            &data,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(w * 8),
                rows_per_image: Some(h),
            },
            wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
        );
    }
    texture.create_view(&Default::default())
}

/// The split-sum BRDF table as an Rgba16Float texture (scale, bias).
fn upload_lut(device: &wgpu::Device, queue: &wgpu::Queue) -> wgpu::TextureView {
    let n = crate::env::LUT_SIZE as u32;
    let mut data = Vec::new();
    for [s, b] in crate::env::brdf_lut() {
        for c in [s, b, 0.0, 1.0] {
            data.extend_from_slice(&crate::env::f16_bits(c).to_le_bytes());
        }
    }
    device
        .create_texture_with_data(
            queue,
            &wgpu::TextureDescriptor {
                label: Some("brdf table"),
                size: wgpu::Extent3d {
                    width: n,
                    height: n,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba16Float,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
            },
            wgpu::util::TextureDataOrder::LayerMajor,
            &data,
        )
        .create_view(&Default::default())
}

/// Interleaved vertices of a primitive, with morphed positions, normals and
/// tangents if given.
fn vertices_of(p: &mv_core::Primitive, deformed: Option<&anim::Deformed>) -> Vec<Vertex> {
    let positions = deformed.map_or(&p.positions, |d| &d.positions);
    let normals = deformed.map_or(&p.normals, |d| &d.normals);
    let tangents = deformed.map_or(&p.tangents, |d| &d.tangents);
    (0..p.positions.len())
        .map(|i| Vertex {
            position: positions[i].into(),
            normal: normals[i].into(),
            tangent: tangents.as_ref().map_or([0.0; 4], |t| t[i].into()),
            uv0: p.uv0.as_ref().map_or([0.0; 2], |u| u[i].into()),
            uv1: p.uv1.as_ref().map_or([0.0; 2], |u| u[i].into()),
            color: p.colors.as_ref().map_or([1.0; 4], |c| c[i].into()),
            weights: p.weights.as_ref().map_or([0.0; 4], |w| w[i].into()),
            joints: p.joints.as_ref().map_or([0; 4], |j| j[i]),
        })
        .collect()
}

impl GpuScene {
    /// Writes the transforms, joint matrices and morphed vertices of `pose`.
    pub fn update(&mut self, queue: &wgpu::Queue, scene: &Scene, pose: &Pose) {
        let joints: Vec<Vec<Mat4>> = scene
            .skins
            .iter()
            .map(|s| anim::joint_matrices(s, pose))
            .collect();
        let flat: Vec<[[f32; 4]; 4]> = joints
            .iter()
            .flatten()
            .map(|m| m.to_cols_array_2d())
            .collect();
        if !flat.is_empty() {
            queue.write_buffer(&self.joint_buf, 0, bytemuck::cast_slice(&flat));
        }

        let size = std::mem::size_of::<DrawUniform>();
        let mut bytes = vec![0u8; self.draws.len().max(1) * self.draw_stride];
        for (i, d) in self.draws.iter_mut().enumerate() {
            let inst = &scene.instances[d.instance];
            let p = &scene.meshes[inst.mesh].primitives[d.mesh_primitive];
            let skin = inst
                .skin
                .filter(|&s| s < scene.skins.len() && p.joints.is_some());
            let world = match skin {
                Some(_) => Mat4::IDENTITY,
                None => pose.instance_world(inst),
            };
            let normal = Mat4::from_mat3(glam::Mat3::from_mat4(world).inverse().transpose());
            let uniform = DrawUniform {
                model: world.to_cols_array_2d(),
                normal: normal.to_cols_array_2d(),
                skin: [
                    skin.is_some() as u32,
                    skin.map_or(0, |s| self.skin_bases[s]),
                    i as u32,
                    d.material as u32,
                ],
            };
            let at = d.offset as usize;
            bytes[at..at + size].copy_from_slice(bytemuck::bytes_of(&uniform));
            d.clockwise = world.determinant() < 0.0;
            // For sorting transparent draws; a skinned draw follows its first joint.
            let placement = match skin {
                Some(s) => joints[s].first().copied().unwrap_or(Mat4::IDENTITY),
                None => world,
            };
            d.center = placement.transform_point3(p.bounds.center());
        }
        queue.write_buffer(&self.draw_buf, 0, &bytes);

        self.lights = scene
            .lights
            .iter()
            .map(|l| GpuLight::new(l, pose.world.get(l.node).copied().unwrap_or(Mat4::IDENTITY)))
            .collect();

        // Morph targets: rebuild a primitive's vertices when its weights
        // change. A mesh shared by several nodes takes the first one's.
        let mut done = vec![false; self.primitives.len()];
        for d in &self.draws {
            let gp = &mut self.primitives[d.primitive];
            if done[d.primitive] || gp.morph_base.is_none() {
                continue;
            }
            done[d.primitive] = true;
            let inst = &scene.instances[d.instance];
            let p = &scene.meshes[inst.mesh].primitives[d.mesh_primitive];
            let weights = pose.morph_weights(scene, inst);
            if gp.morph_applied == weights {
                continue;
            }
            let vertices = match anim::morph(p, weights) {
                Some(m) => vertices_of(p, Some(&m)),
                None => gp.morph_base.clone().unwrap_or_default(),
            };
            queue.write_buffer(&gp.vertices, 0, bytemuck::cast_slice(&vertices));
            gp.morph_applied = weights.to_vec();
        }
    }
}
/// The key light's view and orthographic projection: looking along
/// `-light_dir` at `center`, covering a sphere of radius `reach` around it.
fn light_view_proj(center: Vec3, light_dir: Vec3, reach: f32) -> Mat4 {
    let up = if light_dir.y.abs() > 0.99 {
        Vec3::Z
    } else {
        Vec3::Y
    };
    let eye = center + light_dir * reach * 2.0;
    let view = glam::camera::rh::view::look_at_mat4(eye, center, up);
    // DirectX depth (0..1), as wgpu uses.
    let proj = glam::camera::rh::proj::directx::orthographic(
        -reach,
        reach,
        -reach,
        reach,
        reach,
        reach * 3.0,
    );
    proj * view
}

fn smoothstep(e0: f32, e1: f32, x: f32) -> f32 {
    let t = ((x - e0) / (e1 - e0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Keeps a viewport inside the target and at least one pixel in size.
fn clamp_viewport(v: [f32; 4], size: (u32, u32)) -> [f32; 4] {
    let (w, h) = (size.0.max(1) as f32, size.1.max(1) as f32);
    let x = v[0].clamp(0.0, w - 1.0);
    let y = v[1].clamp(0.0, h - 1.0);
    [x, y, v[2].clamp(1.0, w - x), v[3].clamp(1.0, h - y)]
}

fn make_sampler(device: &wgpu::Device, s: &Sampler) -> wgpu::Sampler {
    let mode = |w: Wrap| match w {
        Wrap::Repeat => wgpu::AddressMode::Repeat,
        Wrap::MirroredRepeat => wgpu::AddressMode::MirrorRepeat,
        Wrap::ClampToEdge => wgpu::AddressMode::ClampToEdge,
    };
    let mag = if s.nearest {
        wgpu::FilterMode::Nearest
    } else {
        wgpu::FilterMode::Linear
    };
    device.create_sampler(&wgpu::SamplerDescriptor {
        label: Some("model sampler"),
        address_mode_u: mode(s.wrap_u),
        address_mode_v: mode(s.wrap_v),
        mag_filter: mag,
        min_filter: wgpu::FilterMode::Linear,
        mipmap_filter: wgpu::MipmapFilterMode::Linear,
        // Anisotropic filtering requires every filter to be linear.
        anisotropy_clamp: if s.nearest { 1 } else { 8 },
        ..Default::default()
    })
}

fn solid_texture(device: &wgpu::Device, queue: &wgpu::Queue, rgba: [u8; 4]) -> wgpu::Texture {
    device.create_texture_with_data(
        queue,
        &wgpu::TextureDescriptor {
            label: Some("solid"),
            size: wgpu::Extent3d {
                width: 1,
                height: 1,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[wgpu::TextureFormat::Rgba8UnormSrgb],
        },
        wgpu::util::TextureDataOrder::LayerMajor,
        &rgba,
    )
}

fn transform_rows(r: &Option<TexRef>) -> [[f32; 4]; 2] {
    let m = r
        .as_ref()
        .and_then(|r| r.transform)
        .map_or(glam::Mat3::IDENTITY, |t| t.matrix);
    // Rows of the 2×3 affine part (glam is column-major).
    [
        [m.x_axis.x, m.y_axis.x, m.z_axis.x, 0.0],
        [m.x_axis.y, m.y_axis.y, m.z_axis.y, 0.0],
    ]
}

fn material_uniform(m: &Material) -> MaterialUniform {
    let uv = |r: &Option<TexRef>| r.as_ref().map_or(0, |r| r.tex_coord.min(1));
    MaterialUniform {
        base_color: m.base_color.into(),
        emissive: Vec4::from((m.emissive, m.alpha_cutoff)).into(),
        params: [
            m.metallic,
            m.roughness,
            m.normal_scale,
            m.occlusion_strength,
        ],
        flags: [
            match m.alpha_mode {
                AlphaMode::Opaque => 0,
                AlphaMode::Mask => 1,
                AlphaMode::Blend => 2,
            },
            m.unlit as u32,
            0,
            0,
        ],
        uv_sets: [
            uv(&m.base_color_texture),
            uv(&m.metallic_roughness_texture),
            uv(&m.normal_texture),
            uv(&m.occlusion_texture),
        ],
        uv_sets2: [uv(&m.emissive_texture), 0, 0, 0],
        base_tf: transform_rows(&m.base_color_texture),
        mr_tf: transform_rows(&m.metallic_roughness_texture),
        em_tf: transform_rows(&m.emissive_texture),
        specular_f0: m.specular_f0.extend(0.0).into(),
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn debug_views_are_one_at_a_time() {
        use super::DebugView::*;
        assert_eq!(Off.toggle(Materials), Materials);
        assert_eq!(Materials.toggle(DrawCalls), DrawCalls);
        assert_eq!(DrawCalls.toggle(Textures), Textures);
        assert_eq!(Textures.toggle(Textures), Off);
    }

    #[test]
    fn places_file_lights() {
        use glam::{Mat4, Vec3};
        let light = mv_core::Light {
            name: None,
            node: 0,
            kind: mv_core::LightKind::Spot {
                inner: 0.0,
                outer: std::f32::consts::FRAC_PI_4,
            },
            color: Vec3::new(1.0, 0.5, 0.25),
            intensity: 2.0,
            range: Some(10.0),
        };
        // Pointing straight down from 3 up.
        let world = Mat4::from_translation(Vec3::Y * 3.0)
            * Mat4::from_rotation_x(-std::f32::consts::FRAC_PI_2);
        let g = super::GpuLight::new(&light, world);
        assert_eq!(g.position[3], 2.0);
        assert!((Vec3::from_slice(&g.position[..3]) - Vec3::Y * 3.0).length() < 1e-5);
        assert!((Vec3::from_slice(&g.direction[..3]) - Vec3::NEG_Y).length() < 1e-5);
        assert_eq!(g.direction[3], 10.0);
        assert_eq!(&g.color[..3], &[2.0, 1.0, 0.5]);
        // Full strength on the axis, none at the outer cone.
        let at = |cos: f32| (cos * g.cone[0] + g.cone[1]).clamp(0.0, 1.0);
        assert!((at(1.0) - 1.0).abs() < 1e-5);
        assert!(at(std::f32::consts::FRAC_PI_4.cos()).abs() < 1e-5);
    }

    #[test]
    fn skeleton_modes_cycle() {
        use super::SkeletonMode::*;
        assert_eq!(Off.next(true), Bones);
        assert_eq!(Bones.next(true), Names);
        assert_eq!(Names.next(true), Off);
        // Forced on: bones and names only.
        assert_eq!(Names.next(false), Bones);
        assert_eq!(Off.shown(true), Names);
        assert_eq!(Off.shown(false), Off);
        assert_eq!(Bones.shown(true), Bones);
    }

    /// Parses and validates the WGSL, so shader errors fail `cargo test`
    /// instead of panicking at startup.
    #[test]
    fn shader_is_valid() {
        let module = naga::front::wgsl::parse_str(include_str!("shader.wgsl"))
            .unwrap_or_else(|e| panic!("{}", e.emit_to_string(include_str!("shader.wgsl"))));
        naga::valid::Validator::new(
            naga::valid::ValidationFlags::all(),
            naga::valid::Capabilities::empty(),
        )
        .validate(&module)
        .unwrap_or_else(|e| panic!("{}", e.emit_to_string(include_str!("shader.wgsl"))));
    }

    #[test]
    fn uniform_sizes_match_shader_alignment() {
        // WGSL uniform structs are multiples of 16 bytes.
        assert_eq!(std::mem::size_of::<super::Globals>() % 16, 0);
        assert_eq!(std::mem::size_of::<super::MaterialUniform>() % 16, 0);
        assert_eq!(std::mem::size_of::<super::DrawUniform>(), 144);
        assert_eq!(std::mem::size_of::<super::GpuLight>(), 64);
    }
}
