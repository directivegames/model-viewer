//! USD (`.usd`, `.usda`, `.usdc`, `.usdz`) through openusd, converted to the
//! same [`Scene`] as glTF.
//!
//! The stage is composed (references, payloads, variants, instancing), then
//! every visible `Mesh` that is not a guide or proxy is drawn at its
//! world transform at the default time:
//!
//! - faces are fan-triangulated, `leftHanded` meshes reversed;
//! - normals, the first `texCoord2f` primvar (`st` preferred) and
//!   `displayColor` / `displayOpacity` are read with any interpolation and
//!   indexing; V is flipped (USD's UV origin is at the bottom);
//! - `materialBind` subsets split a mesh into one primitive per material;
//! - materials come from `UsdPreviewSurface` (base, emissive, normal and
//!   occlusion textures; metallic, roughness, opacity and IOR as factors);
//! - the stage's up axis and `metersPerUnit` become a transform on one root
//!   node, so the model is Y up in metres like glTF.
//!
//! Not converted yet: skinning (`UsdSkel`; meshes show their authored
//! points), time-sampled animation, and the built-in shapes (Cube, Sphere,
//! ...), which are counted in a warning.

use std::collections::HashMap;
use std::io::{Cursor, Read};
use std::path::{Path, PathBuf};

use glam::{Mat4, Quat, Vec2, Vec3, Vec4};
use openusd::usd::SchemaBase;
use openusd::{ar, gf, sdf, usd};
use openusd_schemas::geom::{
    self, GprimSchema, ImageableExt, MeshSchema, PointBasedExt, PointBasedSchema, SubsetSchema,
};
use openusd_schemas::shade;

use crate::load::{ImageSelection, LoadOptions, compute_flat_normals, decode_image_named, finish};
use crate::scene::*;
use crate::{Error, Result};

fn parse_error(e: impl std::fmt::Display) -> Error {
    Error::Parse {
        format: "USD",
        message: e.to_string(),
    }
}

pub fn load_path(path: &Path, options: &LoadOptions) -> Result<Scene> {
    let name = path
        .to_str()
        .ok_or_else(|| parse_error("the file path is not valid Unicode"))?;
    // Checked here so a missing file reads as an I/O error, like glTF's.
    std::fs::metadata(path)?;
    let stage = usd::Stage::builder()
        .schema_registry(openusd_schemas::schema_registry())
        .open(name)
        .map_err(parse_error)?;
    let assets = Assets::Files {
        resolver: ar::DefaultResolver::new(),
        dir: path.parent().map(Path::to_path_buf),
    };
    convert(&stage, &assets, options)
}

pub fn load_slice(bytes: &[u8], base_dir: Option<&Path>, options: &LoadOptions) -> Result<Scene> {
    let (layer_bytes, assets) = if bytes.starts_with(b"PK\x03\x04") {
        let package = Package::read(bytes)?;
        let root = package
            .root_layer()
            .ok_or_else(|| parse_error("no USD layer in the archive"))?;
        (root, Assets::Package(package))
    } else {
        (
            bytes.to_vec(),
            Assets::Files {
                resolver: ar::DefaultResolver::new(),
                dir: base_dir.map(Path::to_path_buf),
            },
        )
    };
    let layer = sdf::Layer::from_bytes("model", layer_bytes).map_err(parse_error)?;
    let stage = usd::Stage::builder()
        .schema_registry(openusd_schemas::schema_registry())
        .open_layer(layer)
        .map_err(parse_error)?;
    convert(&stage, &assets, options)
}

/// A `.usdz` held in memory: its files by path. The first USD file is the
/// root layer (the format requires it to come first).
struct Package {
    files: Vec<(String, Vec<u8>)>,
}

impl Package {
    fn read(bytes: &[u8]) -> Result<Package> {
        let mut zip = zip::ZipArchive::new(Cursor::new(bytes)).map_err(parse_error)?;
        let mut files = Vec::new();
        for i in 0..zip.len() {
            let mut f = zip.by_index(i).map_err(parse_error)?;
            if f.is_dir() {
                continue;
            }
            let mut data = Vec::new();
            f.read_to_end(&mut data).map_err(parse_error)?;
            let name = f.name().map(|n| n.to_string()).unwrap_or_default();
            files.push((name, data));
        }
        Ok(Package { files })
    }

    fn root_layer(&self) -> Option<Vec<u8>> {
        self.files
            .iter()
            .find(|(name, _)| {
                let lower = name.to_ascii_lowercase();
                [".usd", ".usda", ".usdc"]
                    .iter()
                    .any(|e| lower.ends_with(e))
            })
            .map(|(_, data)| data.clone())
    }

    fn get(&self, path: &str) -> Option<Vec<u8>> {
        let want = clean(path);
        self.files
            .iter()
            .find(|(name, _)| clean(name) == want)
            .map(|(_, data)| data.clone())
    }
}

/// A path inside a package, without `./` and with `/` separators.
fn clean(path: &str) -> String {
    let p = path.replace('\\', "/");
    p.trim_start_matches("./").to_string()
}

/// Where texture files come from.
enum Assets {
    /// Resolved by openusd (files, and files inside `.usdz` on disk), else
    /// relative to the model's folder.
    Files {
        resolver: ar::DefaultResolver,
        dir: Option<PathBuf>,
    },
    /// Inside an in-memory `.usdz`.
    Package(Package),
}

impl Assets {
    fn read(&self, asset: &sdf::AssetPath) -> std::result::Result<Vec<u8>, String> {
        let authored = asset.asset_path();
        match self {
            Assets::Package(p) => {
                // `pkg.usdz[textures/a.png]`: the part inside the brackets.
                let inner = ar::split_package_relative_path_inner(authored)
                    .map_or_else(|| authored.to_string(), |(_, inner)| inner);
                p.get(&inner)
                    .ok_or_else(|| "file not found in the archive".into())
            }
            Assets::Files { resolver, dir } => {
                use ar::Resolver;
                if let Some(resolved) = asset.resolved_path().filter(|r| !r.is_empty()) {
                    let mut data = Vec::new();
                    if let Ok(mut a) = resolver.open_asset(&ar::ResolvedPath::new(resolved))
                        && a.read_to_end(&mut data).is_ok()
                    {
                        return Ok(data);
                    }
                }
                match dir {
                    Some(d) => {
                        std::fs::read(d.join(clean(authored))).map_err(|_| "file not found".into())
                    }
                    None => Err("external file (no folder to look in)".into()),
                }
            }
        }
    }
}

fn vec3(v: gf::Vec3f) -> Vec3 {
    Vec3::new(v.x, v.y, v.z)
}

/// USD matrices act on row vectors, so their row-major data is glam's
/// column-major layout of the same transform.
fn mat4(m: gf::Mat4d) -> Mat4 {
    let a: [f64; 16] = m.into();
    Mat4::from_cols_array(&a.map(|x| x as f32))
}

/// A value at the default time, else at the stage's start (attributes that
/// only have time samples).
fn value<T>(attr: &usd::Attribute, start: f64) -> Option<T>
where
    T: openusd::vt::FromValue,
    T::Error: Into<openusd::Error>,
{
    match attr.get::<T>() {
        Ok(Some(v)) => Some(v),
        _ => attr.get_at::<T>(usd::TimeCode::new(start)).ok().flatten(),
    }
}

/// A primvar's values, indices expanded, with its interpolation.
struct Primvar<T> {
    values: Vec<T>,
    interpolation: geom::Interpolation,
}

impl<T: Copy> Primvar<T> {
    /// The value at one triangle corner.
    fn at(&self, face: usize, point: usize, corner: usize) -> Option<T> {
        let i = match self.interpolation {
            geom::Interpolation::Constant => 0,
            geom::Interpolation::Uniform => face,
            geom::Interpolation::Vertex | geom::Interpolation::Varying => point,
            geom::Interpolation::FaceVarying => corner,
        };
        self.values.get(i).copied()
    }
}

fn primvar<T, F>(pv: &geom::Primvar, start: f64, map: impl Fn(F) -> T) -> Option<Primvar<T>>
where
    F: Clone,
    Vec<F>: openusd::vt::FromValue,
    <Vec<F> as TryFrom<openusd::vt::Value>>::Error: Into<openusd::Error>,
{
    let raw: Vec<F> = match pv.flattened::<Vec<F>>(None) {
        Ok(Some(v)) => v,
        _ => pv
            .flattened::<Vec<F>>(usd::TimeCode::new(start))
            .ok()
            .flatten()?,
    };
    Some(Primvar {
        values: raw.into_iter().map(map).collect(),
        interpolation: pv.interpolation().unwrap_or_default(),
    })
}

/// Materials converted so far, by material prim path (and double-sidedness,
/// which USD sets on the mesh).
struct Materials<'a> {
    stage: &'a usd::Stage,
    assets: &'a Assets,
    selection: ImageSelection,
    materials: Vec<Material>,
    by_path: HashMap<(String, bool), usize>,
    textures: Vec<Texture>,
    images: Vec<Option<Image>>,
    by_asset: HashMap<String, usize>,
    warnings: Vec<Warning>,
    /// Texture files not found beside the model.
    missing: Vec<String>,
}

impl Materials<'_> {
    /// The material bound to `prim` (a mesh or subset), converted.
    fn bound(&mut self, prim: &usd::Prim, double_sided: bool) -> Option<usize> {
        let binding = shade::MaterialBindingAPI::from_prim_unchecked(prim.clone());
        let material = binding.bound_material("allPurpose", true).ok().flatten()?;
        let path = material.prim().path().clone();
        let key = (path.to_string(), double_sided);
        if let Some(&i) = self.by_path.get(&key) {
            return Some(i);
        }
        let mut m = self.convert(&path);
        m.double_sided = double_sided;
        self.materials.push(m);
        self.by_path.insert(key, self.materials.len() - 1);
        Some(self.materials.len() - 1)
    }

    fn convert(&mut self, path: &sdf::Path) -> Material {
        let name = path.to_string().rsplit('/').next().map(str::to_string);
        let surface = match shade::read_preview_surface(self.stage, path) {
            Ok(Some(s)) => s,
            _ => {
                // Not a UsdPreviewSurface (MDL, MaterialX ...): a plain grey.
                return Material {
                    name,
                    metallic: 0.0,
                    roughness: 0.5,
                    ..Default::default()
                };
            }
        };
        use shade::Channel;
        let colour =
            |c: &Channel<gf::Vec3f>, default: Vec3| c.value().map_or(default, |v| vec3(*v));
        let scalar = |c: &Channel<f32>, default: f32| c.value().copied().unwrap_or(default);

        let base_texture = self.texture(&surface.diffuse_color, true);
        let base = if base_texture.is_some() {
            Vec3::ONE
        } else {
            colour(&surface.diffuse_color, Vec3::splat(0.18))
        };
        let emissive_texture = self.texture(&surface.emissive_color, true);
        let emissive = if emissive_texture.is_some() {
            Vec3::ONE
        } else {
            colour(&surface.emissive_color, Vec3::ZERO)
        };
        let opacity = scalar(&surface.opacity, 1.0).clamp(0.0, 1.0);
        let threshold = scalar(&surface.opacity_threshold, 0.0);
        let opacity_from_base = surface.opacity.texture().is_some()
            && surface.opacity.texture().map(|a| a.asset_path())
                == surface.diffuse_color.texture().map(|a| a.asset_path());
        let alpha_mode = if threshold > 0.0 && (opacity_from_base || opacity < 1.0) {
            AlphaMode::Mask
        } else if opacity < 0.999 || opacity_from_base {
            AlphaMode::Blend
        } else {
            AlphaMode::Opaque
        };
        let ior = scalar(&surface.ior, 1.5).max(1.0);
        let f0 = ((ior - 1.0) / (ior + 1.0)).powi(2);
        let normal_texture = self.texture(&surface.normal, false);
        let occlusion_texture = self.texture(&surface.occlusion, false);
        Material {
            name,
            base_color: base.extend(opacity),
            base_color_texture: base_texture,
            metallic: scalar(&surface.metallic, 0.0).clamp(0.0, 1.0),
            roughness: scalar(&surface.roughness, 0.5).clamp(0.0, 1.0),
            metallic_roughness_texture: None,
            normal_texture,
            normal_scale: 1.0,
            occlusion_texture,
            occlusion_strength: 1.0,
            emissive,
            emissive_texture,
            alpha_mode,
            alpha_cutoff: if threshold > 0.0 { threshold } else { 0.5 },
            double_sided: false,
            unlit: false,
            specular_f0: Vec3::splat(f0),
            transmission: 0.0,
        }
    }

    /// The texture of a channel that connects to one. `colour` marks base
    /// colour and emissive, decoded even for thumbnails.
    fn texture<T>(&mut self, channel: &shade::Channel<T>, colour: bool) -> Option<TexRef> {
        let asset = channel.texture()?;
        let key = asset
            .resolved_path()
            .filter(|r| !r.is_empty())
            .unwrap_or(asset.asset_path())
            .to_string();
        let wanted = match self.selection {
            ImageSelection::All => true,
            ImageSelection::Shading => colour,
            ImageSelection::None => false,
        };
        let image = if !wanted {
            None
        } else if let Some(&i) = self.by_asset.get(&key) {
            Some(i)
        } else {
            let name = asset.asset_path().to_string();
            let decoded = self
                .assets
                .read(asset)
                .and_then(|bytes| decode_image_named(&bytes, Some(&name)));
            let image = match decoded {
                Ok((width, height, rgba)) => Some(Image {
                    name: Some(name),
                    width,
                    height,
                    rgba,
                }),
                Err(e) => {
                    let local = matches!(self.assets, Assets::Files { .. });
                    let rel = clean(&name);
                    if local
                        && e == "file not found"
                        && !rel.starts_with('/')
                        && !rel.contains(':')
                        && !self.missing.contains(&rel)
                    {
                        self.missing.push(rel);
                    }
                    self.warnings.push(Warning(format!("texture {name}: {e}")));
                    None
                }
            };
            self.images.push(image);
            self.by_asset.insert(key, self.images.len() - 1);
            Some(self.images.len() - 1)
        };
        self.textures.push(Texture {
            image,
            sampler: Sampler::default(),
        });
        Some(TexRef {
            texture: self.textures.len() - 1,
            tex_coord: 0,
            transform: None,
        })
    }
}

fn convert(stage: &usd::Stage, assets: &Assets, options: &LoadOptions) -> Result<Scene> {
    let start = stage.start_time_code();
    let mut paths = Vec::new();
    stage
        .traverse(usd::PrimPredicate::DEFAULT_PROXIES, |p| {
            paths.push(p.clone())
        })
        .map_err(parse_error)?;

    // One root node turns the stage into glTF's frame: Y up, metres.
    let up_z = matches!(geom::stage_up_axis(stage), Ok(geom::UpAxis::Z));
    let metres = geom::stage_meters_per_unit(stage).unwrap_or(0.01) as f32;
    let root = Node {
        name: Some("stage".into()),
        parent: None,
        children: Vec::new(),
        translation: Vec3::ZERO,
        rotation: if up_z {
            Quat::from_rotation_x(-std::f32::consts::FRAC_PI_2)
        } else {
            Quat::IDENTITY
        },
        scale: Vec3::splat(if metres > 0.0 { metres } else { 0.01 }),
        weights: None,
    };
    let root_world = root.local();

    let mut materials = Materials {
        stage,
        assets,
        selection: options.images,
        materials: Vec::new(),
        by_path: HashMap::new(),
        textures: Vec::new(),
        images: Vec::new(),
        by_asset: HashMap::new(),
        warnings: Vec::new(),
        missing: Vec::new(),
    };
    let mut xforms = geom::XformCache::new(None);
    let mut meshes = Vec::new();
    let mut instances = Vec::new();
    let mut shapes = 0usize;
    for path in &paths {
        let Ok(prim) = stage.prim(path.clone()) else {
            continue;
        };
        let Ok(Some(type_name)) = prim.type_name() else {
            continue;
        };
        match type_name.as_str() {
            "Mesh" => {}
            "Cube" | "Sphere" | "Cylinder" | "Cylinder_1" | "Cone" | "Capsule" | "Capsule_1"
            | "Plane" => {
                shapes += 1;
                continue;
            }
            _ => continue,
        }
        let mesh = geom::Mesh::from_prim_unchecked(prim.clone());
        if !shown(&mesh) {
            continue;
        }
        let Some(converted) = convert_mesh(&mesh, start, &mut materials) else {
            continue;
        };
        let world = xforms
            .local_to_world_transform(&prim)
            .map(mat4)
            .unwrap_or(Mat4::IDENTITY);
        meshes.push(converted);
        instances.push(Instance {
            mesh: meshes.len() - 1,
            node_name: Some(path.to_string()),
            world: root_world * world,
            node: 0,
            local: world,
            skin: None,
        });
    }
    let mut warnings = std::mem::take(&mut materials.warnings);
    let missing_files = std::mem::take(&mut materials.missing);
    if shapes > 0 {
        warnings.push(Warning(format!(
            "{shapes} built-in shape(s) (cube, sphere, ...) are not shown"
        )));
    }

    let info = ModelInfo {
        meshes: meshes.len(),
        primitives: meshes.iter().map(|m: &Mesh| m.primitives.len()).sum(),
        nodes: paths.len(),
        materials: materials.materials.len(),
        textures: materials.textures.len(),
        images: materials.images.iter().filter(|i| i.is_some()).count(),
        generator: Some(format!(
            "USD ({} up, {} m per unit)",
            if up_z { "Z" } else { "Y" },
            metres
        )),
        ..Default::default()
    };
    finish(Scene {
        meshes,
        instances,
        nodes: vec![root],
        roots: vec![0],
        skins: Vec::new(),
        animations: Vec::new(),
        materials: materials.materials,
        textures: materials.textures,
        images: materials.images,
        lights: Vec::new(),
        cameras: Vec::new(),
        bounds: Aabb::EMPTY,
        info,
        warnings,
        missing_files,
    })
}

/// Whether a mesh is drawn: visible, and not a guide or a proxy.
fn shown(mesh: &geom::Mesh) -> bool {
    let visible = !matches!(
        mesh.compute_visibility(None),
        Ok(geom::Visibility::Invisible)
    );
    let purpose = matches!(
        mesh.compute_purpose(),
        Ok(geom::Purpose::Default) | Ok(geom::Purpose::Render) | Err(_)
    );
    visible && purpose
}

fn convert_mesh(mesh: &geom::Mesh, start: f64, materials: &mut Materials) -> Option<Mesh> {
    let points: Vec<gf::Vec3f> = value(&mesh.points_attr(), start)?;
    let counts: Vec<i32> = value(&mesh.face_vertex_counts_attr(), start)?;
    let indices: Vec<i32> = value(&mesh.face_vertex_indices_attr(), start)?;
    if points.is_empty() || counts.is_empty() {
        return None;
    }
    let left_handed = value::<openusd::tf::Token>(&mesh.orientation_attr(), start)
        .is_some_and(|t| t.as_str() == "leftHanded");
    let double_sided = value::<bool>(&mesh.double_sided_attr(), start).unwrap_or(false);

    // Normals: the `primvars:normals` primvar wins over the `normals`
    // attribute, as in USD.
    let api = geom::PrimvarsAPI::from_prim_unchecked(mesh.prim().clone());
    let normals = find_primvar(&api, "normals")
        .and_then(|pv| primvar(&pv, start, vec3))
        .or_else(|| {
            let values: Vec<gf::Vec3f> = value(&mesh.normals_attr(), start)?;
            let interpolation = mesh
                .normals_interpolation()
                .unwrap_or(geom::Interpolation::Vertex);
            Some(Primvar {
                values: values.into_iter().map(vec3).collect(),
                interpolation,
            })
        });
    // Without normals, a subdivision surface (the default scheme) is meant
    // to look smooth; only `none` meshes are faceted.
    let faceted = value::<openusd::tf::Token>(&mesh.subdivision_scheme_attr(), start)
        .is_some_and(|t| t.as_str() == "none");
    let normals = normals.or_else(|| {
        (!faceted).then(|| Primvar {
            values: smooth_normals(&points, &counts, &indices, left_handed),
            interpolation: geom::Interpolation::Vertex,
        })
    });
    let uvs = uv_primvar(&api, start);
    let display_color = find_primvar(&api, "displayColor").and_then(|pv| primvar(&pv, start, vec3));
    let display_opacity =
        find_primvar(&api, "displayOpacity").and_then(|pv| primvar(&pv, start, |o: f32| o));

    // Faces per material: each `materialBind` subset, then the rest with
    // the mesh's own material.
    let face_count = counts.len();
    let mut groups: Vec<(Option<usize>, Vec<usize>)> = Vec::new();
    let mut assigned = vec![false; face_count];
    if let Ok(subsets) =
        geom::Subset::in_family(mesh, Some(geom::ElementType::Face), Some("materialBind"))
    {
        for s in subsets {
            let faces: Vec<i32> = value(&s.indices_attr(), start).unwrap_or_default();
            let faces: Vec<usize> = faces
                .into_iter()
                .filter_map(|f| usize::try_from(f).ok())
                .filter(|&f| f < face_count && !assigned[f])
                .collect();
            for &f in &faces {
                assigned[f] = true;
            }
            if !faces.is_empty() {
                groups.push((materials.bound(s.prim(), double_sided), faces));
            }
        }
    }
    let rest: Vec<usize> = (0..face_count).filter(|&f| !assigned[f]).collect();
    if !rest.is_empty() {
        groups.push((materials.bound(mesh.prim(), double_sided), rest));
    }

    // Where each face's corners start in `indices`.
    let mut first = Vec::with_capacity(face_count);
    let mut at = 0usize;
    for &c in &counts {
        first.push(at);
        at += c.max(0) as usize;
    }

    let mut primitives = Vec::new();
    for (material, faces) in groups {
        let mut b = Builder::default();
        for f in faces {
            let n = counts[f].max(0) as usize;
            if n < 3 || first[f] + n > indices.len() {
                continue;
            }
            for k in 1..n - 1 {
                let mut tri = [first[f], first[f] + k, first[f] + k + 1];
                if left_handed {
                    tri.swap(1, 2);
                }
                for corner in tri {
                    let Ok(point) = usize::try_from(indices[corner]) else {
                        continue;
                    };
                    let Some(&p) = points.get(point) else {
                        continue;
                    };
                    b.push(
                        [point, f, corner],
                        vec3(p),
                        normals.as_ref().and_then(|n| n.at(f, point, corner)),
                        uvs.as_ref().and_then(|u| u.at(f, point, corner)),
                        colour(&display_color, &display_opacity, f, point, corner),
                        (&normals, &uvs, &display_color, &display_opacity),
                    );
                }
            }
        }
        if let Some(p) = b.finish(material) {
            primitives.push(p);
        }
    }
    if primitives.is_empty() {
        return None;
    }
    Some(Mesh {
        name: mesh
            .prim()
            .path()
            .to_string()
            .rsplit('/')
            .next()
            .map(str::to_string),
        primitives,
        weights: Vec::new(),
    })
}

/// The primvar `name`, if the prim defines it.
fn find_primvar(api: &geom::PrimvarsAPI, name: &str) -> Option<geom::Primvar> {
    if api.has_primvar(name).ok()? {
        api.primvar(name).ok()
    } else {
        None
    }
}

/// Area-weighted normals per point, for meshes that author none.
fn smooth_normals(
    points: &[gf::Vec3f],
    counts: &[i32],
    indices: &[i32],
    left_handed: bool,
) -> Vec<Vec3> {
    let mut normals = vec![Vec3::ZERO; points.len()];
    let p = |i: i32| {
        usize::try_from(i)
            .ok()
            .and_then(|i| points.get(i))
            .map(|v| vec3(*v))
    };
    let mut at = 0usize;
    for &c in counts {
        let n = c.max(0) as usize;
        let face = indices.get(at..at + n).unwrap_or(&[]);
        at += n;
        if face.len() < 3 {
            continue;
        }
        for k in 1..face.len() - 1 {
            let (Some(a), Some(b), Some(c)) = (p(face[0]), p(face[k]), p(face[k + 1])) else {
                continue;
            };
            let mut normal = (b - a).cross(c - a);
            if left_handed {
                normal = -normal;
            }
            for i in [face[0], face[k], face[k + 1]] {
                normals[i as usize] += normal;
            }
        }
    }
    normals
        .into_iter()
        .map(|n| n.normalize_or(Vec3::Y))
        .collect()
}

/// The mesh's texture coordinates: `st` if it has them, else the first
/// `texCoord2f[]` primvar.
fn uv_primvar(api: &geom::PrimvarsAPI, start: f64) -> Option<Primvar<Vec2>> {
    let flip = |v: gf::Vec2f| Vec2::new(v.x, 1.0 - v.y);
    if let Some(pv) = find_primvar(api, "st")
        && let Some(p) = primvar(&pv, start, flip)
    {
        return Some(p);
    }
    let all = api.primvars().ok()?;
    all.iter()
        .filter(|pv| {
            pv.declaration()
                .ok()
                .and_then(|d| d.type_name)
                .is_some_and(|t| t.as_str().starts_with("texCoord2f"))
        })
        .find_map(|pv| primvar(pv, start, flip))
}

fn colour(
    colour: &Option<Primvar<Vec3>>,
    opacity: &Option<Primvar<f32>>,
    face: usize,
    point: usize,
    corner: usize,
) -> Option<Vec4> {
    let c = colour.as_ref()?;
    let rgb = c.at(face, point, corner)?;
    let a = opacity
        .as_ref()
        .and_then(|o| o.at(face, point, corner))
        .unwrap_or(1.0);
    // A single constant colour is the material's stand-in colour in USD;
    // keep it so meshes without a material are not white.
    Some(rgb.extend(a))
}

type Sources<'a> = (
    &'a Option<Primvar<Vec3>>,
    &'a Option<Primvar<Vec2>>,
    &'a Option<Primvar<Vec3>>,
    &'a Option<Primvar<f32>>,
);

/// Collects triangle corners into a primitive, sharing vertices whose
/// attribute sources are the same.
#[derive(Default)]
struct Builder {
    shared: HashMap<[usize; 4], u32>,
    positions: Vec<Vec3>,
    normals: Vec<Vec3>,
    uvs: Vec<Vec2>,
    colors: Vec<Vec4>,
    indices: Vec<u32>,
    all_normals: bool,
    started: bool,
}

impl Builder {
    fn push(
        &mut self,
        [point, face, corner]: [usize; 3],
        position: Vec3,
        normal: Option<Vec3>,
        uv: Option<Vec2>,
        colour: Option<Vec4>,
        sources: Sources,
    ) {
        if !self.started {
            self.started = true;
            self.all_normals = true;
        }
        // The key names which element each attribute was read from, so two
        // corners share a vertex exactly when every attribute agrees.
        let key_of = |interp: Option<geom::Interpolation>| match interp {
            None | Some(geom::Interpolation::Constant) => 0,
            Some(geom::Interpolation::Uniform) => face,
            Some(geom::Interpolation::Vertex | geom::Interpolation::Varying) => point,
            Some(geom::Interpolation::FaceVarying) => corner,
        };
        let (n, u, c, o) = sources;
        let key = [
            point,
            key_of(n.as_ref().map(|p| p.interpolation)),
            key_of(u.as_ref().map(|p| p.interpolation)),
            key_of(c.as_ref().map(|p| p.interpolation))
                .max(key_of(o.as_ref().map(|p| p.interpolation))),
        ];
        let next = self.positions.len() as u32;
        let index = *self.shared.entry(key).or_insert_with(|| {
            self.positions.push(position);
            match normal {
                Some(n) => self.normals.push(n.normalize_or(Vec3::Y)),
                None => self.all_normals = false,
            }
            self.uvs.push(uv.unwrap_or(Vec2::ZERO));
            self.colors.push(colour.unwrap_or(Vec4::ONE));
            next
        });
        self.indices.push(index);
    }

    fn finish(self, material: Option<usize>) -> Option<Primitive> {
        if self.indices.len() < 3 {
            return None;
        }
        let has_uv = self.uvs.iter().any(|u| *u != Vec2::ZERO);
        let has_colour = self.colors.iter().any(|c| *c != Vec4::ONE);
        let mut p = Primitive {
            positions: self.positions,
            uv0: has_uv.then_some(self.uvs),
            colors: has_colour.then_some(self.colors),
            indices: self.indices,
            material,
            ..Default::default()
        };
        if self.all_normals && self.normals.len() == p.positions.len() {
            p.normals = self.normals;
        } else {
            let idx = std::mem::take(&mut p.indices);
            p.positions = idx.iter().map(|&i| p.positions[i as usize]).collect();
            p.uv0 = p
                .uv0
                .as_deref()
                .map(|v| idx.iter().map(|&i| v[i as usize]).collect());
            p.colors = p
                .colors
                .as_deref()
                .map(|v| idx.iter().map(|&i| v[i as usize]).collect());
            p.indices = (0..p.positions.len() as u32).collect();
            compute_flat_normals(&mut p);
        }
        for v in &p.positions {
            p.bounds.extend(*v);
        }
        Some(p)
    }
}
