use std::path::Path;

use glam::{Mat4, Quat, Vec2, Vec3, Vec4};
use gltf::json::Value;
use gltf::json::validation::{Error as Invalid, Validate};
use gltf::mesh::{Mode, Semantic};
use gltf::texture::{MagFilter, WrappingMode};

use crate::anim::{self, Pose};
use crate::data::Data;
use crate::draco;
use crate::extensions::{Support, support};
use crate::scene::*;
use crate::uri::{self, Folder};
use crate::{Error, Result};

/// Which images to decode. Decoding large textures dominates load time, and a
/// thumbnail does not need normal or occlusion maps.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ImageSelection {
    /// Every image in the file.
    #[default]
    All,
    /// Only images used as base colour, metallic-roughness or emissive
    /// textures: enough for the colour of a surface, without fine detail.
    Shading,
    /// No images; materials keep their texture references but nothing is decoded.
    None,
}

#[derive(Debug, Clone, Default)]
pub struct LoadOptions {
    pub images: ImageSelection,
    /// Accept a file with animations but no meshes (an animation clip meant
    /// for a model elsewhere; the viewer shows its skeleton). Its bounds are
    /// those of its nodes over the animations. Without this, such a file is
    /// [`Error::AnimationOnly`].
    pub animation_only: bool,
}

/// Texture extensions that name an alternative image, in order of preference.
/// `EXT_texture_avif` is not decoded, so its textures fall back to `source`.
const TEXTURE_SOURCES: [&str; 2] = ["KHR_texture_basisu", "EXT_texture_webp"];

/// File formats [`load_path`] and [`load_slice`] read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    /// glTF 2.0: `.glb` or `.gltf`.
    Gltf,
    /// Autodesk FBX, binary or ASCII.
    Fbx,
    /// Universal Scene Description: `.usd`, `.usda`, `.usdc` or `.usdz`.
    Usd,
    /// MagicaVoxel voxel models: `.vox`.
    Vox,
    /// PLY: Gaussian splats, a mesh or a point cloud.
    Ply,
    /// antimatter15's `.splat` (Gaussian splats).
    Splat,
    /// Niantic's `.spz` (compressed Gaussian splats).
    Spz,
}

/// Every file extension the loader reads (lower case, without the dot).
pub const FILE_EXTENSIONS: &[&str] = &[
    "glb", "gltf", "fbx", "usd", "usda", "usdc", "usdz", "vox", "ply", "splat", "spz",
];

impl Format {
    /// The format a file extension stands for.
    pub fn from_extension(ext: &str) -> Option<Format> {
        Some(match ext.to_ascii_lowercase().as_str() {
            "glb" | "gltf" => Format::Gltf,
            "fbx" => Format::Fbx,
            "usd" | "usda" | "usdc" | "usdz" => Format::Usd,
            "vox" => Format::Vox,
            "ply" => Format::Ply,
            "splat" => Format::Splat,
            "spz" => Format::Spz,
            _ => return None,
        })
    }

    /// The format of a file from its first bytes. Anything that is not
    /// recognisably another format is taken as glTF (JSON or GLB). A
    /// `.splat` file has no signature: data that is neither glTF nor
    /// anything else, made of plausible splats, is taken as one.
    pub fn sniff(bytes: &[u8]) -> Format {
        let text = |prefix: &str| {
            let start = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes);
            start.trim_ascii_start().starts_with(prefix.as_bytes())
        };
        if bytes.starts_with(b"Kaydara FBX Binary") || text("; FBX") {
            Format::Fbx
        } else if bytes.starts_with(b"PXR-USDC")
            || text("#usda")
            || bytes.starts_with(b"PK\x03\x04")
        {
            Format::Usd
        } else if bytes.starts_with(b"VOX ") {
            Format::Vox
        } else if bytes.starts_with(
            b"ply
",
        ) || bytes.starts_with(
            b"ply
",
        ) {
            Format::Ply
        } else if crate::spz::sniff(bytes) {
            Format::Spz
        } else if !bytes.starts_with(b"glTF")
            && !text("{")
            && crate::splat::looks_like_dot_splat(bytes)
        {
            Format::Splat
        } else {
            Format::Gltf
        }
    }
}

/// Loads a model file (glTF, FBX, USD or `.vox`, see [`Format`]). External buffers
/// and images are resolved relative to the file's folder.
pub fn load_path(path: &Path, options: &LoadOptions) -> Result<Scene> {
    let format = path
        .extension()
        .and_then(|e| e.to_str())
        .and_then(Format::from_extension);
    let scene = match format {
        Some(Format::Fbx) => crate::fbx::load_path(path, options),
        Some(Format::Usd) => crate::usd::load_path(path, options),
        Some(Format::Vox) => crate::vox::load_slice(&std::fs::read(path)?),
        Some(Format::Ply) => crate::ply::load_slice(&std::fs::read(path)?),
        Some(Format::Splat) => load_dot_splat(&std::fs::read(path)?),
        Some(Format::Spz) => crate::spz::load_slice(&std::fs::read(path)?),
        Some(Format::Gltf) => {
            let bytes = std::fs::read(path)?;
            load_gltf(&bytes, Folder::from_dir(path.parent()), options)
        }
        None => {
            let bytes = std::fs::read(path)?;
            return load_slice(&bytes, path.parent(), options);
        }
    };
    accept(scene, options)
}

/// Loads a model from memory, telling the format from its content.
/// `base_dir` is the folder used to resolve external files; with `None`, only
/// embedded data can be used.
pub fn load_slice(bytes: &[u8], base_dir: Option<&Path>, options: &LoadOptions) -> Result<Scene> {
    load_in(bytes, Folder::from_dir(base_dir), options)
}

/// Loads a model from memory with the files it refers to also in memory
/// (the web version): `files` are paths relative to the model's folder
/// ('/' separators) and their contents. A file the model refers to that
/// is not among them is also looked up by its name alone. Those still
/// missing are listed in [`Scene::missing_files`].
pub fn load_slice_with_files(
    bytes: &[u8],
    files: &[(String, Vec<u8>)],
    options: &LoadOptions,
) -> Result<Scene> {
    load_in(bytes, Folder::Memory(files), options)
}

/// The separate files a glTF file refers to (buffers and images, as
/// paths relative to it), to fetch before loading it from memory; nothing
/// for other formats, whose missing files loading reports instead (see
/// [`Scene::missing_files`]).
pub fn referenced_files(bytes: &[u8]) -> Vec<String> {
    if Format::sniff(bytes) != Format::Gltf {
        return Vec::new();
    }
    let Ok(gltf) = read(bytes) else {
        return Vec::new();
    };
    let buffers = gltf.buffers().filter_map(|b| match b.source() {
        gltf::buffer::Source::Uri(u) => Some(u),
        gltf::buffer::Source::Bin => None,
    });
    let images = gltf.images().filter_map(|i| match i.source() {
        gltf::image::Source::Uri { uri, .. } => Some(uri),
        gltf::image::Source::View { .. } => None,
    });
    let mut files: Vec<String> = Vec::new();
    for rel in buffers.chain(images).filter_map(uri::relative_path) {
        if !files.contains(&rel) {
            files.push(rel);
        }
    }
    files
}

fn load_in(bytes: &[u8], folder: Folder, options: &LoadOptions) -> Result<Scene> {
    let scene = match Format::sniff(bytes) {
        Format::Fbx => crate::fbx::load_slice(bytes, folder, options),
        Format::Usd => crate::usd::load_slice(bytes, folder, options),
        Format::Vox => crate::vox::load_slice(bytes),
        Format::Ply => crate::ply::load_slice(bytes),
        Format::Splat => load_dot_splat(bytes),
        Format::Spz => crate::spz::load_slice(bytes),
        Format::Gltf => load_gltf(bytes, folder, options),
    };
    accept(scene, options)
}

fn load_dot_splat(bytes: &[u8]) -> Result<Scene> {
    crate::splat::load_dot_splat(bytes)?.into_scene(".splat".into(), Vec::new())
}

/// Refuses an animation-only scene unless `options` accept one.
fn accept(scene: Result<Scene>, options: &LoadOptions) -> Result<Scene> {
    let scene = scene?;
    if scene.is_animation_only() && !options.animation_only {
        Err(Error::AnimationOnly)
    } else {
        Ok(scene)
    }
}

fn load_gltf(bytes: &[u8], folder: Folder, options: &LoadOptions) -> Result<Scene> {
    let (document, blob, mut warnings) = parse(bytes)?;

    let mut missing_files = Vec::new();
    let buffers = load_buffers(&document, blob, folder, &mut warnings, &mut missing_files);
    let data = Data::new(&document, &buffers, &mut warnings);
    let materials: Vec<Material> = document.materials().map(convert_material).collect();
    let wanted = wanted_images(&document, options.images);
    let images = load_images(
        &document,
        &data,
        folder,
        &wanted,
        &mut warnings,
        &mut missing_files,
    );
    let textures = document
        .textures()
        .map(|t| convert_texture(&document, t))
        .collect();

    let mut skipped_modes = 0usize;
    let meshes: Vec<Mesh> = document
        .meshes()
        .map(|mesh| Mesh {
            name: mesh.name().map(str::to_owned),
            weights: mesh.weights().map(<[f32]>::to_vec).unwrap_or_default(),
            primitives: mesh
                .primitives()
                .filter_map(|p| {
                    let prim = convert_primitive(&p, &data, &mut warnings);
                    if prim.is_none() && !is_triangles(p.mode()) {
                        skipped_modes += 1;
                    }
                    prim
                })
                .collect(),
        })
        .collect();
    if skipped_modes > 0 {
        warnings.push(Warning(format!(
            "{skipped_modes} point or line primitive(s) are not shown"
        )));
    }

    let (nodes, roots) = convert_nodes(&document);
    let (lights, cameras) = lights_and_cameras(&document);
    let instances = flatten_nodes(&document, &data);
    let skins = document.skins().map(|s| convert_skin(&s, &data)).collect();
    let animations = document
        .animations()
        .map(|a| convert_animation(&a, &data))
        .collect();

    let info = ModelInfo {
        meshes: meshes.len(),
        primitives: meshes.iter().map(|m| m.primitives.len()).sum(),
        nodes: document.nodes().len(),
        materials: document.materials().len(),
        textures: document.textures().len(),
        images: document.images().len(),
        animations: document.animations().len(),
        skins: document.skins().len(),
        extensions_used: document.extensions_used().map(str::to_owned).collect(),
        extensions_required: document.extensions_required().map(str::to_owned).collect(),
        generator: document.as_json().asset.generator.clone(),
        ..Default::default()
    };
    finish(Scene {
        meshes,
        instances,
        nodes,
        roots,
        skins,
        animations,
        materials,
        textures,
        images,
        lights,
        cameras,
        splats: None,
        bounds: Aabb::EMPTY,
        info,
        warnings,
        missing_files,
    })
}

/// Completes a converted scene, whatever its format: counts the drawn
/// triangles and vertices and takes the bounds of the rest pose (skinned and
/// morphed vertices where they are shown). Fails if there is nothing to
/// show: no triangles and no animation. With animations but no triangles,
/// the bounds are those of the nodes over the animations ([`accept`]
/// decides whether the caller wants such a scene).
pub(crate) fn finish(mut scene: Scene) -> Result<Scene> {
    let mut bounds = Aabb::EMPTY;
    let pose = Pose::rest(&scene);
    for inst in &scene.instances {
        for prim in &scene.meshes[inst.mesh].primitives {
            scene.info.triangles += prim.triangle_count();
            scene.info.vertices += prim.positions.len();
            match anim::deform(&scene, inst, prim, &pose) {
                Some(d) => {
                    let world = pose.instance_world(inst);
                    for &p in &d.positions {
                        bounds.extend(world.transform_point3(p));
                    }
                }
                None => {
                    for &p in &prim.positions {
                        bounds.extend(inst.world.transform_point3(p));
                    }
                }
            }
        }
    }
    if let Some(splats) = &scene.splats {
        scene.info.splats = splats.len();
        bounds.union(&splats.core_bounds());
    }
    if scene.info.triangles == 0 && scene.info.splats == 0 {
        if scene.animations.is_empty() {
            return Err(Error::Empty);
        }
        bounds = node_bounds(&scene);
    }
    scene.bounds = bounds;
    Ok(scene)
}

/// The box around the shown nodes' positions in the rest pose and through
/// every animation (sampled), padded so that a flat or one-node skeleton
/// can still be framed.
fn node_bounds(scene: &Scene) -> Aabb {
    const SAMPLES: usize = 30;
    let mut shown = Vec::new();
    let mut stack = scene.roots.clone();
    let mut seen = vec![false; scene.nodes.len()];
    while let Some(n) = stack.pop() {
        if n < seen.len() && !seen[n] {
            seen[n] = true;
            shown.push(n);
            stack.extend(&scene.nodes[n].children);
        }
    }
    let mut bounds = Aabb::EMPTY;
    let mut add = |pose: &Pose| {
        for &n in &shown {
            bounds.extend(pose.world[n].w_axis.truncate());
        }
    };
    add(&Pose::rest(scene));
    for (i, a) in scene.animations.iter().enumerate() {
        for k in 0..=SAMPLES {
            add(&Pose::at(scene, i, a.duration * k as f32 / SAMPLES as f32));
        }
    }
    if bounds.is_empty() {
        bounds.extend(glam::Vec3::ZERO);
    }
    let pad = (bounds.size().max_element() * 0.05).max(1e-3);
    let pad = if bounds.size().max_element() > 0.0 {
        pad
    } else {
        0.5
    };
    Aabb {
        min: bounds.min - glam::Vec3::splat(pad),
        max: bounds.max + glam::Vec3::splat(pad),
    }
}

/// Parses the container and validates the JSON, tolerating what the `gltf`
/// crate does not know: required extensions (supported ones are handled
/// here, unknown ones become a warning), textures whose only image comes
/// from an extension, and accessors without a buffer view (valid glTF: their
/// values are zeros, possibly replaced by sparse data).
fn parse(bytes: &[u8]) -> Result<(gltf::Document, Option<Vec<u8>>, Vec<Warning>)> {
    let gltf::Gltf { document, blob } = read(bytes)?;
    let root = document.as_json();
    let mut fatal = Vec::new();
    root.validate(root, gltf::json::Path::new, &mut |path, error| {
        let path = path();
        let s = path.as_str();
        let tolerated = match error {
            Invalid::Unsupported => s.starts_with("extensionsRequired"),
            Invalid::Missing if s.starts_with("accessors[") && s.ends_with("].bufferView") => true,
            // An image given only by a texture extension (KTX2, WebP, AVIF).
            _ => texture_source_path(s)
                .and_then(|i| root.textures.get(i))
                .and_then(|t| t.extensions.as_ref())
                .is_some_and(|e| e.others.values().any(|v| v.get("source").is_some())),
        };
        if !tolerated {
            fatal.push((path, error));
        }
    });
    if !fatal.is_empty() {
        return Err(Error::Gltf(gltf::Error::Validation(fatal)));
    }
    let mut warnings: Vec<Warning> = document
        .extensions_required()
        .filter(|e| support(e) == Support::Unknown)
        .map(|e| {
            Warning(format!(
                "requires the unsupported extension {e}; the model may look wrong"
            ))
        })
        .collect();
    let undecodable = (0..root.textures.len())
        .filter(|&i| texture_image(&document, i).is_none())
        .count();
    if undecodable > 0 {
        warnings.push(Warning(format!(
            "{undecodable} texture(s) have no image in a supported format (AVIF is not supported) and are not shown"
        )));
    }
    Ok((document, blob, warnings))
}

/// Reads the container and the JSON without validating them. A scene
/// without `nodes` is valid glTF (an empty scene; Blender writes one for
/// each extra scene), but the `gltf` crate requires the field: when the
/// JSON does not deserialize, fill in empty `nodes` and try again.
fn read(bytes: &[u8]) -> std::result::Result<gltf::Gltf, gltf::Error> {
    let first = match gltf::Gltf::from_slice_without_validation(bytes) {
        Err(e @ gltf::Error::Deserialize(_)) => e,
        other => return other,
    };
    let (json, blob) = if bytes.starts_with(b"glTF") {
        let glb = gltf::binary::Glb::from_slice(bytes)?;
        (glb.json, glb.bin.map(|b| b.into_owned()))
    } else {
        (std::borrow::Cow::Borrowed(bytes), None)
    };
    let Ok(mut value) = gltf::json::deserialize::from_slice::<Value>(&json) else {
        return Err(first);
    };
    let scenes = value.get_mut("scenes").and_then(Value::as_array_mut);
    for scene in scenes
        .into_iter()
        .flatten()
        .filter_map(Value::as_object_mut)
    {
        scene
            .entry("nodes")
            .or_insert_with(|| Value::Array(Vec::new()));
    }
    // Report the original error if something else is wrong too.
    let root = gltf::json::deserialize::from_value(value).map_err(|_| first)?;
    let document = gltf::Document::from_json_without_validation(root);
    Ok(gltf::Gltf { document, blob })
}

/// `textures[3].source` → 3.
fn texture_source_path(path: &str) -> Option<usize> {
    path.strip_prefix("textures[")?
        .strip_suffix("].source")?
        .parse()
        .ok()
}

/// The image a texture extension names, if it is one we decode.
fn extension_source(texture: &gltf::json::Texture, images: usize) -> Option<usize> {
    let others = &texture.extensions.as_ref()?.others;
    TEXTURE_SOURCES.iter().find_map(|name| {
        let i = others.get(*name)?.get("source")?.as_u64()? as usize;
        (i < images).then_some(i)
    })
}

/// The image a texture shows: an extension's image if it has one we
/// decode, else its plain `source`.
fn texture_image(document: &gltf::Document, texture: usize) -> Option<usize> {
    let root = document.as_json();
    let json = root.textures.get(texture)?;
    let images = root.images.len();
    extension_source(json, images).or_else(|| {
        let i = json.source.value();
        (i < images).then_some(i)
    })
}

fn load_buffers(
    document: &gltf::Document,
    mut blob: Option<Vec<u8>>,
    folder: Folder,
    warnings: &mut Vec<Warning>,
    missing: &mut Vec<String>,
) -> Vec<Option<Vec<u8>>> {
    document
        .buffers()
        .map(|buffer| {
            // A meshopt fallback buffer has no data of its own; the
            // compressed buffer views are decoded instead.
            let fallback = ["EXT_meshopt_compression", "KHR_meshopt_compression"]
                .iter()
                .filter_map(|n| buffer.extension_value(n))
                .any(|e| e.get("fallback").and_then(Value::as_bool) == Some(true));
            let data = match buffer.source() {
                gltf::buffer::Source::Bin if fallback && blob.is_none() => return None,
                gltf::buffer::Source::Bin => blob
                    .take()
                    .ok_or_else(|| "GLB binary chunk is missing".to_string()),
                gltf::buffer::Source::Uri(_) if fallback => return None,
                gltf::buffer::Source::Uri(u) => read_external(u, folder, missing),
            };
            match data {
                Ok(d) if d.len() >= buffer.length() => Some(d),
                Ok(d) => {
                    warnings.push(Warning(format!(
                        "buffer {} is {} bytes, expected {}",
                        buffer.index(),
                        d.len(),
                        buffer.length()
                    )));
                    None
                }
                Err(e) => {
                    warnings.push(Warning(format!("buffer {}: {e}", buffer.index())));
                    None
                }
            }
        })
        .collect()
}

/// Reads a buffer or image URI, noting a separate file that cannot be read
/// in `missing`.
fn read_external(
    u: &str,
    folder: Folder,
    missing: &mut Vec<String>,
) -> std::result::Result<Vec<u8>, String> {
    let read = uri::read(u, folder);
    if read.is_err()
        && let Some(rel) = uri::relative_path(u)
        && !missing.contains(&rel)
    {
        missing.push(rel);
    }
    read
}

/// Marks which images to decode for the given selection.
fn wanted_images(document: &gltf::Document, selection: ImageSelection) -> Vec<bool> {
    let n = document.images().len();
    match selection {
        ImageSelection::All => vec![true; n],
        ImageSelection::None => vec![false; n],
        ImageSelection::Shading => {
            let mut wanted = vec![false; n];
            for m in document.materials() {
                let pbr = m.pbr_metallic_roughness();
                let used = [
                    pbr.base_color_texture(),
                    pbr.metallic_roughness_texture(),
                    m.emissive_texture(),
                    m.pbr_specular_glossiness()
                        .and_then(|s| s.diffuse_texture()),
                ];
                for info in used.into_iter().flatten() {
                    if let Some(i) = texture_image(document, info.texture().index()) {
                        wanted[i] = true;
                    }
                }
            }
            wanted
        }
    }
}

fn load_images(
    document: &gltf::Document,
    data: &Data,
    folder: Folder,
    wanted: &[bool],
    warnings: &mut Vec<Warning>,
    missing: &mut Vec<String>,
) -> Vec<Option<Image>> {
    document
        .images()
        .map(|image| {
            if !wanted[image.index()] {
                return None;
            }
            let encoded: std::result::Result<std::borrow::Cow<[u8]>, String> = match image.source()
            {
                gltf::image::Source::View { view, .. } => data
                    .view(view.index())
                    .map(std::borrow::Cow::Borrowed)
                    .ok_or_else(|| "its buffer view is missing".to_string()),
                gltf::image::Source::Uri { uri: u, .. } => {
                    read_external(u, folder, missing).map(std::borrow::Cow::Owned)
                }
            };
            match encoded.and_then(|bytes| decode_image(&bytes)) {
                Ok((width, height, rgba)) => Some(Image {
                    name: image_name(&image),
                    width,
                    height,
                    rgba,
                }),
                Err(e) => {
                    let label = image_name(&image).map_or(String::new(), |n| format!(" `{n}`"));
                    warnings.push(Warning(format!("image {}{label}: {e}", image.index())));
                    None
                }
            }
        })
        .collect()
}

/// An image's name, or else the file name of its URI.
fn image_name(image: &gltf::Image) -> Option<String> {
    let named = image.name().map(str::trim).filter(|n| !n.is_empty());
    match (named, image.source()) {
        (Some(n), _) => Some(n.to_string()),
        (None, gltf::image::Source::Uri { uri, .. }) => uri::file_name(uri),
        (None, gltf::image::Source::View { .. }) => None,
    }
}

/// Decodes PNG, JPEG, WebP, BMP or KTX2 (Basis Universal) to RGBA8.
pub(crate) fn decode_image(bytes: &[u8]) -> std::result::Result<(u32, u32, Vec<u8>), String> {
    decode_image_named(bytes, None)
}

/// [`decode_image`], also reading TGA when `name` (the image's file name)
/// says so: TGA has no signature to recognise it by.
pub(crate) fn decode_image_named(
    bytes: &[u8],
    name: Option<&str>,
) -> std::result::Result<(u32, u32, Vec<u8>), String> {
    if mv_basisu::is_ktx2(bytes) {
        let img = mv_basisu::decode(bytes).map_err(|e| e.to_string())?;
        return Ok((img.width, img.height, img.pixels));
    }
    let named = name.and_then(|n| image::ImageFormat::from_path(n).ok());
    let img = match image::guess_format(bytes) {
        Ok(format) => image::load_from_memory_with_format(bytes, format),
        Err(e) => match named {
            Some(format) => image::load_from_memory_with_format(bytes, format),
            None => Err(e),
        },
    }
    .map_err(|e| format!("cannot decode: {e}"))?
    .into_rgba8();
    Ok((img.width(), img.height(), img.into_raw()))
}

fn convert_texture(document: &gltf::Document, texture: gltf::Texture) -> Texture {
    let s = texture.sampler();
    let wrap = |w: WrappingMode| match w {
        WrappingMode::ClampToEdge => Wrap::ClampToEdge,
        WrappingMode::MirroredRepeat => Wrap::MirroredRepeat,
        WrappingMode::Repeat => Wrap::Repeat,
    };
    Texture {
        image: texture_image(document, texture.index()),
        sampler: Sampler {
            wrap_u: wrap(s.wrap_s()),
            wrap_v: wrap(s.wrap_t()),
            nearest: s.mag_filter() == Some(MagFilter::Nearest),
        },
    }
}

fn tex_ref(info: gltf::texture::Info) -> TexRef {
    let transform = info.texture_transform();
    TexRef {
        texture: info.texture().index(),
        tex_coord: transform
            .as_ref()
            .and_then(|t| t.tex_coord())
            .unwrap_or(info.tex_coord()),
        transform: transform
            .map(|t| UvTransform::new(t.offset().into(), t.rotation(), t.scale().into())),
    }
}

fn convert_material(m: gltf::Material) -> Material {
    let pbr = m.pbr_metallic_roughness();
    let normal = m.normal_texture();
    let occlusion = m.occlusion_texture();
    let mut out = Material {
        name: m.name().map(str::to_owned),
        base_color: Vec4::from(pbr.base_color_factor()),
        base_color_texture: pbr.base_color_texture().map(tex_ref),
        metallic: pbr.metallic_factor(),
        roughness: pbr.roughness_factor(),
        metallic_roughness_texture: pbr.metallic_roughness_texture().map(tex_ref),
        normal_scale: normal.as_ref().map_or(1.0, |n| n.scale()),
        normal_texture: normal.map(|n| TexRef {
            texture: n.texture().index(),
            tex_coord: n.tex_coord(),
            transform: None,
        }),
        occlusion_strength: occlusion.as_ref().map_or(1.0, |o| o.strength()),
        occlusion_texture: occlusion.map(|o| TexRef {
            texture: o.texture().index(),
            tex_coord: o.tex_coord(),
            transform: None,
        }),
        emissive: Vec3::from(m.emissive_factor()) * m.emissive_strength().unwrap_or(1.0),
        emissive_texture: m.emissive_texture().map(tex_ref),
        alpha_mode: match m.alpha_mode() {
            gltf::material::AlphaMode::Opaque => AlphaMode::Opaque,
            gltf::material::AlphaMode::Mask => AlphaMode::Mask,
            gltf::material::AlphaMode::Blend => AlphaMode::Blend,
        },
        alpha_cutoff: m.alpha_cutoff().unwrap_or(0.5),
        double_sided: m.double_sided(),
        unlit: m.unlit(),
        specular_f0: Vec3::splat(0.04),
        transmission: 0.0,
    };

    // KHR_materials_ior and KHR_materials_specular: dielectric reflectance.
    if let Some(ior) = m.ior().filter(|i| *i >= 1.0) {
        let r = (ior - 1.0) / (ior + 1.0);
        out.specular_f0 = Vec3::splat(r * r);
    }
    if let Some(s) = m.specular() {
        out.specular_f0 = (out.specular_f0 * Vec3::from(s.specular_color_factor())).min(Vec3::ONE)
            * s.specular_factor();
    }
    // KHR_materials_pbrSpecularGlossiness, converted to a dielectric with the
    // given specular colour.
    if let Some(sg) = m.pbr_specular_glossiness() {
        out.base_color = Vec4::from(sg.diffuse_factor());
        out.base_color_texture = sg.diffuse_texture().map(tex_ref);
        out.metallic = 0.0;
        out.roughness = 1.0 - sg.glossiness_factor();
        out.metallic_roughness_texture = None;
        out.specular_f0 = Vec3::from(sg.specular_factor());
    }
    // KHR_materials_transmission: see-through, approximated with blending.
    if let Some(t) = m.transmission() {
        out.transmission = t.transmission_factor().clamp(0.0, 1.0);
        if out.transmission > 0.0 {
            out.alpha_mode = AlphaMode::Blend;
            out.base_color.w *= 1.0 - 0.8 * out.transmission;
        }
    }
    out
}

fn is_triangles(mode: Mode) -> bool {
    matches!(
        mode,
        Mode::Triangles | Mode::TriangleStrip | Mode::TriangleFan
    )
}

/// Vertex data of one primitive before cleanup.
struct Attributes {
    positions: Vec<Vec3>,
    normals: Option<Vec<Vec3>>,
    tangents: Option<Vec<Vec4>>,
    uv0: Option<Vec<Vec2>>,
    uv1: Option<Vec<Vec2>>,
    colors: Option<Vec<Vec4>>,
    joints: Option<Vec<[u16; 4]>>,
    weights: Option<Vec<Vec4>>,
    targets: Vec<MorphTarget>,
    indices: Option<Vec<u32>>,
}

/// `JOINTS_n` values (floats of any integer accessor) as indices.
fn joint_indices(values: &[f32]) -> Vec<[u16; 4]> {
    values
        .as_chunks::<4>()
        .0
        .iter()
        .map(|c| c.map(|j| j.clamp(0.0, u16::MAX as f32) as u16))
        .collect()
}

fn from_accessors(p: &gltf::Primitive, data: &Data) -> Option<Attributes> {
    let get = |s: Semantic| p.get(&s);
    Some(Attributes {
        positions: data.vec3(&get(Semantic::Positions)?)?,
        normals: get(Semantic::Normals).and_then(|a| data.vec3(&a)),
        tangents: get(Semantic::Tangents).and_then(|a| data.vec4(&a)),
        uv0: get(Semantic::TexCoords(0)).and_then(|a| data.vec2(&a)),
        uv1: get(Semantic::TexCoords(1)).and_then(|a| data.vec2(&a)),
        colors: get(Semantic::Colors(0)).and_then(|a| data.colors(&a)),
        joints: get(Semantic::Joints(0))
            .and_then(|a| data.floats(&a))
            .filter(|(_, n)| *n == 4)
            .map(|(v, _)| joint_indices(&v)),
        weights: get(Semantic::Weights(0)).and_then(|a| data.vec4(&a)),
        targets: p
            .morph_targets()
            .map(|t| MorphTarget {
                positions: t.positions().and_then(|a| data.vec3(&a)),
                normals: t.normals().and_then(|a| data.vec3(&a)),
                tangents: t.tangents().and_then(|a| data.vec3(&a)),
            })
            .collect(),
        indices: match p.indices() {
            Some(a) => Some(data.indices(&a)?),
            None => None,
        },
    })
}

fn from_draco(d: &draco::Decoded) -> Option<Attributes> {
    fn rows<T>(d: &draco::Decoded, name: &str, n: usize, f: fn(&[f32]) -> T) -> Option<Vec<T>> {
        d.get(name)
            .filter(|(_, c)| *c == n)
            .map(|(v, _)| v.chunks_exact(n).map(f).collect())
    }
    let colors = rows(d, "COLOR_0", 4, Vec4::from_slice)
        .or_else(|| rows(d, "COLOR_0", 3, |c| Vec3::from_slice(c).extend(1.0)));
    Some(Attributes {
        positions: rows(d, "POSITION", 3, Vec3::from_slice)?,
        normals: rows(d, "NORMAL", 3, Vec3::from_slice),
        tangents: rows(d, "TANGENT", 4, Vec4::from_slice),
        uv0: rows(d, "TEXCOORD_0", 2, Vec2::from_slice),
        uv1: rows(d, "TEXCOORD_1", 2, Vec2::from_slice),
        colors,
        joints: d
            .get("JOINTS_0")
            .filter(|(_, c)| *c == 4)
            .map(|(v, _)| joint_indices(v)),
        weights: rows(d, "WEIGHTS_0", 4, Vec4::from_slice),
        targets: Vec::new(),
        indices: Some(d.indices.clone()),
    })
}

fn convert_primitive(
    p: &gltf::Primitive,
    data: &Data,
    warnings: &mut Vec<Warning>,
) -> Option<Primitive> {
    if !is_triangles(p.mode()) {
        return None;
    }
    let attributes = match p.extension_value(draco::EXTENSION) {
        Some(ext) => match draco::decode(p, ext, data) {
            Ok(decoded) => from_draco(&decoded),
            Err(e) => {
                warnings.push(Warning(format!("Draco primitive: {e}")));
                // Uncompressed fallback data, if the file has any.
                from_accessors(p, data)
            }
        },
        None => from_accessors(p, data),
    }?;

    let n = attributes.positions.len() as u32;
    let raw_indices = attributes.indices.unwrap_or_else(|| (0..n).collect());
    let mut indices = to_triangle_list(p.mode(), &raw_indices);
    // Drop triangles that point past the vertex data instead of panicking later.
    if indices.iter().any(|&i| i >= n) {
        indices = indices
            .as_chunks::<3>()
            .0
            .iter()
            .filter(|t| t.iter().all(|&i| i < n))
            .flatten()
            .copied()
            .collect();
    }
    if indices.is_empty() {
        return None;
    }

    let mut prim = Primitive {
        normals: attributes.normals.unwrap_or_default(),
        tangents: attributes.tangents,
        uv0: attributes.uv0,
        uv1: attributes.uv1,
        colors: attributes.colors,
        joints: attributes.joints,
        weights: attributes.weights,
        targets: attributes.targets,
        positions: attributes.positions,
        indices,
        material: p.material().index(),
        bounds: Aabb::EMPTY,
    };
    drop_mismatched_attributes(&mut prim);
    if prim.normals.is_empty() {
        unindex(&mut prim);
        compute_flat_normals(&mut prim);
    }
    for &v in &prim.positions {
        prim.bounds.extend(v);
    }
    Some(prim)
}

fn to_triangle_list(mode: Mode, idx: &[u32]) -> Vec<u32> {
    match mode {
        Mode::TriangleStrip => (0..idx.len().saturating_sub(2))
            .flat_map(|i| {
                if i % 2 == 0 {
                    [idx[i], idx[i + 1], idx[i + 2]]
                } else {
                    [idx[i + 1], idx[i], idx[i + 2]]
                }
            })
            .collect(),
        Mode::TriangleFan => (1..idx.len().saturating_sub(1))
            .flat_map(|i| [idx[i], idx[i + 1], idx[0]])
            .collect(),
        _ => idx[..idx.len() - idx.len() % 3].to_vec(),
    }
}

/// Discards optional attributes whose length does not match the positions.
fn drop_mismatched_attributes(p: &mut Primitive) {
    let n = p.positions.len();
    if p.normals.len() != n {
        p.normals.clear();
    }
    if p.tangents.as_ref().is_some_and(|v| v.len() != n) {
        p.tangents = None;
    }
    if p.uv0.as_ref().is_some_and(|v| v.len() != n) {
        p.uv0 = None;
    }
    if p.uv1.as_ref().is_some_and(|v| v.len() != n) {
        p.uv1 = None;
    }
    if p.colors.as_ref().is_some_and(|v| v.len() != n) {
        p.colors = None;
    }
    if p.joints.as_ref().is_some_and(|v| v.len() != n)
        || p.weights.as_ref().is_some_and(|v| v.len() != n)
    {
        p.joints = None;
        p.weights = None;
    }
    for t in &mut p.targets {
        if t.positions.as_ref().is_some_and(|v| v.len() != n) {
            t.positions = None;
        }
        if t.normals.as_ref().is_some_and(|v| v.len() != n) {
            t.normals = None;
        }
        if t.tangents.as_ref().is_some_and(|v| v.len() != n) {
            t.tangents = None;
        }
    }
}

/// Expands indexed vertices so every triangle has its own three vertices.
fn unindex(p: &mut Primitive) {
    fn expand<T: Copy>(v: &[T], idx: &[u32]) -> Vec<T> {
        idx.iter().map(|&i| v[i as usize]).collect()
    }
    let idx = std::mem::take(&mut p.indices);
    p.positions = expand(&p.positions, &idx);
    p.tangents = p.tangents.as_deref().map(|v| expand(v, &idx));
    p.uv0 = p.uv0.as_deref().map(|v| expand(v, &idx));
    p.uv1 = p.uv1.as_deref().map(|v| expand(v, &idx));
    p.colors = p.colors.as_deref().map(|v| expand(v, &idx));
    p.joints = p.joints.as_deref().map(|v| expand(v, &idx));
    p.weights = p.weights.as_deref().map(|v| expand(v, &idx));
    for t in &mut p.targets {
        t.positions = t.positions.as_deref().map(|v| expand(v, &idx));
        t.normals = t.normals.as_deref().map(|v| expand(v, &idx));
        t.tangents = t.tangents.as_deref().map(|v| expand(v, &idx));
    }
    p.indices = (0..idx.len() as u32).collect();
}

/// Flat normals for an unindexed triangle list, as the glTF spec requires when
/// `NORMAL` is absent.
pub(crate) fn compute_flat_normals(p: &mut Primitive) {
    p.normals = p
        .positions
        .as_chunks::<3>()
        .0
        .iter()
        .flat_map(|t| {
            let n = (t[1] - t[0]).cross(t[2] - t[0]).normalize_or(Vec3::Y);
            [n, n, n]
        })
        .collect();
}

/// The lights and cameras the nodes place.
fn lights_and_cameras(document: &gltf::Document) -> (Vec<Light>, Vec<Camera>) {
    use gltf::khr_lights_punctual::Kind;
    let mut lights = Vec::new();
    let mut cameras = Vec::new();
    for node in document.nodes() {
        if let Some(light) = node.light() {
            let kind = match light.kind() {
                Kind::Directional => LightKind::Directional,
                Kind::Point => LightKind::Point,
                Kind::Spot {
                    inner_cone_angle,
                    outer_cone_angle,
                } => LightKind::Spot {
                    inner: inner_cone_angle,
                    outer: outer_cone_angle,
                },
            };
            lights.push(Light {
                name: light.name().map(str::to_owned),
                node: node.index(),
                kind,
                color: Vec3::from(light.color()),
                intensity: light.intensity(),
                range: light.range().filter(|r| *r > 0.0),
            });
        }
        if let Some(camera) = node.camera() {
            let projection = match camera.projection() {
                gltf::camera::Projection::Perspective(p) => Projection::Perspective {
                    yfov: p.yfov(),
                    aspect: p.aspect_ratio(),
                },
                gltf::camera::Projection::Orthographic(o) => Projection::Orthographic {
                    xmag: o.xmag(),
                    ymag: o.ymag(),
                },
            };
            cameras.push(Camera {
                name: camera.name().map(str::to_owned),
                node: node.index(),
                projection,
            });
        }
    }
    (lights, cameras)
}

/// Root nodes of the shown scene: the default scene, else the first scene,
/// else every node that is nobody's child.
fn scene_roots(document: &gltf::Document) -> Vec<usize> {
    match document
        .default_scene()
        .or_else(|| document.scenes().next())
    {
        Some(scene) => scene.nodes().map(|n| n.index()).collect(),
        None => {
            let mut is_child = vec![false; document.nodes().len()];
            for node in document.nodes() {
                for c in node.children() {
                    is_child[c.index()] = true;
                }
            }
            (0..is_child.len()).filter(|&i| !is_child[i]).collect()
        }
    }
}

/// The node tree with local transforms, for animation.
fn convert_nodes(document: &gltf::Document) -> (Vec<Node>, Vec<usize>) {
    let mut nodes: Vec<Node> = document
        .nodes()
        .map(|n| {
            let (t, r, s) = n.transform().decomposed();
            Node {
                name: n.name().map(str::to_owned),
                parent: None,
                children: n.children().map(|c| c.index()).collect(),
                translation: Vec3::from(t),
                rotation: Quat::from_array(r).normalize(),
                scale: Vec3::from(s),
                weights: n.weights().map(<[f32]>::to_vec),
            }
        })
        .collect();
    for i in 0..nodes.len() {
        for c in nodes[i].children.clone() {
            if let Some(child) = nodes.get_mut(c) {
                child.parent.get_or_insert(i);
            }
        }
    }
    (nodes, scene_roots(document))
}

fn convert_skin(skin: &gltf::Skin, data: &Data) -> Skin {
    let joints: Vec<usize> = skin.joints().map(|j| j.index()).collect();
    let mut inverse_bind: Vec<Mat4> = skin
        .inverse_bind_matrices()
        .and_then(|a| data.floats(&a))
        .filter(|(_, n)| *n == 16)
        .map(|(v, _)| {
            v.as_chunks::<16>()
                .0
                .iter()
                .map(Mat4::from_cols_array)
                .collect()
        })
        .unwrap_or_default();
    inverse_bind.resize(joints.len(), Mat4::IDENTITY);
    Skin {
        joints,
        inverse_bind,
    }
}

fn convert_animation(a: &gltf::Animation, data: &Data) -> Animation {
    let mut channels = Vec::new();
    for ch in a.channels() {
        let target = ch.target();
        let property = match target.property() {
            gltf::animation::Property::Translation => Property::Translation,
            gltf::animation::Property::Rotation => Property::Rotation,
            gltf::animation::Property::Scale => Property::Scale,
            gltf::animation::Property::MorphTargetWeights => Property::Weights,
        };
        let sampler = ch.sampler();
        let interpolation = match sampler.interpolation() {
            gltf::animation::Interpolation::Linear => Interpolation::Linear,
            gltf::animation::Interpolation::Step => Interpolation::Step,
            gltf::animation::Interpolation::CubicSpline => Interpolation::CubicSpline,
        };
        let Some((times, _)) = data.floats(&sampler.input()) else {
            continue;
        };
        let Some((values, _)) = data.floats(&sampler.output()) else {
            continue;
        };
        let per_key = if interpolation == Interpolation::CubicSpline {
            3
        } else {
            1
        };
        if times.is_empty() || values.len() % (times.len() * per_key) != 0 {
            continue;
        }
        channels.push(Channel {
            node: target.node().index(),
            property,
            interpolation,
            width: values.len() / (times.len() * per_key),
            times,
            values,
        });
    }
    let duration = channels
        .iter()
        .filter_map(|c| c.times.last().copied())
        .fold(0.0f32, f32::max);
    Animation {
        name: a.name().map(str::to_owned),
        channels,
        duration,
    }
}

/// Walks the scene tree and returns one instance per mesh-bearing node, or
/// one per `EXT_mesh_gpu_instancing` instance.
fn flatten_nodes(document: &gltf::Document, data: &Data) -> Vec<Instance> {
    let mut out = Vec::new();
    for root in scene_roots(document) {
        if let Some(node) = document.nodes().nth(root) {
            visit(document, data, &node, Mat4::IDENTITY, 0, &mut out);
        }
    }
    out
}

fn visit(
    document: &gltf::Document,
    data: &Data,
    node: &gltf::Node,
    parent: Mat4,
    depth: usize,
    out: &mut Vec<Instance>,
) {
    // Valid glTF node graphs are trees; the limit protects against cycles.
    if depth > 1024 {
        return;
    }
    let world = parent * Mat4::from_cols_array_2d(&node.transform().matrix());
    if let Some(mesh) = node.mesh() {
        let skin = node.skin().map(|s| s.index());
        let instance = |local: Mat4| Instance {
            mesh: mesh.index(),
            node_name: node.name().map(str::to_owned),
            // A skinned mesh is placed by its joints, not by its node.
            world: if skin.is_some() {
                Mat4::IDENTITY
            } else {
                world * local
            },
            node: node.index(),
            local,
            skin,
        };
        match node
            .extension_value("EXT_mesh_gpu_instancing")
            .and_then(|e| gpu_instances(document, data, e))
        {
            Some(list) => out.extend(list.into_iter().map(instance)),
            None => out.push(instance(Mat4::IDENTITY)),
        }
    }
    for child in node.children() {
        visit(document, data, &child, world, depth + 1, out);
    }
}
/// The local transforms of `EXT_mesh_gpu_instancing`.
fn gpu_instances(document: &gltf::Document, data: &Data, ext: &Value) -> Option<Vec<Mat4>> {
    let attributes = ext.get("attributes")?;
    let accessor = |name: &str| {
        let i = attributes.get(name)?.as_u64()? as usize;
        document.accessors().nth(i)
    };
    let t = accessor("TRANSLATION").and_then(|a| data.vec3(&a));
    let r = accessor("ROTATION").and_then(|a| data.vec4(&a));
    let s = accessor("SCALE").and_then(|a| data.vec3(&a));
    let count = [
        t.as_ref().map(Vec::len),
        r.as_ref().map(Vec::len),
        s.as_ref().map(Vec::len),
    ]
    .into_iter()
    .flatten()
    .max()?;
    Some(
        (0..count)
            .map(|i| {
                let tr = t
                    .as_ref()
                    .and_then(|v| v.get(i))
                    .copied()
                    .unwrap_or(Vec3::ZERO);
                let rot = r
                    .as_ref()
                    .and_then(|v| v.get(i))
                    .map_or(Quat::IDENTITY, |q| Quat::from_vec4(*q).normalize());
                let sc = s
                    .as_ref()
                    .and_then(|v| v.get(i))
                    .copied()
                    .unwrap_or(Vec3::ONE);
                Mat4::from_scale_rotation_translation(sc, rot, tr)
            })
            .collect(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strip_and_fan_become_lists() {
        assert_eq!(
            to_triangle_list(Mode::TriangleStrip, &[0, 1, 2, 3]),
            vec![0, 1, 2, 2, 1, 3]
        );
        assert_eq!(
            to_triangle_list(Mode::TriangleFan, &[0, 1, 2, 3]),
            vec![1, 2, 0, 2, 3, 0]
        );
        assert_eq!(
            to_triangle_list(Mode::Triangles, &[0, 1, 2, 3]),
            vec![0, 1, 2]
        );
    }

    #[test]
    fn texture_source_paths() {
        assert_eq!(texture_source_path("textures[3].source"), Some(3));
        assert_eq!(texture_source_path("textures[3].sampler"), None);
        assert_eq!(texture_source_path("images[0].uri"), None);
    }
}
