use std::path::Path;

use glam::{Mat4, Vec2, Vec3, Vec4};
use gltf::mesh::Mode;
use gltf::texture::{MagFilter, WrappingMode};

use crate::scene::*;
use crate::{Error, Result, uri};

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
}

/// Loads a `.glb` or `.gltf` file. External buffers and images are resolved
/// relative to the file's folder.
pub fn load_path(path: &Path, options: &LoadOptions) -> Result<Scene> {
    let bytes = std::fs::read(path)?;
    load_slice(&bytes, path.parent(), options)
}

/// Loads a `.glb` or `.gltf` file from memory. `base_dir` is the folder used to
/// resolve external URIs; with `None`, only embedded data can be used.
pub fn load_slice(bytes: &[u8], base_dir: Option<&Path>, options: &LoadOptions) -> Result<Scene> {
    let gltf::Gltf { document, blob } = gltf::Gltf::from_slice(bytes)?;
    let mut warnings = Vec::new();

    let buffers = load_buffers(&document, blob, base_dir, &mut warnings);
    let materials: Vec<Material> = document.materials().map(convert_material).collect();
    let wanted = wanted_images(&document, options.images);
    let images = load_images(&document, &buffers, base_dir, &wanted, &mut warnings);
    let textures = document.textures().map(convert_texture).collect();

    let get_buffer = |b: gltf::Buffer| buffers.get(b.index()).and_then(|d| d.as_deref());
    let mut skipped_modes = 0usize;
    let meshes: Vec<Mesh> = document
        .meshes()
        .map(|mesh| Mesh {
            name: mesh.name().map(str::to_owned),
            primitives: mesh
                .primitives()
                .filter_map(|p| {
                    let prim = convert_primitive(&p, &get_buffer);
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

    let instances = flatten_nodes(&document);

    let mut bounds = Aabb::EMPTY;
    let mut info = ModelInfo {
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
    for inst in &instances {
        for prim in &meshes[inst.mesh].primitives {
            info.triangles += prim.triangle_count();
            info.vertices += prim.positions.len();
            for &p in &prim.positions {
                bounds.extend(inst.world.transform_point3(p));
            }
        }
    }
    if info.triangles == 0 {
        return Err(Error::Empty);
    }

    Ok(Scene {
        meshes,
        instances,
        materials,
        textures,
        images,
        bounds,
        info,
        warnings,
    })
}

fn load_buffers(
    document: &gltf::Document,
    mut blob: Option<Vec<u8>>,
    base_dir: Option<&Path>,
    warnings: &mut Vec<Warning>,
) -> Vec<Option<Vec<u8>>> {
    document
        .buffers()
        .map(|buffer| {
            let data = match buffer.source() {
                gltf::buffer::Source::Bin => blob
                    .take()
                    .ok_or_else(|| "GLB binary chunk is missing".to_string()),
                gltf::buffer::Source::Uri(u) => uri::read(u, base_dir),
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
                ];
                for t in used.into_iter().flatten().map(|info| info.texture()) {
                    wanted[t.source().index()] = true;
                }
            }
            wanted
        }
    }
}

fn load_images(
    document: &gltf::Document,
    buffers: &[Option<Vec<u8>>],
    base_dir: Option<&Path>,
    wanted: &[bool],
    warnings: &mut Vec<Warning>,
) -> Vec<Option<Image>> {
    document
        .images()
        .map(|image| {
            if !wanted[image.index()] {
                return None;
            }
            let encoded: std::result::Result<std::borrow::Cow<[u8]>, String> = match image.source()
            {
                gltf::image::Source::View { view, .. } => buffers
                    .get(view.buffer().index())
                    .and_then(|b| b.as_deref())
                    .and_then(|b| b.get(view.offset()..view.offset() + view.length()))
                    .map(std::borrow::Cow::Borrowed)
                    .ok_or_else(|| "its buffer view is missing".to_string()),
                gltf::image::Source::Uri { uri: u, .. } => {
                    uri::read(u, base_dir).map(std::borrow::Cow::Owned)
                }
            };
            let decoded = encoded.and_then(|bytes| {
                image::load_from_memory(&bytes).map_err(|e| format!("cannot decode: {e}"))
            });
            match decoded {
                Ok(img) => {
                    let rgba = img.into_rgba8();
                    Some(Image {
                        name: image.name().map(str::to_owned),
                        width: rgba.width(),
                        height: rgba.height(),
                        rgba: rgba.into_raw(),
                    })
                }
                Err(e) => {
                    let label = image.name().map_or(String::new(), |n| format!(" `{n}`"));
                    warnings.push(Warning(format!("image {}{label}: {e}", image.index())));
                    None
                }
            }
        })
        .collect()
}

fn convert_texture(texture: gltf::Texture) -> Texture {
    let s = texture.sampler();
    let wrap = |w: WrappingMode| match w {
        WrappingMode::ClampToEdge => Wrap::ClampToEdge,
        WrappingMode::MirroredRepeat => Wrap::MirroredRepeat,
        WrappingMode::Repeat => Wrap::Repeat,
    };
    Texture {
        image: Some(texture.source().index()),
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
    Material {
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
    }
}

fn is_triangles(mode: Mode) -> bool {
    matches!(
        mode,
        Mode::Triangles | Mode::TriangleStrip | Mode::TriangleFan
    )
}

fn convert_primitive<'a, 's, F>(p: &'a gltf::Primitive, get_buffer: &F) -> Option<Primitive>
where
    F: Clone + Fn(gltf::Buffer<'a>) -> Option<&'s [u8]>,
{
    if !is_triangles(p.mode()) {
        return None;
    }
    let reader = p.reader(get_buffer.clone());
    let positions: Vec<Vec3> = reader.read_positions()?.map(Vec3::from).collect();
    let n = positions.len() as u32;
    let raw_indices: Vec<u32> = match reader.read_indices() {
        Some(i) => i.into_u32().collect(),
        None => (0..n).collect(),
    };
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
        normals: reader
            .read_normals()
            .map(|it| it.map(Vec3::from).collect())
            .unwrap_or_default(),
        tangents: reader
            .read_tangents()
            .map(|it| it.map(Vec4::from).collect()),
        uv0: reader
            .read_tex_coords(0)
            .map(|it| it.into_f32().map(Vec2::from).collect()),
        uv1: reader
            .read_tex_coords(1)
            .map(|it| it.into_f32().map(Vec2::from).collect()),
        colors: reader
            .read_colors(0)
            .map(|it| it.into_rgba_f32().map(Vec4::from).collect()),
        positions,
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
    p.indices = (0..idx.len() as u32).collect();
}

/// Flat normals for an unindexed triangle list, as the glTF spec requires when
/// `NORMAL` is absent.
fn compute_flat_normals(p: &mut Primitive) {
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

/// Walks the default scene (or the first scene, or every root node when the
/// file has no scenes) and returns one instance per mesh-bearing node.
fn flatten_nodes(document: &gltf::Document) -> Vec<Instance> {
    let roots: Vec<gltf::Node> = match document
        .default_scene()
        .or_else(|| document.scenes().next())
    {
        Some(scene) => scene.nodes().collect(),
        None => {
            let mut is_child = vec![false; document.nodes().len()];
            for node in document.nodes() {
                for c in node.children() {
                    is_child[c.index()] = true;
                }
            }
            document.nodes().filter(|n| !is_child[n.index()]).collect()
        }
    };
    let mut out = Vec::new();
    for root in roots {
        visit(&root, Mat4::IDENTITY, 0, &mut out);
    }
    out
}

fn visit(node: &gltf::Node, parent: Mat4, depth: usize, out: &mut Vec<Instance>) {
    // Valid glTF node graphs are trees; the limit protects against cycles.
    if depth > 1024 {
        return;
    }
    let world = parent * Mat4::from_cols_array_2d(&node.transform().matrix());
    if let Some(mesh) = node.mesh() {
        out.push(Instance {
            mesh: mesh.index(),
            node_name: node.name().map(str::to_owned),
            world,
        });
    }
    for child in node.children() {
        visit(&child, world, depth + 1, out);
    }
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
}
