//! FBX (binary and ASCII) through ufbx, converted to the same [`Scene`] as
//! glTF.
//!
//! ufbx converts the file to glTF's conventions on load: Y up, right-handed,
//! metres (a transform on the root node, so animation and skinning stay
//! consistent), and standard parent-to-child scale inheritance (it
//! compensates Maya-style inherit modes). This module then maps:
//!
//! - nodes to [`Node`]s with their local transforms (pivots folded in);
//! - each mesh, split by material, to triangle [`Primitive`]s (polygons
//!   triangulated, vertices shared where every attribute matches, V flipped
//!   since FBX UVs start at the bottom);
//! - a node's geometric transform (FBX's offset of the geometry from its
//!   node) to [`Instance::local`];
//! - the first skin deformer of a mesh to a [`Skin`] (each cluster's
//!   geometry-to-bone matrix is the inverse bind matrix; the four largest
//!   weights per vertex are kept);
//! - blend shapes to morph targets (with their default weights);
//! - each animation stack, baked by ufbx into linear keys, to an
//!   [`Animation`] of node translation, rotation and scale;
//! - materials through ufbx's PBR view, which also covers classic
//!   Lambert/Phong materials. Separate metalness and roughness maps are not
//!   used (factors only).

use std::collections::HashMap;
use std::path::Path;

use glam::{Mat3, Mat4, Quat, Vec2, Vec3, Vec4};

use crate::load::{ImageSelection, LoadOptions, compute_flat_normals, decode_image_named, finish};
use crate::scene::*;
use crate::uri::Folder;
use crate::{Error, Result};

pub fn load_path(path: &Path, options: &LoadOptions) -> Result<Scene> {
    let bytes = std::fs::read(path)?;
    load_slice(&bytes, Folder::from_dir(path.parent()), options)
}

pub fn load_slice(bytes: &[u8], folder: Folder, options: &LoadOptions) -> Result<Scene> {
    let opts = ufbx::LoadOpts {
        target_axes: ufbx::CoordinateAxes {
            right: ufbx::CoordinateAxis::PositiveX,
            up: ufbx::CoordinateAxis::PositiveY,
            front: ufbx::CoordinateAxis::PositiveZ,
        },
        target_unit_meters: 1.0,
        space_conversion: ufbx::SpaceConversion::TransformRoot,
        inherit_mode_handling: ufbx::InheritModeHandling::Compensate,
        generate_missing_normals: true,
        load_external_files: false,
        ignore_missing_external_files: true,
        ignore_embedded: options.images == ImageSelection::None,
        ..Default::default()
    };
    let fbx = ufbx::load_memory(bytes, opts).map_err(|e| Error::Parse {
        format: "FBX",
        message: e.description.to_string(),
    })?;

    let mut warnings: Vec<Warning> = fbx
        .metadata
        .warnings
        .iter()
        .map(|w| Warning(w.description.to_string()))
        .collect();

    let wanted = wanted_textures(&fbx, options.images);
    let mut missing_files = Vec::new();
    let (textures, images) =
        convert_textures(&fbx, &wanted, folder, &mut warnings, &mut missing_files);
    let materials: Vec<Material> = fbx.materials.iter().map(|m| convert_material(m)).collect();

    let nodes: Vec<Node> = fbx.nodes.iter().map(|n| convert_node(n)).collect();
    let roots = vec![fbx.root_node.element.typed_id as usize];

    let skins: Vec<Skin> = fbx
        .skin_deformers
        .iter()
        .map(|s| Skin {
            joints: s
                .clusters
                .iter()
                .map(|c| {
                    c.bone_node
                        .as_ref()
                        .map_or(roots[0], |b| b.element.typed_id as usize)
                })
                .collect(),
            inverse_bind: s
                .clusters
                .iter()
                .map(|c| mat4(&c.geometry_to_bone))
                .collect(),
        })
        .collect();

    let mut skipped_faces = 0usize;
    let meshes: Vec<Mesh> = fbx
        .meshes
        .iter()
        .map(|m| convert_mesh(m, &mut skipped_faces))
        .collect();
    if skipped_faces > 0 {
        warnings.push(Warning(format!(
            "{skipped_faces} point or line face(s) are not shown"
        )));
    }

    let instances = fbx
        .nodes
        .iter()
        .filter_map(|n| {
            let mesh = n.mesh.as_ref()?;
            let skin = mesh
                .skin_deformers
                .first()
                .map(|s| s.element.typed_id as usize);
            Some(Instance {
                mesh: mesh.element.typed_id as usize,
                node_name: Some(n.element.name.to_string()).filter(|s| !s.is_empty()),
                world: if skin.is_some() {
                    Mat4::IDENTITY
                } else {
                    mat4(&n.geometry_to_world)
                },
                node: n.element.typed_id as usize,
                local: mat4(&n.geometry_to_node),
                skin,
            })
        })
        .collect();

    let animations = fbx
        .anim_stacks
        .iter()
        .filter_map(|stack| convert_animation(&fbx, stack, &mut warnings))
        .collect::<Vec<_>>();

    let info = ModelInfo {
        meshes: meshes.len(),
        primitives: meshes.iter().map(|m| m.primitives.len()).sum(),
        nodes: nodes.len(),
        materials: materials.len(),
        textures: textures.len(),
        images: images.iter().filter(|i| i.is_some()).count(),
        animations: animations.len(),
        skins: skins.len(),
        generator: generator(&fbx),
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
        lights: Vec::new(),
        cameras: Vec::new(),
        splats: None,
        bounds: Aabb::EMPTY,
        info,
        warnings,
        missing_files,
    })
}

/// The application that wrote the file, and the FBX version.
fn generator(fbx: &ufbx::Scene) -> Option<String> {
    let meta = &fbx.metadata;
    let app = &meta.latest_application;
    let name = if !app.name.is_empty() {
        format!("{} {}", app.name.trim(), app.version.trim())
    } else {
        meta.creator.trim().to_string()
    };
    let kind = if meta.ascii { "ASCII" } else { "binary" };
    let version = format!(
        "FBX {}.{} {kind}",
        meta.version / 1000,
        meta.version % 1000 / 100
    );
    Some(if name.trim().is_empty() {
        version
    } else {
        format!("{} ({version})", name.trim())
    })
}

fn vec3(v: ufbx::Vec3) -> Vec3 {
    Vec3::new(v.x as f32, v.y as f32, v.z as f32)
}

fn quat(q: ufbx::Quat) -> Quat {
    Quat::from_xyzw(q.x as f32, q.y as f32, q.z as f32, q.w as f32)
}

fn mat4(m: &ufbx::Matrix) -> Mat4 {
    Mat4::from_cols(
        Vec4::new(m.m00 as f32, m.m10 as f32, m.m20 as f32, 0.0),
        Vec4::new(m.m01 as f32, m.m11 as f32, m.m21 as f32, 0.0),
        Vec4::new(m.m02 as f32, m.m12 as f32, m.m22 as f32, 0.0),
        Vec4::new(m.m03 as f32, m.m13 as f32, m.m23 as f32, 1.0),
    )
}

fn convert_node(n: &ufbx::Node) -> Node {
    let t = &n.local_transform;
    Node {
        name: Some(n.element.name.to_string()).filter(|s| !s.is_empty()),
        parent: n.parent.as_ref().map(|p| p.element.typed_id as usize),
        children: n
            .children
            .iter()
            .map(|c| c.element.typed_id as usize)
            .collect(),
        translation: vec3(t.translation),
        rotation: quat(t.rotation).normalize(),
        scale: vec3(t.scale),
        weights: None,
    }
}

/// Which textures to decode, by ufbx texture index.
fn wanted_textures(fbx: &ufbx::Scene, selection: ImageSelection) -> Vec<bool> {
    let mut wanted = vec![false; fbx.textures.len()];
    if selection == ImageSelection::None {
        return wanted;
    }
    for m in fbx.materials.iter() {
        let p = &m.pbr;
        let mut maps = vec![&p.base_color, &p.emission_color];
        if selection == ImageSelection::All {
            maps.extend([&p.normal_map, &p.ambient_occlusion]);
        }
        for map in maps {
            if let Some(t) = &map.texture {
                wanted[t.element.typed_id as usize] = true;
            }
        }
    }
    wanted
}

/// One [`Texture`] per ufbx texture, each with its own image slot; the same
/// file is decoded once.
/// `missing` collects the texture files not found beside the model.
fn convert_textures(
    fbx: &ufbx::Scene,
    wanted: &[bool],
    folder: Folder,
    warnings: &mut Vec<Warning>,
    missing: &mut Vec<String>,
) -> (Vec<Texture>, Vec<Option<Image>>) {
    let mut textures = Vec::new();
    let mut images: Vec<Option<Image>> = Vec::new();
    let mut by_file: HashMap<String, usize> = HashMap::new();
    for (i, t) in fbx.textures.iter().enumerate() {
        // A layered or shader texture: use its first file.
        let file = if t.has_file || !t.content.is_empty() {
            t
        } else {
            t.file_textures.first().map_or(t, |f| f)
        };
        let wrap = |w: ufbx::WrapMode| match w {
            ufbx::WrapMode::Clamp => Wrap::ClampToEdge,
            _ => Wrap::Repeat,
        };
        let sampler = Sampler {
            wrap_u: wrap(file.wrap_u),
            wrap_v: wrap(file.wrap_v),
            nearest: false,
        };
        let key = if file.content.is_empty() {
            file.filename.to_string()
        } else {
            format!("embedded:{}", file.element.element_id)
        };
        let image = if !wanted[i] {
            None
        } else if let Some(&index) = by_file.get(&key) {
            Some(index)
        } else {
            let decoded = texture_bytes(file, folder)
                .and_then(|bytes| decode_image_named(&bytes, Some(&file.filename)));
            let image = match decoded {
                Ok((width, height, rgba)) => Some(Image {
                    name: Some(file.filename.to_string()).filter(|s| !s.is_empty()),
                    width,
                    height,
                    rgba,
                }),
                Err(e) => {
                    if e == NOT_FOUND
                        && let Some(rel) = wanted_path(file)
                        && !missing.contains(&rel)
                    {
                        missing.push(rel);
                    }
                    let name = if file.filename.is_empty() {
                        file.element.name.to_string()
                    } else {
                        file.filename.to_string()
                    };
                    warnings.push(Warning(format!("texture {name}: {e}")));
                    None
                }
            };
            images.push(image);
            by_file.insert(key, images.len() - 1);
            Some(images.len() - 1)
        };
        textures.push(Texture { image, sampler });
    }
    (textures, images)
}

/// The image file of a texture: embedded in the FBX, or found next to it.
fn texture_bytes(t: &ufbx::Texture, folder: Folder) -> std::result::Result<Vec<u8>, String> {
    if !t.content.is_empty() {
        return Ok(t.content.to_vec());
    }
    if t.filename.is_empty() && t.relative_filename.is_empty() {
        return Err("no file name".into());
    }
    if folder.is_none() {
        return Err("external file (no folder to look in)".into());
    }
    // Paths relative to the model's folder.
    let mut candidates: Vec<String> = Vec::new();
    if !t.relative_filename.is_empty() {
        candidates.push(normalise(&t.relative_filename));
    }
    // The file name alone, beside the model or in a textures folder:
    // paths in FBX files often point to the author's machine.
    let name = Path::new(&normalise(&t.filename))
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    if !name.is_empty() {
        for sub in ["", "textures", "Textures", "tex", "images"] {
            candidates.push(Path::new(sub).join(&name).to_string_lossy().into_owned());
        }
    }
    if let Some(bytes) = candidates.iter().find_map(|p| folder.read(p).ok()) {
        return Ok(bytes);
    }
    // Where the author had it, on this machine.
    if let Folder::Disk(_) = folder
        && !t.absolute_filename.is_empty()
        && let Ok(bytes) = std::fs::read(normalise(&t.absolute_filename))
    {
        return Ok(bytes);
    }
    Err(NOT_FOUND.into())
}

/// What [`texture_bytes`] says when no candidate file exists.
const NOT_FOUND: &str = "file not found";

/// Where a texture file should be relative to the model: its relative
/// path, else its file name.
fn wanted_path(t: &ufbx::Texture) -> Option<String> {
    let rel = normalise(&t.relative_filename).replace('\\', "/");
    let rel = rel.trim_start_matches("./").to_string();
    if !rel.is_empty() && !rel.starts_with('/') && !rel.contains(':') {
        return Some(rel);
    }
    let name = t.filename.replace('\\', "/");
    let base = name.rsplit('/').next().unwrap_or_default().trim();
    (!base.is_empty()).then(|| base.to_string())
}

/// A path from the file with separators for this platform.
fn normalise(path: &str) -> String {
    if cfg!(windows) {
        path.replace('/', "\\")
    } else {
        path.replace('\\', "/")
    }
}

fn convert_material(m: &ufbx::Material) -> Material {
    let p = &m.pbr;
    let value = |map: &ufbx::MaterialMap, default: f32| {
        if map.has_value {
            map.value_vec4.x as f32
        } else {
            default
        }
    };
    let colour = |map: &ufbx::MaterialMap, default: Vec3| {
        if map.has_value {
            Vec3::new(
                map.value_vec4.x as f32,
                map.value_vec4.y as f32,
                map.value_vec4.z as f32,
            )
        } else {
            default
        }
    };
    let tex = |map: &ufbx::MaterialMap| {
        map.texture
            .as_ref()
            .filter(|_| map.texture_enabled)
            .map(|t| TexRef {
                texture: t.element.typed_id as usize,
                tex_coord: 0,
                transform: uv_transform(t),
            })
    };

    let base_texture = tex(&p.base_color);
    let mut base = colour(&p.base_color, Vec3::ONE) * value(&p.base_factor, 1.0);
    // Some exporters write a black diffuse colour next to a texture, which
    // would hide it.
    if base_texture.is_some() && base.max_element() < 0.01 {
        base = Vec3::ONE;
    }
    let opacity = value(&p.opacity, 1.0).clamp(0.0, 1.0);
    let opacity_texture = p.opacity.texture.as_ref().map(|t| t.element.typed_id);
    let base_texture_id = p.base_color.texture.as_ref().map(|t| t.element.typed_id);
    let alpha_mode = if opacity < 0.999 {
        AlphaMode::Blend
    } else if opacity_texture.is_some() && opacity_texture == base_texture_id {
        // Transparency read from the colour texture's alpha: usually a
        // cut-out (leaves, fences).
        AlphaMode::Mask
    } else {
        AlphaMode::Opaque
    };
    let emissive_texture = tex(&p.emission_color);
    let emissive = colour(&p.emission_color, Vec3::ZERO) * value(&p.emission_factor, 1.0);

    Material {
        name: Some(m.element.name.to_string()).filter(|s| !s.is_empty()),
        base_color: base.extend(opacity),
        base_color_texture: base_texture,
        metallic: value(&p.metalness, 0.0).clamp(0.0, 1.0),
        roughness: value(&p.roughness, 0.5).clamp(0.0, 1.0),
        metallic_roughness_texture: None,
        normal_texture: tex(&p.normal_map),
        normal_scale: 1.0,
        occlusion_texture: tex(&p.ambient_occlusion),
        occlusion_strength: 1.0,
        emissive: if emissive_texture.is_some() && emissive.max_element() < 0.01 {
            Vec3::ONE
        } else {
            emissive
        },
        emissive_texture,
        alpha_mode,
        alpha_cutoff: 0.5,
        double_sided: m.features.double_sided.enabled,
        unlit: m.features.unlit.enabled,
        specular_f0: Vec3::splat(0.04),
        transmission: 0.0,
    }
}

/// A texture's UV transform, adjusted for the flipped V of the vertices.
fn uv_transform(t: &ufbx::Texture) -> Option<UvTransform> {
    if !t.has_uv_transform {
        return None;
    }
    let m = &t.uv_to_texture;
    let fbx = Mat3::from_cols(
        Vec3::new(m.m00 as f32, m.m10 as f32, 0.0),
        Vec3::new(m.m01 as f32, m.m11 as f32, 0.0),
        Vec3::new(m.m03 as f32, m.m13 as f32, 1.0),
    );
    // (u, v) -> (u, 1 - v), its own inverse.
    let flip = Mat3::from_cols(Vec3::X, Vec3::new(0.0, -1.0, 0.0), Vec3::new(0.0, 1.0, 1.0));
    Some(UvTransform {
        matrix: flip * fbx * flip,
    })
}

fn convert_mesh(m: &ufbx::Mesh, skipped_faces: &mut usize) -> Mesh {
    *skipped_faces += m.num_point_faces + m.num_line_faces;
    let skin = m.skin_deformers.first();
    let blend = m.blend_deformers.first();
    let mut tri = vec![0u32; m.max_face_triangles.max(1) * 3];
    let mut primitives = Vec::new();
    for part in m.material_parts.iter() {
        if part.num_triangles == 0 {
            continue;
        }
        let material = m
            .materials
            .get(part.index as usize)
            .map(|mat| mat.element.typed_id as usize);
        let mut prim = Primitive {
            material,
            ..Default::default()
        };
        let mut corners: Vec<u32> = Vec::new();
        for &f in part.face_indices.iter() {
            let n = m.triangulate_face(&mut tri, m.faces[f as usize]) as usize;
            corners.extend_from_slice(&tri[..n * 3]);
        }
        build_primitive(
            &mut prim,
            m,
            &corners,
            skin.map(|s| &**s),
            blend.map(|b| &**b),
        );
        primitives.push(prim);
    }
    Mesh {
        name: Some(m.element.name.to_string()).filter(|s| !s.is_empty()),
        weights: blend.map_or_else(Vec::new, |b| {
            b.channels.iter().map(|c| c.weight as f32).collect()
        }),
        primitives,
    }
}

/// Fills a primitive from mesh corners (indices into the mesh's per-corner
/// attributes, three per triangle), sharing vertices whose attributes match.
fn build_primitive(
    prim: &mut Primitive,
    m: &ufbx::Mesh,
    corners: &[u32],
    skin: Option<&ufbx::SkinDeformer>,
    blend: Option<&ufbx::BlendDeformer>,
) {
    let uv1 = m.uv_sets.get(1).map(|s| &s.vertex_uv).filter(|v| v.exists);
    let index_of = |v: &[u32], exists: bool, i: usize| if exists { v[i] } else { 0 };
    let mut shared: HashMap<[u32; 5], u32> = HashMap::new();
    let mut positions = Vec::new();
    let mut normals = Vec::new();
    let mut uv0 = Vec::new();
    let mut uv1s = Vec::new();
    let mut colors = Vec::new();
    let mut control_points = Vec::new();
    for &c in corners {
        let i = c as usize;
        let key = [
            m.vertex_position.indices[i],
            index_of(&m.vertex_normal.indices, m.vertex_normal.exists, i),
            index_of(&m.vertex_uv.indices, m.vertex_uv.exists, i),
            uv1.map_or(0, |u| u.indices[i]),
            index_of(&m.vertex_color.indices, m.vertex_color.exists, i),
        ];
        let next = positions.len() as u32;
        let index = *shared.entry(key).or_insert_with(|| {
            positions.push(vec3(m.vertex_position[i]));
            if m.vertex_normal.exists {
                normals.push(vec3(m.vertex_normal[i]).normalize_or(Vec3::Y));
            }
            if m.vertex_uv.exists {
                let uv = m.vertex_uv[i];
                uv0.push(Vec2::new(uv.x as f32, 1.0 - uv.y as f32));
            }
            if let Some(u) = uv1 {
                let uv = u[i];
                uv1s.push(Vec2::new(uv.x as f32, 1.0 - uv.y as f32));
            }
            if m.vertex_color.exists {
                let c = m.vertex_color[i];
                colors.push(Vec4::new(c.x as f32, c.y as f32, c.z as f32, c.w as f32));
            }
            control_points.push(m.vertex_indices[i]);
            next
        });
        prim.indices.push(index);
    }

    for p in &positions {
        prim.bounds.extend(*p);
    }
    prim.positions = positions;
    prim.uv0 = (!uv0.is_empty()).then_some(uv0);
    prim.uv1 = (!uv1s.is_empty()).then_some(uv1s);
    prim.colors = (!colors.is_empty()).then_some(colors);

    if let Some(skin) = skin.filter(|s| !s.vertices.is_empty()) {
        let (joints, weights) = control_points
            .iter()
            .map(|&cp| skin_weights(skin, cp as usize))
            .unzip();
        prim.joints = Some(joints);
        prim.weights = Some(weights);
    }
    if let Some(blend) = blend {
        prim.targets = blend
            .channels
            .iter()
            .map(|ch| morph_target(ch, &control_points, m.num_vertices))
            .collect();
    }

    if normals.len() == prim.positions.len() {
        prim.normals = normals;
    } else {
        // Without normals (rare: ufbx generates missing ones), use flat
        // normals on separate triangles.
        let idx = std::mem::take(&mut prim.indices);
        prim.positions = idx.iter().map(|&i| prim.positions[i as usize]).collect();
        prim.uv0 = None;
        prim.uv1 = None;
        prim.colors = None;
        prim.joints = None;
        prim.weights = None;
        prim.targets.clear();
        prim.indices = (0..prim.positions.len() as u32).collect();
        compute_flat_normals(prim);
    }
}

/// The four largest skin weights of a control point, normalised.
fn skin_weights(skin: &ufbx::SkinDeformer, cp: usize) -> ([u16; 4], Vec4) {
    let Some(v) = skin.vertices.get(cp) else {
        return ([0; 4], Vec4::ZERO);
    };
    let begin = v.weight_begin as usize;
    let mut found: Vec<(u32, f32)> = (begin..begin + v.num_weights as usize)
        .filter_map(|i| skin.weights.get(i))
        .map(|w| (w.cluster_index, w.weight as f32))
        .collect();
    found.sort_by(|a, b| b.1.total_cmp(&a.1));
    found.truncate(4);
    let total: f32 = found.iter().map(|w| w.1).sum();
    let mut joints = [0u16; 4];
    let mut weights = [0f32; 4];
    for (k, (j, w)) in found.into_iter().enumerate() {
        joints[k] = j.min(u16::MAX as u32) as u16;
        weights[k] = if total > 0.0 { w / total } else { 0.0 };
    }
    (joints, Vec4::from(weights))
}

/// A blend shape channel as per-vertex position (and normal) offsets.
fn morph_target(
    ch: &ufbx::BlendChannel,
    control_points: &[u32],
    num_vertices: usize,
) -> MorphTarget {
    let Some(shape) = ch.target_shape.as_ref() else {
        return MorphTarget::default();
    };
    let mut pos = vec![Vec3::ZERO; num_vertices];
    let mut nrm = vec![Vec3::ZERO; num_vertices];
    let has_normals = !shape.normal_offsets.is_empty();
    for (k, &v) in shape.offset_vertices.iter().enumerate() {
        let Some(slot) = pos.get_mut(v as usize) else {
            continue;
        };
        *slot = shape
            .position_offsets
            .get(k)
            .map_or(Vec3::ZERO, |&o| vec3(o));
        if has_normals {
            nrm[v as usize] = shape.normal_offsets.get(k).map_or(Vec3::ZERO, |&o| vec3(o));
        }
    }
    let at = |v: &[Vec3]| {
        control_points
            .iter()
            .map(|&cp| v.get(cp as usize).copied().unwrap_or(Vec3::ZERO))
            .collect::<Vec<_>>()
    };
    MorphTarget {
        positions: Some(at(&pos)),
        normals: has_normals.then(|| at(&nrm)),
        tangents: None,
    }
}

/// An animation stack baked to linear keys of each node's local transform.
fn convert_animation(
    fbx: &ufbx::Scene,
    stack: &ufbx::AnimStack,
    warnings: &mut Vec<Warning>,
) -> Option<Animation> {
    let opts = ufbx::BakeOpts {
        trim_start_time: true,
        ..Default::default()
    };
    let baked = match ufbx::bake_anim(fbx, &stack.anim, opts) {
        Ok(b) => b,
        Err(e) => {
            warnings.push(Warning(format!(
                "animation {}: {}",
                stack.element.name, e.description
            )));
            return None;
        }
    };
    let mut channels = Vec::new();
    let mut duration = 0f32;
    for node in baked.nodes.iter() {
        let target = node.typed_id as usize;
        let mut push = |property, times: Vec<f32>, values: Vec<f32>, width| {
            if let Some(&last) = times.last() {
                duration = duration.max(last);
                channels.push(Channel {
                    node: target,
                    property,
                    interpolation: Interpolation::Linear,
                    times,
                    values,
                    width,
                });
            }
        };
        let vec3_keys = |keys: &[ufbx::BakedVec3]| {
            let times = keys.iter().map(|k| k.time as f32).collect();
            let values = keys
                .iter()
                .flat_map(|k| [k.value.x as f32, k.value.y as f32, k.value.z as f32])
                .collect();
            (times, values)
        };
        let (t, v) = vec3_keys(&node.translation_keys);
        push(Property::Translation, t, v, 3);
        let (t, v) = vec3_keys(&node.scale_keys);
        push(Property::Scale, t, v, 3);
        let times = node.rotation_keys.iter().map(|k| k.time as f32).collect();
        let values = node
            .rotation_keys
            .iter()
            .flat_map(|k| quat(k.value).normalize().to_array())
            .collect();
        push(Property::Rotation, times, values, 4);
    }
    if channels.is_empty() {
        return None;
    }
    Some(Animation {
        name: Some(stack.element.name.to_string()).filter(|s| !s.is_empty()),
        channels,
        duration,
    })
}
