//! MagicaVoxel `.vox` files, converted to the same [`Scene`] as glTF.
//!
//! - Every model (a `SIZE` and `XYZI` chunk pair) becomes one mesh: the
//!   faces of its voxels that no neighbour hides, merged into rectangles of
//!   one colour (greedy meshing), with flat normals and the palette colour
//!   as the vertex colour.
//! - The scene graph (`nTRN`, `nGRP`, `nSHP`) places the models: the
//!   translation and quarter-turn rotation of each transform's first frame.
//!   Hidden nodes and hidden layers are left out. A file without one (older
//!   files) shows its first model.
//! - Materials (`MATL`): diffuse voxels share one matte material; metal,
//!   glass and emissive voxels get a material per palette colour (metalness
//!   and roughness, transparency, emission).
//! - MagicaVoxel is Z up; the scene is turned to glTF's Y up. One voxel is
//!   one unit (a metre), as in MagicaVoxel's own OBJ export, and each model
//!   is centred on its transform the way MagicaVoxel places it.
//!
//! Format: <https://github.com/ephtracy/voxel-model> (`MagicaVoxel-file-format-vox.txt`
//! and `-extension.txt`).

use std::collections::HashMap;

use glam::{Mat3, Mat4, Vec3, Vec4};

use crate::load::finish;
use crate::scene::*;
use crate::{Error, Result};

/// Largest model accepted, in voxels per side and in all.
const MAX_SIDE: u32 = 2048;
const MAX_CELLS: u64 = 1 << 28;
/// Deepest scene graph followed.
const MAX_DEPTH: usize = 64;

fn parse_error(message: impl Into<String>) -> Error {
    Error::Parse {
        format: "VOX",
        message: message.into(),
    }
}

pub fn load_slice(bytes: &[u8]) -> Result<Scene> {
    let file = File::read(bytes)?;
    let mut warnings = Vec::new();
    let palette = file.palette.unwrap_or_else(default_palette);
    let kinds = kinds(&file.materials);

    // Where each shown model goes, in MagicaVoxel's (Z up) space.
    let mut placed: Vec<(usize, Mat4, Option<String>)> = Vec::new();
    if file.nodes.is_empty() {
        if !file.models.is_empty() {
            placed.push((0, Mat4::IDENTITY, None));
        }
        if file.models.len() > 1 {
            warnings.push(Warning(format!(
                "{} models without a scene: showing the first",
                file.models.len()
            )));
        }
    } else {
        let mut walk = Walk {
            file: &file,
            placed: &mut placed,
            frames: false,
        };
        walk.node(0, Mat4::IDENTITY, None, 0);
        if walk.frames {
            warnings.push(Warning(
                "animation frames are not played: showing the first".into(),
            ));
        }
    }

    // One mesh per model that is shown, shared by its placements.
    let mut materials = Vec::new();
    let mut material_of: HashMap<Option<u8>, usize> = HashMap::new();
    let mut mesh_of: HashMap<usize, usize> = HashMap::new();
    let mut meshes = Vec::new();
    let mut nodes = Vec::new();
    let mut instances = Vec::new();
    // Z up to Y up: (x, y, z) -> (x, z, -y).
    let to_y_up = Mat4::from_cols(Vec4::X, Vec4::NEG_Z, Vec4::Y, Vec4::W);
    for (model, transform, name) in placed {
        let Some(m) = file.models.get(model) else {
            warnings.push(Warning(format!(
                "the scene shows model {model}, which is not in the file"
            )));
            continue;
        };
        let mesh = match mesh_of.get(&model) {
            Some(&i) => i,
            None => {
                let mut mesh = mesh_model(m, &palette, &kinds, &mut |key| {
                    *material_of.entry(key).or_insert_with(|| {
                        materials.push(material(key, &palette, &kinds));
                        materials.len() - 1
                    })
                });
                mesh.name = Some(format!("model {model}"));
                meshes.push(mesh);
                mesh_of.insert(model, meshes.len() - 1);
                meshes.len() - 1
            }
        };
        let world = to_y_up * transform;
        let (scale, rotation, translation) = world.to_scale_rotation_translation();
        let node = nodes.len();
        nodes.push(Node {
            name: name.clone(),
            parent: None,
            children: Vec::new(),
            translation,
            rotation,
            scale,
            weights: None,
        });
        instances.push(Instance {
            mesh,
            node_name: name,
            world,
            node,
            local: Mat4::IDENTITY,
            skin: None,
        });
    }

    let info = ModelInfo {
        meshes: meshes.len(),
        primitives: meshes.iter().map(|m: &Mesh| m.primitives.len()).sum(),
        nodes: nodes.len(),
        materials: materials.len(),
        generator: Some(format!("MagicaVoxel (file version {})", file.version)),
        ..Default::default()
    };
    finish(Scene {
        meshes,
        instances,
        roots: (0..nodes.len()).collect(),
        nodes,
        skins: Vec::new(),
        animations: Vec::new(),
        materials,
        textures: Vec::new(),
        images: Vec::new(),
        lights: Vec::new(),
        cameras: Vec::new(),
        splats: None,
        bounds: Aabb::EMPTY,
        info,
        warnings,
        missing_files: Vec::new(),
    })
}

// ---------------------------------------------------------------- reading

struct Model {
    size: [u32; 3],
    /// x, y, z, palette index.
    voxels: Vec<[u8; 4]>,
}

type Dict = HashMap<String, String>;

enum SceneNode {
    Transform {
        attrs: Dict,
        child: i32,
        layer: i32,
        frames: Vec<Dict>,
    },
    Group {
        children: Vec<i32>,
    },
    Shape {
        models: Vec<i32>,
    },
}

struct File {
    version: u32,
    models: Vec<Model>,
    palette: Option<[[u8; 4]; 256]>,
    materials: HashMap<u8, Dict>,
    nodes: HashMap<i32, SceneNode>,
    hidden_layers: Vec<i32>,
}

struct Reader<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> Reader<'a> {
    fn bytes(&mut self, n: usize) -> Result<&'a [u8]> {
        let end = self.pos.checked_add(n).filter(|&e| e <= self.data.len());
        let end = end.ok_or_else(|| parse_error("the file is cut short"))?;
        let b = &self.data[self.pos..end];
        self.pos = end;
        Ok(b)
    }

    fn u32(&mut self) -> Result<u32> {
        Ok(u32::from_le_bytes(self.bytes(4)?.try_into().unwrap()))
    }

    fn i32(&mut self) -> Result<i32> {
        Ok(self.u32()? as i32)
    }

    fn string(&mut self) -> Result<String> {
        let n = self.u32()? as usize;
        Ok(String::from_utf8_lossy(self.bytes(n)?).into_owned())
    }

    fn dict(&mut self) -> Result<Dict> {
        let n = self.u32()?;
        let mut d = Dict::new();
        for _ in 0..n {
            let k = self.string()?;
            let v = self.string()?;
            d.insert(k, v);
        }
        Ok(d)
    }

    fn done(&self) -> bool {
        self.pos >= self.data.len()
    }
}

impl File {
    fn read(bytes: &[u8]) -> Result<File> {
        let mut r = Reader {
            data: bytes,
            pos: 0,
        };
        if r.bytes(4).ok() != Some(b"VOX ".as_slice()) {
            return Err(parse_error("not a MagicaVoxel file"));
        }
        let version = r.u32()?;
        if r.bytes(4)? != b"MAIN" {
            return Err(parse_error("no MAIN chunk"));
        }
        let content = r.u32()? as usize;
        let children = r.u32()? as usize;
        r.bytes(content)?;
        // Tolerate a children size past the end (some writers): read what
        // is there.
        let end = r.pos.saturating_add(children).min(bytes.len());
        let mut c = Reader {
            data: &bytes[..end],
            pos: r.pos,
        };
        let mut file = File {
            version,
            models: Vec::new(),
            palette: None,
            materials: HashMap::new(),
            nodes: HashMap::new(),
            hidden_layers: Vec::new(),
        };
        let mut size = None;
        while !c.done() {
            let id: [u8; 4] = c.bytes(4)?.try_into().unwrap();
            let n = c.u32()? as usize;
            let m = c.u32()? as usize;
            let mut body = Reader {
                data: c.bytes(n)?,
                pos: 0,
            };
            c.bytes(m.min(c.data.len() - c.pos))?;
            match &id {
                b"SIZE" => size = Some([body.u32()?, body.u32()?, body.u32()?]),
                b"XYZI" => {
                    let size = size
                        .take()
                        .ok_or_else(|| parse_error("voxels without a size"))?;
                    if size.iter().any(|&s| s > MAX_SIDE)
                        || size.iter().map(|&s| s as u64).product::<u64>() > MAX_CELLS
                    {
                        return Err(parse_error(format!(
                            "a model is too large ({} × {} × {})",
                            size[0], size[1], size[2]
                        )));
                    }
                    let count = body.u32()? as usize;
                    let data = body.bytes(
                        count
                            .checked_mul(4)
                            .ok_or_else(|| parse_error("too many voxels"))?,
                    )?;
                    let voxels = data.as_chunks::<4>().0.to_vec();
                    file.models.push(Model { size, voxels });
                }
                b"RGBA" => {
                    // Colour i is palette index i + 1 (index 0 is empty).
                    let mut palette = [[0u8; 4]; 256];
                    for i in 0..255 {
                        let c = body.bytes(4)?;
                        palette[i + 1] = [c[0], c[1], c[2], c[3]];
                    }
                    file.palette = Some(palette);
                }
                b"MATL" => {
                    let id = body.i32()?;
                    let props = body.dict()?;
                    if let Ok(id) = u8::try_from(id) {
                        file.materials.insert(id, props);
                    }
                }
                b"nTRN" => {
                    let id = body.i32()?;
                    let attrs = body.dict()?;
                    let child = body.i32()?;
                    let _reserved = body.i32()?;
                    let layer = body.i32()?;
                    let count = body.u32()?;
                    let mut frames = Vec::new();
                    for _ in 0..count.min(4096) {
                        frames.push(body.dict()?);
                    }
                    file.nodes.insert(
                        id,
                        SceneNode::Transform {
                            attrs,
                            child,
                            layer,
                            frames,
                        },
                    );
                }
                b"nGRP" => {
                    let id = body.i32()?;
                    let _attrs = body.dict()?;
                    let count = body.u32()?;
                    let mut children = Vec::new();
                    for _ in 0..count.min(1 << 20) {
                        children.push(body.i32()?);
                    }
                    file.nodes.insert(id, SceneNode::Group { children });
                }
                b"nSHP" => {
                    let id = body.i32()?;
                    let _attrs = body.dict()?;
                    let count = body.u32()?;
                    let mut models = Vec::new();
                    for _ in 0..count.min(4096) {
                        models.push(body.i32()?);
                        let _model_attrs = body.dict()?;
                    }
                    file.nodes.insert(id, SceneNode::Shape { models });
                }
                b"LAYR" => {
                    let id = body.i32()?;
                    let attrs = body.dict()?;
                    if attrs.get("_hidden").map(String::as_str) == Some("1") {
                        file.hidden_layers.push(id);
                    }
                }
                // PACK, rOBJ, rCAM, NOTE, IMAP, MATT and others: not needed.
                _ => {}
            }
        }
        Ok(file)
    }
}

/// Follows the scene graph from a node, collecting each shown model with
/// its transform.
struct Walk<'a, 'b> {
    file: &'a File,
    placed: &'b mut Vec<(usize, Mat4, Option<String>)>,
    /// A node has more than one animation frame.
    frames: bool,
}

impl Walk<'_, '_> {
    fn node(&mut self, id: i32, parent: Mat4, name: Option<String>, depth: usize) {
        if depth > MAX_DEPTH {
            return;
        }
        match self.file.nodes.get(&id) {
            Some(SceneNode::Transform {
                attrs,
                child,
                layer,
                frames,
            }) => {
                let hidden = attrs.get("_hidden").map(String::as_str) == Some("1");
                if hidden || self.file.hidden_layers.contains(layer) {
                    return;
                }
                self.frames |= frames.len() > 1;
                let local = frames.first().map_or(Mat4::IDENTITY, frame_transform);
                let name = attrs.get("_name").cloned().or(name);
                self.node(*child, parent * local, name, depth + 1);
            }
            Some(SceneNode::Group { children }) => {
                for &c in children {
                    self.node(c, parent, None, depth + 1);
                }
            }
            Some(SceneNode::Shape { models }) => {
                self.frames |= models.len() > 1;
                if let Some(&m) = models.first()
                    && let Ok(m) = usize::try_from(m)
                {
                    self.placed.push((m, parent, name));
                }
            }
            None => {}
        }
    }
}

/// The transform of one `nTRN` frame: `_r` (rotation) then `_t`
/// (translation).
fn frame_transform(frame: &Dict) -> Mat4 {
    let mut t = Vec3::ZERO;
    if let Some(s) = frame.get("_t") {
        let v: Vec<f32> = s
            .split_whitespace()
            .filter_map(|x| x.parse().ok())
            .collect();
        if let [x, y, z] = v[..] {
            t = Vec3::new(x, y, z);
        }
    }
    let r = frame
        .get("_r")
        .and_then(|s| s.trim().parse::<u8>().ok())
        .map_or(Mat3::IDENTITY, rotation);
    Mat4::from_mat3_translation(r, t)
}

/// A rotation stored in a byte: the column of the one non-zero entry in the
/// first two rows (the third row takes the column left) and the sign of
/// each row.
fn rotation(bits: u8) -> Mat3 {
    let first = (bits & 3) as usize;
    let second = ((bits >> 2) & 3) as usize;
    if first > 2 || second > 2 || first == second {
        return Mat3::IDENTITY;
    }
    let third = 3 - first - second;
    let sign = |bit: u8| if bits & (1 << bit) != 0 { -1.0 } else { 1.0 };
    let row = |col: usize, s: f32| {
        let mut r = [0.0; 3];
        r[col] = s;
        Vec3::from(r)
    };
    let rows = [
        row(first, sign(4)),
        row(second, sign(5)),
        row(third, sign(6)),
    ];
    Mat3::from_cols(rows[0], rows[1], rows[2]).transpose()
}

// ---------------------------------------------------------------- materials

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Diffuse,
    Metal { metal: f32, rough: f32 },
    Glass { alpha: f32, rough: f32 },
    Emit { strength: f32 },
}

fn kinds(materials: &HashMap<u8, Dict>) -> [Kind; 256] {
    let mut kinds = [Kind::Diffuse; 256];
    for (&id, props) in materials {
        let num = |k: &str| props.get(k).and_then(|v| v.trim().parse::<f32>().ok());
        let rough = num("_rough").unwrap_or(0.1).clamp(0.02, 1.0);
        kinds[id as usize] = match props.get("_type").map(String::as_str) {
            Some("_metal") => Kind::Metal {
                metal: num("_metal").unwrap_or(1.0).clamp(0.0, 1.0),
                rough,
            },
            Some("_glass") | Some("_media") => Kind::Glass {
                alpha: 1.0
                    - num("_trans")
                        .or(num("_alpha"))
                        .unwrap_or(0.5)
                        .clamp(0.0, 0.95),
                rough,
            },
            Some("_emit") => Kind::Emit {
                strength: num("_emit").unwrap_or(1.0).max(0.0)
                    * (1.0 + num("_flux").unwrap_or(0.0).max(0.0)),
            },
            _ => Kind::Diffuse,
        };
    }
    kinds
}

/// Primitives and materials are keyed by palette index, except diffuse
/// voxels, which all share one (`None`): their colour is per vertex.
fn group(kinds: &[Kind; 256], index: u8) -> Option<u8> {
    (kinds[index as usize] != Kind::Diffuse).then_some(index)
}

fn material(key: Option<u8>, palette: &[[u8; 4]; 256], kinds: &[Kind; 256]) -> Material {
    let base = Material {
        name: Some("voxel".into()),
        metallic: 0.0,
        roughness: 0.9,
        // Transforms may mirror a model, which turns its faces inside out.
        double_sided: true,
        ..Default::default()
    };
    let Some(index) = key else {
        return base;
    };
    match kinds[index as usize] {
        Kind::Diffuse => base,
        Kind::Metal { metal, rough } => Material {
            name: Some(format!("metal {index}")),
            metallic: metal,
            roughness: rough,
            ..base
        },
        Kind::Glass { alpha, rough } => Material {
            name: Some(format!("glass {index}")),
            base_color: Vec4::new(1.0, 1.0, 1.0, alpha),
            alpha_mode: AlphaMode::Blend,
            roughness: rough,
            ..base
        },
        Kind::Emit { strength } => Material {
            name: Some(format!("emissive {index}")),
            emissive: linear(palette[index as usize]).truncate() * strength,
            ..base
        },
    }
}

fn linear(c: [u8; 4]) -> Vec4 {
    let f = |v: u8| {
        let c = v as f32 / 255.0;
        if c <= 0.04045 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    };
    Vec4::new(f(c[0]), f(c[1]), f(c[2]), c[3] as f32 / 255.0)
}

fn default_palette() -> [[u8; 4]; 256] {
    DEFAULT_PALETTE.map(|v| v.to_le_bytes())
}

// ---------------------------------------------------------------- meshing

#[derive(Default)]
struct Builder {
    positions: Vec<Vec3>,
    normals: Vec<Vec3>,
    colors: Vec<Vec4>,
    indices: Vec<u32>,
}

/// The visible faces of a model's voxels, merged into rectangles of one
/// colour, centred on the model's pivot. `material` gives the material
/// index for a primitive key.
fn mesh_model(
    model: &Model,
    palette: &[[u8; 4]; 256],
    kinds: &[Kind; 256],
    material: &mut dyn FnMut(Option<u8>) -> usize,
) -> Mesh {
    let dims = model.size.map(|s| s as usize);
    let cell = |p: [usize; 3]| p[0] + dims[0] * (p[1] + dims[1] * p[2]);
    let mut grid = vec![0u8; dims.iter().product()];
    for v in &model.voxels {
        let p = [v[0] as usize, v[1] as usize, v[2] as usize];
        if v[3] != 0 && p.iter().zip(dims).all(|(&c, d)| c < d) {
            grid[cell(p)] = v[3];
        }
    }
    let glass = |i: u8| matches!(kinds[i as usize], Kind::Glass { .. });
    // MagicaVoxel centres a model on its transform at half its size
    // (rounded down).
    let pivot = Vec3::new(
        (dims[0] / 2) as f32,
        (dims[1] / 2) as f32,
        (dims[2] / 2) as f32,
    );

    let mut groups: HashMap<Option<u8>, Builder> = HashMap::new();
    let mut mask = Vec::new();
    for d in 0..3 {
        let (u, v) = ((d + 1) % 3, (d + 2) % 3);
        let (du, dv) = (dims[u], dims[v]);
        for dir in [-1i64, 1] {
            for slice in 0..dims[d] {
                // Which faces of this layer show on this side, by colour.
                mask.clear();
                mask.resize(du * dv, 0u8);
                for j in 0..dv {
                    for i in 0..du {
                        let mut p = [0usize; 3];
                        p[d] = slice;
                        p[u] = i;
                        p[v] = j;
                        let c = grid[cell(p)];
                        if c == 0 {
                            continue;
                        }
                        let n = slice as i64 + dir;
                        let neighbour = if n < 0 || n >= dims[d] as i64 {
                            0
                        } else {
                            let mut q = p;
                            q[d] = n as usize;
                            grid[cell(q)]
                        };
                        // Glass hides nothing behind it but other glass.
                        let hidden = neighbour != 0 && (!glass(neighbour) || glass(c));
                        if !hidden {
                            mask[i + du * j] = c;
                        }
                    }
                }
                // Merge equal neighbours into rectangles.
                for j in 0..dv {
                    let mut i = 0;
                    while i < du {
                        let c = mask[i + du * j];
                        if c == 0 {
                            i += 1;
                            continue;
                        }
                        let mut w = 1;
                        while i + w < du && mask[i + w + du * j] == c {
                            w += 1;
                        }
                        let mut h = 1;
                        'grow: while j + h < dv {
                            for k in 0..w {
                                if mask[i + k + du * (j + h)] != c {
                                    break 'grow;
                                }
                            }
                            h += 1;
                        }
                        for y in 0..h {
                            mask[i + du * (j + y)..i + w + du * (j + y)].fill(0);
                        }
                        let b = groups.entry(group(kinds, c)).or_default();
                        quad(
                            b,
                            d,
                            u,
                            v,
                            dir,
                            slice,
                            (i, j, w, h),
                            pivot,
                            linear(palette[c as usize]),
                        );
                        i += w;
                    }
                }
            }
        }
    }

    let mut keys: Vec<Option<u8>> = groups.keys().copied().collect();
    keys.sort();
    let primitives = keys
        .into_iter()
        .map(|key| {
            let b = groups.remove(&key).unwrap();
            let mut bounds = Aabb::EMPTY;
            for &p in &b.positions {
                bounds.extend(p);
            }
            Primitive {
                positions: b.positions,
                normals: b.normals,
                colors: Some(b.colors),
                indices: b.indices,
                material: Some(material(key)),
                bounds,
                ..Default::default()
            }
        })
        .collect();
    Mesh {
        name: None,
        primitives,
        weights: Vec::new(),
    }
}

/// Adds the rectangle `(i, j, w, h)` of layer `slice` along axis `d`,
/// facing `dir`.
#[allow(clippy::too_many_arguments)]
fn quad(
    b: &mut Builder,
    d: usize,
    u: usize,
    v: usize,
    dir: i64,
    slice: usize,
    (i, j, w, h): (usize, usize, usize, usize),
    pivot: Vec3,
    color: Vec4,
) {
    let mut base = [0.0f32; 3];
    base[d] = if dir > 0 { slice + 1 } else { slice } as f32;
    base[u] = i as f32;
    base[v] = j as f32;
    let base = Vec3::from(base) - pivot;
    let mut eu = Vec3::ZERO;
    eu[u] = w as f32;
    let mut ev = Vec3::ZERO;
    ev[v] = h as f32;
    let mut normal = Vec3::ZERO;
    normal[d] = dir as f32;
    let first = b.positions.len() as u32;
    b.positions
        .extend([base, base + eu, base + eu + ev, base + ev]);
    b.normals.extend([normal; 4]);
    b.colors.extend([color; 4]);
    // (u, v, d) is right-handed, so 0-1-2 faces +d.
    let order = if dir > 0 {
        [0, 1, 2, 0, 2, 3]
    } else {
        [0, 2, 1, 0, 3, 2]
    };
    b.indices.extend(order.map(|k| first + k));
}

/// MagicaVoxel's palette for files without an `RGBA` chunk, as
/// little-endian RGBA (red in the low byte), by palette index.
#[rustfmt::skip]
const DEFAULT_PALETTE: [u32; 256] = [
    0x00000000, 0xffffffff, 0xffccffff, 0xff99ffff, 0xff66ffff, 0xff33ffff, 0xff00ffff, 0xffffccff,
    0xffccccff, 0xff99ccff, 0xff66ccff, 0xff33ccff, 0xff00ccff, 0xffff99ff, 0xffcc99ff, 0xff9999ff,
    0xff6699ff, 0xff3399ff, 0xff0099ff, 0xffff66ff, 0xffcc66ff, 0xff9966ff, 0xff6666ff, 0xff3366ff,
    0xff0066ff, 0xffff33ff, 0xffcc33ff, 0xff9933ff, 0xff6633ff, 0xff3333ff, 0xff0033ff, 0xffff00ff,
    0xffcc00ff, 0xff9900ff, 0xff6600ff, 0xff3300ff, 0xff0000ff, 0xffffffcc, 0xffccffcc, 0xff99ffcc,
    0xff66ffcc, 0xff33ffcc, 0xff00ffcc, 0xffffcccc, 0xffcccccc, 0xff99cccc, 0xff66cccc, 0xff33cccc,
    0xff00cccc, 0xffff99cc, 0xffcc99cc, 0xff9999cc, 0xff6699cc, 0xff3399cc, 0xff0099cc, 0xffff66cc,
    0xffcc66cc, 0xff9966cc, 0xff6666cc, 0xff3366cc, 0xff0066cc, 0xffff33cc, 0xffcc33cc, 0xff9933cc,
    0xff6633cc, 0xff3333cc, 0xff0033cc, 0xffff00cc, 0xffcc00cc, 0xff9900cc, 0xff6600cc, 0xff3300cc,
    0xff0000cc, 0xffffff99, 0xffccff99, 0xff99ff99, 0xff66ff99, 0xff33ff99, 0xff00ff99, 0xffffcc99,
    0xffcccc99, 0xff99cc99, 0xff66cc99, 0xff33cc99, 0xff00cc99, 0xffff9999, 0xffcc9999, 0xff999999,
    0xff669999, 0xff339999, 0xff009999, 0xffff6699, 0xffcc6699, 0xff996699, 0xff666699, 0xff336699,
    0xff006699, 0xffff3399, 0xffcc3399, 0xff993399, 0xff663399, 0xff333399, 0xff003399, 0xffff0099,
    0xffcc0099, 0xff990099, 0xff660099, 0xff330099, 0xff000099, 0xffffff66, 0xffccff66, 0xff99ff66,
    0xff66ff66, 0xff33ff66, 0xff00ff66, 0xffffcc66, 0xffcccc66, 0xff99cc66, 0xff66cc66, 0xff33cc66,
    0xff00cc66, 0xffff9966, 0xffcc9966, 0xff999966, 0xff669966, 0xff339966, 0xff009966, 0xffff6666,
    0xffcc6666, 0xff996666, 0xff666666, 0xff336666, 0xff006666, 0xffff3366, 0xffcc3366, 0xff993366,
    0xff663366, 0xff333366, 0xff003366, 0xffff0066, 0xffcc0066, 0xff990066, 0xff660066, 0xff330066,
    0xff000066, 0xffffff33, 0xffccff33, 0xff99ff33, 0xff66ff33, 0xff33ff33, 0xff00ff33, 0xffffcc33,
    0xffcccc33, 0xff99cc33, 0xff66cc33, 0xff33cc33, 0xff00cc33, 0xffff9933, 0xffcc9933, 0xff999933,
    0xff669933, 0xff339933, 0xff009933, 0xffff6633, 0xffcc6633, 0xff996633, 0xff666633, 0xff336633,
    0xff006633, 0xffff3333, 0xffcc3333, 0xff993333, 0xff663333, 0xff333333, 0xff003333, 0xffff0033,
    0xffcc0033, 0xff990033, 0xff660033, 0xff330033, 0xff000033, 0xffffff00, 0xffccff00, 0xff99ff00,
    0xff66ff00, 0xff33ff00, 0xff00ff00, 0xffffcc00, 0xffcccc00, 0xff99cc00, 0xff66cc00, 0xff33cc00,
    0xff00cc00, 0xffff9900, 0xffcc9900, 0xff999900, 0xff669900, 0xff339900, 0xff009900, 0xffff6600,
    0xffcc6600, 0xff996600, 0xff666600, 0xff336600, 0xff006600, 0xffff3300, 0xffcc3300, 0xff993300,
    0xff663300, 0xff333300, 0xff003300, 0xffff0000, 0xffcc0000, 0xff990000, 0xff660000, 0xff330000,
    0xff0000ee, 0xff0000dd, 0xff0000bb, 0xff0000aa, 0xff000088, 0xff000077, 0xff000055, 0xff000044,
    0xff000022, 0xff000011, 0xff00ee00, 0xff00dd00, 0xff00bb00, 0xff00aa00, 0xff008800, 0xff007700,
    0xff005500, 0xff004400, 0xff002200, 0xff001100, 0xffee0000, 0xffdd0000, 0xffbb0000, 0xffaa0000,
    0xff880000, 0xff770000, 0xff550000, 0xff440000, 0xff220000, 0xff110000, 0xffeeeeee, 0xffdddddd,
    0xffbbbbbb, 0xffaaaaaa, 0xff888888, 0xff777777, 0xff555555, 0xff444444, 0xff222222, 0xff111111,
];
