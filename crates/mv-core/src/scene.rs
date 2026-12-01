use glam::{Mat3, Mat4, Quat, Vec2, Vec3, Vec4};

/// A loaded model, ready to render.
#[derive(Debug, Default)]
pub struct Scene {
    /// Meshes in their local space. A mesh can be drawn by several instances.
    pub meshes: Vec<Mesh>,
    /// Every placement of a mesh in the world, from the flattened node tree,
    /// with world transforms of the rest pose.
    pub instances: Vec<Instance>,
    /// The node tree, for animation.
    pub nodes: Vec<Node>,
    /// Root nodes of the shown scene.
    pub roots: Vec<usize>,
    pub skins: Vec<Skin>,
    pub animations: Vec<Animation>,
    pub materials: Vec<Material>,
    pub textures: Vec<Texture>,
    /// Decoded images. `None` where the image could not be loaded.
    pub images: Vec<Option<Image>>,
    /// Lights placed by nodes (`KHR_lights_punctual`).
    pub lights: Vec<Light>,
    /// Cameras placed by nodes.
    pub cameras: Vec<Camera>,
    /// Gaussian splats, in world space (Gaussian splatting captures and
    /// point clouds).
    pub splats: Option<crate::splat::Splats>,
    /// World-space bounds of all instanced geometry and of most splats
    /// (see [`crate::splat::Splats::core_bounds`]).
    pub bounds: Aabb,
    pub info: ModelInfo,
    /// Non-fatal problems found while loading.
    pub warnings: Vec<Warning>,
    /// Files the model refers to that were not found beside it, as paths
    /// relative to its folder ('/' separators): what to fetch for a model
    /// downloaded on its own.
    pub missing_files: Vec<String>,
}

impl Scene {
    /// Animations but nothing to draw: an animation clip meant for a model
    /// elsewhere (see [`crate::LoadOptions::animation_only`]).
    pub fn is_animation_only(&self) -> bool {
        self.info.triangles == 0 && self.info.splats == 0 && !self.animations.is_empty()
    }

    /// Iterates over every drawn primitive with its world transform.
    pub fn draws(&self) -> impl Iterator<Item = (&Primitive, &Mat4)> {
        self.instances.iter().flat_map(move |inst| {
            self.meshes[inst.mesh]
                .primitives
                .iter()
                .map(move |p| (p, &inst.world))
        })
    }

    /// The material for a primitive, falling back to the glTF default material.
    pub fn material(&self, primitive: &Primitive) -> &Material {
        primitive
            .material
            .and_then(|i| self.materials.get(i))
            .unwrap_or(&DEFAULT_MATERIAL)
    }

    /// The decoded image behind a texture reference, if it loaded.
    pub fn image(&self, tex: &TexRef) -> Option<(&Image, &Sampler)> {
        let texture = self.textures.get(tex.texture)?;
        let image = self.images.get(texture.image?)?.as_ref()?;
        Some((image, &texture.sampler))
    }
}

#[derive(Debug, Default, Clone)]
pub struct Mesh {
    pub name: Option<String>,
    pub primitives: Vec<Primitive>,
    /// Default morph target weights.
    pub weights: Vec<f32>,
}

/// One triangle list with a single material.
#[derive(Debug, Default, Clone)]
pub struct Primitive {
    pub positions: Vec<Vec3>,
    /// Always present: computed as flat normals when the file has none.
    pub normals: Vec<Vec3>,
    /// `TANGENT` (xyz + handedness in w), when the file provides it.
    pub tangents: Option<Vec<Vec4>>,
    /// `TEXCOORD_0` and `TEXCOORD_1`.
    pub uv0: Option<Vec<Vec2>>,
    pub uv1: Option<Vec<Vec2>>,
    /// `COLOR_0` as linear RGBA.
    pub colors: Option<Vec<Vec4>>,
    /// `JOINTS_0` (indices into the skin's joints) and `WEIGHTS_0`.
    pub joints: Option<Vec<[u16; 4]>>,
    pub weights: Option<Vec<Vec4>>,
    /// Morph targets: per-vertex offsets.
    pub targets: Vec<MorphTarget>,
    /// Triangle list indices (three per triangle).
    pub indices: Vec<u32>,
    pub material: Option<usize>,
    /// Local-space bounds.
    pub bounds: Aabb,
}

impl Primitive {
    pub fn triangle_count(&self) -> usize {
        self.indices.len() / 3
    }

    pub fn uv(&self, set: u32) -> Option<&[Vec2]> {
        match set {
            0 => self.uv0.as_deref(),
            1 => self.uv1.as_deref(),
            _ => None,
        }
    }
}

#[derive(Debug, Clone)]
pub struct Instance {
    pub mesh: usize,
    pub node_name: Option<String>,
    /// World transform in the rest pose (identity for a skinned instance,
    /// whose vertices are placed by its joints).
    pub world: Mat4,
    /// The node that places this instance.
    pub node: usize,
    /// Extra transform after the node's (`EXT_mesh_gpu_instancing`).
    pub local: Mat4,
    pub skin: Option<usize>,
}

/// Per-vertex offsets of one morph target.
#[derive(Debug, Clone, Default)]
pub struct MorphTarget {
    pub positions: Option<Vec<Vec3>>,
    pub normals: Option<Vec<Vec3>>,
    pub tangents: Option<Vec<Vec3>>,
}

/// A node of the scene tree.
#[derive(Debug, Clone)]
pub struct Node {
    pub name: Option<String>,
    pub parent: Option<usize>,
    pub children: Vec<usize>,
    pub translation: Vec3,
    pub rotation: Quat,
    pub scale: Vec3,
    /// Morph weights set on the node (override the mesh's).
    pub weights: Option<Vec<f32>>,
}

impl Node {
    pub fn local(&self) -> Mat4 {
        Mat4::from_scale_rotation_translation(self.scale, self.rotation, self.translation)
    }
}

/// A punctual light, shining along its node's −Z axis (spot and
/// directional lights).
#[derive(Debug, Clone, PartialEq)]
pub struct Light {
    pub name: Option<String>,
    /// The node that places it.
    pub node: usize,
    pub kind: LightKind,
    /// Linear RGB.
    pub color: Vec3,
    /// Candela for point and spot lights, lux for directional lights.
    pub intensity: f32,
    /// Distance at which a point or spot light stops; `None`: no limit.
    pub range: Option<f32>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum LightKind {
    Directional,
    Point,
    /// Cone angles from the axis, in radians.
    Spot {
        inner: f32,
        outer: f32,
    },
}

/// A camera, looking along its node's −Z axis with +Y up.
#[derive(Debug, Clone, PartialEq)]
pub struct Camera {
    pub name: Option<String>,
    /// The node that places it.
    pub node: usize,
    pub projection: Projection,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Projection {
    /// Vertical field of view in radians; aspect ratio if the file sets one.
    Perspective { yfov: f32, aspect: Option<f32> },
    /// Half the view's width and height, in world units.
    Orthographic { xmag: f32, ymag: f32 },
}

#[derive(Debug, Clone)]
pub struct Skin {
    pub joints: Vec<usize>,
    pub inverse_bind: Vec<Mat4>,
}

#[derive(Debug, Clone)]
pub struct Animation {
    pub name: Option<String>,
    pub channels: Vec<Channel>,
    /// Length in seconds (the last keyframe time).
    pub duration: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Property {
    Translation,
    Rotation,
    Scale,
    Weights,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Interpolation {
    Linear,
    Step,
    CubicSpline,
}

/// Animates one property of one node.
#[derive(Debug, Clone)]
pub struct Channel {
    pub node: usize,
    pub property: Property,
    pub interpolation: Interpolation,
    /// Keyframe times in seconds, ascending.
    pub times: Vec<f32>,
    /// Keyframe values, `width` floats each (three per key for cubic
    /// splines: in-tangent, value, out-tangent).
    pub values: Vec<f32>,
    /// Floats per value: 3, 4 (rotation) or the morph target count.
    pub width: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum AlphaMode {
    #[default]
    Opaque,
    Mask,
    Blend,
}

/// glTF metallic-roughness material.
#[derive(Debug, Clone)]
pub struct Material {
    pub name: Option<String>,
    pub base_color: Vec4,
    pub base_color_texture: Option<TexRef>,
    pub metallic: f32,
    pub roughness: f32,
    /// Roughness in G, metallic in B.
    pub metallic_roughness_texture: Option<TexRef>,
    pub normal_texture: Option<TexRef>,
    pub normal_scale: f32,
    /// Occlusion in R.
    pub occlusion_texture: Option<TexRef>,
    pub occlusion_strength: f32,
    /// Emissive colour, already multiplied by `KHR_materials_emissive_strength`.
    pub emissive: Vec3,
    pub emissive_texture: Option<TexRef>,
    pub alpha_mode: AlphaMode,
    pub alpha_cutoff: f32,
    pub double_sided: bool,
    /// `KHR_materials_unlit`.
    pub unlit: bool,
    /// Reflectance at normal incidence for the dielectric (non-metal) part:
    /// 0.04 by default, from `KHR_materials_ior` and `KHR_materials_specular`
    /// (factors only) or `KHR_materials_pbrSpecularGlossiness`.
    pub specular_f0: Vec3,
    /// `KHR_materials_transmission` factor. Drawn as alpha blending, an
    /// approximation of real transmission.
    pub transmission: f32,
}

/// The glTF default material, used by primitives without one.
pub static DEFAULT_MATERIAL: Material = Material {
    name: None,
    base_color: Vec4::ONE,
    base_color_texture: None,
    metallic: 1.0,
    roughness: 1.0,
    metallic_roughness_texture: None,
    normal_texture: None,
    normal_scale: 1.0,
    occlusion_texture: None,
    occlusion_strength: 1.0,
    emissive: Vec3::ZERO,
    emissive_texture: None,
    alpha_mode: AlphaMode::Opaque,
    alpha_cutoff: 0.5,
    double_sided: false,
    unlit: false,
    specular_f0: Vec3::splat(0.04),
    transmission: 0.0,
};

impl Default for Material {
    fn default() -> Self {
        DEFAULT_MATERIAL.clone()
    }
}

/// A material's use of a texture.
#[derive(Debug, Clone, Copy)]
pub struct TexRef {
    /// Index into [`Scene::textures`].
    pub texture: usize,
    /// Which `TEXCOORD_n` set to sample with.
    pub tex_coord: u32,
    /// `KHR_texture_transform`, as a matrix applied to `(u, v, 1)`.
    pub transform: Option<UvTransform>,
}

impl TexRef {
    /// Applies the texture transform, if any, to a UV coordinate.
    pub fn apply(&self, uv: Vec2) -> Vec2 {
        match &self.transform {
            Some(t) => t.apply(uv),
            None => uv,
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct UvTransform {
    pub matrix: Mat3,
}

impl UvTransform {
    /// Builds the matrix the `KHR_texture_transform` spec defines:
    /// translation × rotation × scale.
    pub fn new(offset: Vec2, rotation: f32, scale: Vec2) -> Self {
        let (s, c) = rotation.sin_cos();
        let t = Mat3::from_cols(Vec3::X, Vec3::Y, offset.extend(1.0));
        let r = Mat3::from_cols(Vec3::new(c, -s, 0.0), Vec3::new(s, c, 0.0), Vec3::Z);
        let sc = Mat3::from_diagonal(scale.extend(1.0));
        Self { matrix: t * r * sc }
    }

    pub fn apply(&self, uv: Vec2) -> Vec2 {
        (self.matrix * uv.extend(1.0)).truncate()
    }
}

#[derive(Debug, Clone)]
pub struct Texture {
    /// Index into [`Scene::images`]; `None` when the texture has no usable source.
    pub image: Option<usize>,
    pub sampler: Sampler,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Wrap {
    #[default]
    Repeat,
    MirroredRepeat,
    ClampToEdge,
}

#[derive(Debug, Clone, Copy, Default)]
pub struct Sampler {
    pub wrap_u: Wrap,
    pub wrap_v: Wrap,
    /// `true` when the file asks for nearest-neighbour magnification.
    pub nearest: bool,
}

/// A decoded image as tightly packed RGBA8 (not premultiplied).
///
/// Colour textures (base colour, emissive) hold sRGB values; data textures
/// (normal, metallic-roughness, occlusion) hold linear values.
#[derive(Clone)]
pub struct Image {
    pub name: Option<String>,
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

impl std::fmt::Debug for Image {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Image")
            .field("name", &self.name)
            .field("width", &self.width)
            .field("height", &self.height)
            .finish_non_exhaustive()
    }
}

/// Axis-aligned bounding box. An empty box has `min > max`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Aabb {
    pub min: Vec3,
    pub max: Vec3,
}

impl Default for Aabb {
    fn default() -> Self {
        Self::EMPTY
    }
}

impl Aabb {
    pub const EMPTY: Aabb = Aabb {
        min: Vec3::splat(f32::INFINITY),
        max: Vec3::splat(f32::NEG_INFINITY),
    };

    pub fn is_empty(&self) -> bool {
        self.min.x > self.max.x || self.min.y > self.max.y || self.min.z > self.max.z
    }

    pub fn extend(&mut self, p: Vec3) {
        self.min = self.min.min(p);
        self.max = self.max.max(p);
    }

    pub fn union(&mut self, other: &Aabb) {
        if !other.is_empty() {
            self.extend(other.min);
            self.extend(other.max);
        }
    }

    pub fn center(&self) -> Vec3 {
        if self.is_empty() {
            Vec3::ZERO
        } else {
            (self.min + self.max) * 0.5
        }
    }

    pub fn size(&self) -> Vec3 {
        if self.is_empty() {
            Vec3::ZERO
        } else {
            self.max - self.min
        }
    }

    /// Radius of the bounding sphere around [`Aabb::center`].
    pub fn radius(&self) -> f32 {
        self.size().length() * 0.5
    }

    /// The bounds of this box after a transform (the box of its eight corners).
    pub fn transformed(&self, m: &Mat4) -> Aabb {
        let mut out = Aabb::EMPTY;
        if self.is_empty() {
            return out;
        }
        for i in 0..8 {
            let corner = Vec3::new(
                if i & 1 == 0 { self.min.x } else { self.max.x },
                if i & 2 == 0 { self.min.y } else { self.max.y },
                if i & 4 == 0 { self.min.z } else { self.max.z },
            );
            out.extend(m.transform_point3(corner));
        }
        out
    }
}

/// Facts about the file, for the viewer's info panel.
#[derive(Debug, Default, Clone)]
pub struct ModelInfo {
    /// Drawn triangles, counting every instance.
    pub triangles: usize,
    /// Drawn vertices, counting every instance.
    pub vertices: usize,
    /// Gaussian splats.
    pub splats: usize,
    pub meshes: usize,
    pub primitives: usize,
    pub nodes: usize,
    pub materials: usize,
    pub textures: usize,
    pub images: usize,
    pub animations: usize,
    pub skins: usize,
    pub extensions_used: Vec<String>,
    pub extensions_required: Vec<String>,
    pub generator: Option<String>,
}

/// A non-fatal loading problem.
#[derive(Debug, Clone)]
pub struct Warning(pub String);

impl std::fmt::Display for Warning {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

/// Distance from the target at which a sphere of `radius` fills a vertical
/// field of view of `fov_y` radians (and a horizontal one at `aspect`).
pub fn framing_distance(radius: f32, fov_y: f32, aspect: f32) -> f32 {
    let radius = if radius > 0.0 { radius } else { 1.0 };
    let half_y = fov_y * 0.5;
    let half_x = (half_y.tan() * aspect).atan();
    let half = half_y.min(half_x);
    radius / half.sin()
}
