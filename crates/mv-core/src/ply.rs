//! PLY (Stanford polygon file format), ASCII or binary, read as one of:
//!
//! - Gaussian splats, as Gaussian splatting training writes them
//!   (`f_dc_*`, `f_rest_*`, `opacity`, `scale_*`, `rot_*`);
//! - PlayCanvas compressed splats (`.compressed.ply` from SuperSplat:
//!   chunk bounds and packed 32-bit values);
//! - a mesh (a `face` element), with vertex normals, colours and UVs;
//! - a point cloud (vertices only), drawn as small round splats.

use glam::{Mat4, Quat, Vec2, Vec3, Vec4};

use crate::load::finish;
use crate::scene::*;
use crate::splat::{SH_C0, Splats, sigmoid};
use crate::{Error, Result};

pub(crate) fn load_slice(bytes: &[u8]) -> Result<Scene> {
    let ply = Ply::parse(bytes)?;
    let vertex = ply
        .element("vertex")
        .ok_or_else(|| parse("the file has no vertex element"))?;
    let mut warnings = Vec::new();
    if vertex.has("packed_position") && ply.element("chunk").is_some() {
        let splats = compressed_splats(&ply, vertex)?;
        return splats.into_scene("PLY (compressed Gaussian splats)".into(), warnings);
    }
    if vertex.has("f_dc_0") && vertex.has("scale_0") && vertex.has("rot_0") {
        let mut splats = splats(vertex)?;
        splats.flip_y_down();
        return splats.into_scene("PLY (Gaussian splats)".into(), warnings);
    }
    let faces = ply
        .element("face")
        .filter(|f| f.lists.is_some() && f.count > 0);
    match faces {
        Some(faces) => mesh(vertex, faces, &mut warnings, &ply.comments),
        None => points(vertex)?.into_scene("PLY (point cloud)".into(), warnings),
    }
}

fn parse(message: impl Into<String>) -> Error {
    Error::Parse {
        format: "PLY",
        message: message.into(),
    }
}

// ---------------------------------------------------------------- reading

#[derive(Debug, Clone, Copy, PartialEq)]
enum Ty {
    I8,
    U8,
    I16,
    U16,
    I32,
    U32,
    F32,
    F64,
}

impl Ty {
    fn parse(name: &str) -> Option<Ty> {
        Some(match name {
            "char" | "int8" => Ty::I8,
            "uchar" | "uint8" => Ty::U8,
            "short" | "int16" => Ty::I16,
            "ushort" | "uint16" => Ty::U16,
            "int" | "int32" => Ty::I32,
            "uint" | "uint32" => Ty::U32,
            "float" | "float32" => Ty::F32,
            "double" | "float64" => Ty::F64,
            _ => return None,
        })
    }

    fn size(self) -> usize {
        match self {
            Ty::I8 | Ty::U8 => 1,
            Ty::I16 | Ty::U16 => 2,
            Ty::I32 | Ty::U32 | Ty::F32 => 4,
            Ty::F64 => 8,
        }
    }

    /// Reads one value from the start of `b`.
    fn read(self, b: &[u8], big: bool) -> f64 {
        macro_rules! num {
            ($t:ty, $n:expr) => {{
                let a: [u8; $n] = b[..$n].try_into().unwrap();
                (if big {
                    <$t>::from_be_bytes(a)
                } else {
                    <$t>::from_le_bytes(a)
                }) as f64
            }};
        }
        match self {
            Ty::I8 => b[0] as i8 as f64,
            Ty::U8 => b[0] as f64,
            Ty::I16 => num!(i16, 2),
            Ty::U16 => num!(u16, 2),
            Ty::I32 => num!(i32, 4),
            Ty::U32 => num!(u32, 4),
            Ty::F32 => num!(f32, 4),
            Ty::F64 => num!(f64, 8),
        }
    }
}

struct Prop {
    name: String,
    ty: Ty,
    /// The count's type, for a list property.
    list: Option<Ty>,
}

enum Rows<'a> {
    /// Binary rows of a fixed size: each property at its offset.
    Fixed {
        bytes: &'a [u8],
        stride: usize,
        offsets: Vec<usize>,
        big: bool,
    },
    /// The scalar properties of every row, row by row (ASCII files, and
    /// binary elements with a list).
    Table(Vec<f64>),
}

struct Element<'a> {
    name: String,
    count: usize,
    props: Vec<Prop>,
    rows: Rows<'a>,
    /// The first list property of each row: where its items start in
    /// `items` (`count + 1` entries) and the items.
    lists: Option<(Vec<usize>, Vec<u32>)>,
}

/// One scalar property of an element.
struct Column<'e, 'a> {
    element: &'e Element<'a>,
    /// Index among the scalar properties.
    slot: usize,
    ty: Ty,
}

impl Column<'_, '_> {
    fn get(&self, row: usize) -> f32 {
        self.get64(row) as f32
    }

    fn get64(&self, row: usize) -> f64 {
        match &self.element.rows {
            Rows::Fixed {
                bytes,
                stride,
                offsets,
                big,
            } => self
                .ty
                .read(&bytes[row * stride + offsets[self.slot]..], *big),
            Rows::Table(t) => t[row * self.element.scalars() + self.slot],
        }
    }

    fn get_u32(&self, row: usize) -> u32 {
        self.get64(row) as u32
    }

    /// A colour channel as 0..1: integers are scaled from their range.
    fn unit(&self, row: usize) -> f32 {
        let v = self.get(row);
        match self.ty {
            Ty::U8 => v / 255.0,
            Ty::U16 => v / 65535.0,
            _ => v,
        }
    }
}

impl<'a> Element<'a> {
    fn scalars(&self) -> usize {
        self.props.iter().filter(|p| p.list.is_none()).count()
    }

    fn column(&self, name: &str) -> Option<Column<'_, 'a>> {
        let mut slot = 0;
        for p in &self.props {
            if p.list.is_none() {
                if p.name == name {
                    return Some(Column {
                        element: self,
                        slot,
                        ty: p.ty,
                    });
                }
                slot += 1;
            }
        }
        None
    }

    fn has(&self, name: &str) -> bool {
        self.column(name).is_some()
    }

    fn need(&self, name: &str) -> Result<Column<'_, 'a>> {
        self.column(name)
            .ok_or_else(|| parse(format!("the {} element has no {name} property", self.name)))
    }
}

struct Ply<'a> {
    elements: Vec<Element<'a>>,
    comments: Vec<String>,
}

impl<'a> Ply<'a> {
    fn element(&self, name: &str) -> Option<&Element<'a>> {
        self.elements.iter().find(|e| e.name == name)
    }

    fn parse(bytes: &'a [u8]) -> Result<Ply<'a>> {
        // The header: ASCII lines up to "end_header".
        let end =
            find(bytes, b"end_header").ok_or_else(|| parse("the header has no end_header line"))?;
        let mut body = end + b"end_header".len();
        if bytes.get(body) == Some(&b'\r') {
            body += 1;
        }
        if bytes.get(body) == Some(&b'\n') {
            body += 1;
        }
        let header =
            std::str::from_utf8(&bytes[..end]).map_err(|_| parse("the header is not text"))?;
        let mut lines = header.lines().map(str::trim);
        if lines.next() != Some("ply") {
            return Err(parse("not a PLY file"));
        }
        let mut encoding = None;
        let mut comments = Vec::new();
        let mut defs: Vec<(String, usize, Vec<Prop>)> = Vec::new();
        for line in lines {
            let mut words = line.split_ascii_whitespace();
            match words.next() {
                Some("format") => {
                    encoding = Some(match words.next() {
                        Some("ascii") => Encoding::Ascii,
                        Some("binary_little_endian") => Encoding::Binary { big: false },
                        Some("binary_big_endian") => Encoding::Binary { big: true },
                        other => return Err(parse(format!("unknown format {other:?}"))),
                    })
                }
                Some("comment") | Some("obj_info") => {
                    comments.push(line.split_once(' ').map_or("", |s| s.1).trim().to_owned())
                }
                Some("element") => {
                    let name = words.next().unwrap_or_default().to_owned();
                    let count = words
                        .next()
                        .and_then(|c| c.parse().ok())
                        .ok_or_else(|| parse(format!("bad element line {line:?}")))?;
                    defs.push((name, count, Vec::new()));
                }
                Some("property") => {
                    let bad = || parse(format!("bad property line {line:?}"));
                    let (_, _, props) = defs.last_mut().ok_or_else(bad)?;
                    let first = words.next().ok_or_else(bad)?;
                    let prop = if first == "list" {
                        let count = Ty::parse(words.next().ok_or_else(bad)?).ok_or_else(bad)?;
                        let ty = Ty::parse(words.next().ok_or_else(bad)?).ok_or_else(bad)?;
                        Prop {
                            name: words.next().ok_or_else(bad)?.to_owned(),
                            ty,
                            list: Some(count),
                        }
                    } else {
                        Prop {
                            ty: Ty::parse(first).ok_or_else(bad)?,
                            name: words.next().ok_or_else(bad)?.to_owned(),
                            list: None,
                        }
                    };
                    props.push(prop);
                }
                _ => {}
            }
        }
        let encoding = encoding.ok_or_else(|| parse("the header has no format line"))?;
        let mut elements = Vec::new();
        match encoding {
            Encoding::Binary { big } => {
                let mut at = body;
                for (name, count, props) in defs {
                    let (element, used) =
                        read_binary(&bytes[at.min(bytes.len())..], name, count, props, big)?;
                    at += used;
                    elements.push(element);
                }
            }
            Encoding::Ascii => {
                let text = String::from_utf8_lossy(&bytes[body..]);
                let mut words = text.split_ascii_whitespace();
                for (name, count, props) in defs {
                    elements.push(read_ascii(&mut words, name, count, props)?);
                }
            }
        }
        Ok(Ply { elements, comments })
    }
}

enum Encoding {
    Ascii,
    Binary { big: bool },
}

fn find(hay: &[u8], needle: &[u8]) -> Option<usize> {
    // The header is short: only look at its start.
    let hay = &hay[..hay.len().min(1 << 20)];
    hay.windows(needle.len()).position(|w| w == needle)
}

fn truncated() -> Error {
    parse("the file is truncated")
}

/// Reads an element's rows; returns it and the bytes it took.
fn read_binary<'a>(
    bytes: &'a [u8],
    name: String,
    count: usize,
    props: Vec<Prop>,
    big: bool,
) -> Result<(Element<'a>, usize)> {
    if props.iter().all(|p| p.list.is_none()) {
        let mut offsets = Vec::new();
        let mut stride = 0;
        for p in &props {
            offsets.push(stride);
            stride += p.ty.size();
        }
        let size = stride.checked_mul(count).ok_or_else(truncated)?;
        if bytes.len() < size {
            return Err(truncated());
        }
        let rows = Rows::Fixed {
            bytes: &bytes[..size],
            stride,
            offsets,
            big,
        };
        return Ok((
            Element {
                name,
                count,
                props,
                rows,
                lists: None,
            },
            size,
        ));
    }
    let mut at = 0;
    let mut table = Vec::new();
    let mut starts = vec![0usize];
    let mut items = Vec::new();
    for _ in 0..count {
        let mut first_list = true;
        for p in &props {
            let need = |at: usize, n: usize| {
                if at + n > bytes.len() {
                    Err(truncated())
                } else {
                    Ok(())
                }
            };
            match p.list {
                None => {
                    need(at, p.ty.size())?;
                    table.push(p.ty.read(&bytes[at..], big));
                    at += p.ty.size();
                }
                Some(count_ty) => {
                    need(at, count_ty.size())?;
                    let n = count_ty.read(&bytes[at..], big) as usize;
                    at += count_ty.size();
                    need(at, n * p.ty.size())?;
                    if first_list {
                        for i in 0..n {
                            items.push(p.ty.read(&bytes[at + i * p.ty.size()..], big) as u32);
                        }
                    }
                    at += n * p.ty.size();
                    first_list = false;
                }
            }
        }
        starts.push(items.len());
    }
    Ok((
        Element {
            name,
            count,
            props,
            rows: Rows::Table(table),
            lists: Some((starts, items)),
        },
        at,
    ))
}

fn read_ascii<'a, 't>(
    words: &mut impl Iterator<Item = &'t str>,
    name: String,
    count: usize,
    props: Vec<Prop>,
) -> Result<Element<'a>> {
    let has_list = props.iter().any(|p| p.list.is_some());
    let mut next = || -> Result<f64> {
        words
            .next()
            .ok_or_else(truncated)?
            .parse::<f64>()
            .map_err(|_| parse("a value is not a number"))
    };
    let mut table = Vec::new();
    let mut starts = vec![0usize];
    let mut items = Vec::new();
    for _ in 0..count {
        let mut first_list = true;
        for p in &props {
            match p.list {
                None => table.push(next()?),
                Some(_) => {
                    let n = next()? as usize;
                    for _ in 0..n {
                        let v = next()?;
                        if first_list {
                            items.push(v as u32);
                        }
                    }
                    first_list = false;
                }
            }
        }
        starts.push(items.len());
    }
    Ok(Element {
        name,
        count,
        props,
        rows: Rows::Table(table),
        lists: has_list.then_some((starts, items)),
    })
}

// ---------------------------------------------------------------- splats

/// Gaussian splatting's own PLY layout.
fn splats(v: &Element) -> Result<Splats> {
    let n = v.count;
    let col = |name: &str| v.need(name);
    let (x, y, z) = (col("x")?, col("y")?, col("z")?);
    let dc = [col("f_dc_0")?, col("f_dc_1")?, col("f_dc_2")?];
    let opacity = col("opacity")?;
    let scale = [col("scale_0")?, col("scale_1")?, col("scale_2")?];
    let rot = [col("rot_0")?, col("rot_1")?, col("rot_2")?, col("rot_3")?];
    let mut s = Splats {
        positions: (0..n)
            .map(|i| Vec3::new(x.get(i), y.get(i), z.get(i)))
            .collect(),
        scales: (0..n)
            .map(|i| Vec3::new(scale[0].get(i), scale[1].get(i), scale[2].get(i)).exp())
            .collect(),
        rotations: (0..n)
            .map(|i| Quat::from_xyzw(rot[1].get(i), rot[2].get(i), rot[3].get(i), rot[0].get(i)))
            .collect(),
        colors: (0..n)
            .map(|i| {
                let c = Vec3::new(dc[0].get(i), dc[1].get(i), dc[2].get(i));
                (Vec3::splat(0.5) + c * SH_C0).extend(sigmoid(opacity.get(i)))
            })
            .collect(),
        ..Default::default()
    };
    // f_rest_*: all red coefficients, then green, then blue.
    let rest: Vec<Column> = (0..)
        .map_while(|i| v.column(&format!("f_rest_{i}")))
        .collect();
    let per_channel = rest.len() / 3;
    if let Some(degree) = degree_of(per_channel) {
        s.set_sh(degree, n, |i, j, c| rest[c * per_channel + j].get(i));
    }
    Ok(s)
}

/// The spherical harmonics degree with `k` coefficients per channel
/// (degree 4 keeps its first three degrees).
fn degree_of(k: usize) -> Option<u32> {
    match k {
        3 => Some(1),
        8 => Some(2),
        15 | 24 => Some(3),
        _ => None,
    }
}

/// PlayCanvas's compressed PLY: per 256 splats, the bounds of their
/// positions, scales and colours; per splat, four 32-bit packed values;
/// view-dependent colour as bytes.
fn compressed_splats(ply: &Ply, v: &Element) -> Result<Splats> {
    let chunk = ply
        .element("chunk")
        .ok_or_else(|| parse("no chunk element"))?;
    let n = v.count;
    if chunk.count * 256 < n {
        return Err(parse("too few chunks for the splats"));
    }
    let c = |name: &str| chunk.need(name);
    let bounds = |prefix: &str| -> Result<[Column; 6]> {
        Ok([
            c(&format!("min_{prefix}x"))?,
            c(&format!("min_{prefix}y"))?,
            c(&format!("min_{prefix}z"))?,
            c(&format!("max_{prefix}x"))?,
            c(&format!("max_{prefix}y"))?,
            c(&format!("max_{prefix}z"))?,
        ])
    };
    let pos_bounds = bounds("")?;
    let scale_bounds = bounds("scale_")?;
    let color_bounds =
        ["min_r", "min_g", "min_b", "max_r", "max_g", "max_b"].map(|name| chunk.column(name));
    let get_bounds = |cols: &[Column; 6], ch: usize| {
        let min = Vec3::new(cols[0].get(ch), cols[1].get(ch), cols[2].get(ch));
        let max = Vec3::new(cols[3].get(ch), cols[4].get(ch), cols[5].get(ch));
        (min, max)
    };
    let unorm = |v: u32, bits: u32| (v & ((1 << bits) - 1)) as f32 / ((1u32 << bits) - 1) as f32;
    let unpack_11_10_11 = |v: u32| Vec3::new(unorm(v >> 21, 11), unorm(v >> 11, 10), unorm(v, 11));
    let (position, rotation, scale, color) = (
        v.need("packed_position")?,
        v.need("packed_rotation")?,
        v.need("packed_scale")?,
        v.need("packed_color")?,
    );
    let mut s = Splats {
        positions: Vec::with_capacity(n),
        rotations: Vec::with_capacity(n),
        scales: Vec::with_capacity(n),
        colors: Vec::with_capacity(n),
        ..Default::default()
    };
    for i in 0..n {
        let ch = i / 256;
        let (min, max) = get_bounds(&pos_bounds, ch);
        s.positions
            .push(min + (max - min) * unpack_11_10_11(position.get_u32(i)));
        let (min, max) = get_bounds(&scale_bounds, ch);
        s.scales
            .push((min + (max - min) * unpack_11_10_11(scale.get_u32(i))).exp());

        let r = rotation.get_u32(i);
        let norm = std::f32::consts::SQRT_2;
        let a = (unorm(r >> 20, 10) - 0.5) * norm;
        let b = (unorm(r >> 10, 10) - 0.5) * norm;
        let cc = (unorm(r, 10) - 0.5) * norm;
        let m = (1.0 - (a * a + b * b + cc * cc)).max(0.0).sqrt();
        s.rotations.push(match r >> 30 {
            0 => Quat::from_xyzw(a, b, cc, m),
            1 => Quat::from_xyzw(m, b, cc, a),
            2 => Quat::from_xyzw(b, m, cc, a),
            _ => Quat::from_xyzw(b, cc, m, a),
        });

        let p = color.get_u32(i);
        let mut rgb = Vec3::new(unorm(p >> 24, 8), unorm(p >> 16, 8), unorm(p >> 8, 8));
        if let [Some(r0), Some(g0), Some(b0), Some(r1), Some(g1), Some(b1)] = &color_bounds {
            let min = Vec3::new(r0.get(ch), g0.get(ch), b0.get(ch));
            let max = Vec3::new(r1.get(ch), g1.get(ch), b1.get(ch));
            rgb = min + (max - min) * rgb;
        }
        s.colors.push(rgb.extend(unorm(p, 8)));
    }
    if let Some(sh) = ply.element("sh").filter(|e| e.count == n) {
        let rest: Vec<Column> = (0..)
            .map_while(|i| sh.column(&format!("f_rest_{i}")))
            .collect();
        let per_channel = rest.len() / 3;
        if let Some(degree) = degree_of(per_channel) {
            s.set_sh(degree, n, |i, j, c| {
                rest[c * per_channel + j].get(i) * (8.0 / 255.0) - 4.0
            });
        }
    }
    s.flip_y_down();
    Ok(s)
}

// ---------------------------------------------------------------- meshes

/// The first of `names` the element has.
fn any<'e, 'a>(v: &'e Element<'a>, names: &[&str]) -> Option<Column<'e, 'a>> {
    names.iter().find_map(|n| v.column(n))
}

fn srgb_to_linear(c: f32) -> f32 {
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

/// Vertex colours as display values (0..1) and alpha, if the vertices
/// have them.
fn vertex_colors(v: &Element) -> Option<Vec<Vec4>> {
    let r = any(v, &["red", "r", "diffuse_red"])?;
    let g = any(v, &["green", "g", "diffuse_green"])?;
    let b = any(v, &["blue", "b", "diffuse_blue"])?;
    let a = any(v, &["alpha", "a"]);
    Some(
        (0..v.count)
            .map(|i| {
                Vec4::new(
                    r.unit(i),
                    g.unit(i),
                    b.unit(i),
                    a.as_ref().map_or(1.0, |a| a.unit(i)),
                )
            })
            .collect(),
    )
}

fn mesh(
    v: &Element,
    faces: &Element,
    warnings: &mut Vec<Warning>,
    comments: &[String],
) -> Result<Scene> {
    let (x, y, z) = (v.need("x")?, v.need("y")?, v.need("z")?);
    let n = v.count;
    let positions: Vec<Vec3> = (0..n)
        .map(|i| Vec3::new(x.get(i), y.get(i), z.get(i)))
        .collect();
    let (starts, items) = faces
        .lists
        .as_ref()
        .ok_or_else(|| parse("faces without vertex lists"))?;
    let mut indices = Vec::new();
    let mut bad = 0usize;
    for f in 0..faces.count {
        let face = &items[starts[f]..starts[f + 1]];
        if face.len() < 3 || face.iter().any(|&i| i as usize >= n) {
            bad += 1;
            continue;
        }
        // Polygons as triangle fans.
        for k in 1..face.len() - 1 {
            indices.extend_from_slice(&[face[0], face[k], face[k + 1]]);
        }
    }
    if bad > 0 {
        warnings.push(Warning(format!(
            "{bad} face(s) with fewer than three corners or bad vertex numbers are not shown"
        )));
    }
    if indices.is_empty() {
        return Err(Error::Empty);
    }
    let normals = match (v.column("nx"), v.column("ny"), v.column("nz")) {
        (Some(nx), Some(ny), Some(nz)) => (0..n)
            .map(|i| Vec3::new(nx.get(i), ny.get(i), nz.get(i)).normalize_or(Vec3::Y))
            .collect(),
        _ => smooth_normals(&positions, &indices),
    };
    let uv0 = match (
        any(v, &["s", "u", "texture_u", "texture_s"]),
        any(v, &["t", "v", "texture_v", "texture_t"]),
    ) {
        // PLY's texture coordinates start at the bottom.
        (Some(s), Some(t)) => Some(
            (0..n)
                .map(|i| Vec2::new(s.get(i), 1.0 - t.get(i)))
                .collect(),
        ),
        _ => None,
    };
    let colors = vertex_colors(v).map(|c| {
        c.into_iter()
            .map(|c| {
                Vec4::new(
                    srgb_to_linear(c.x),
                    srgb_to_linear(c.y),
                    srgb_to_linear(c.z),
                    c.w,
                )
            })
            .collect::<Vec<_>>()
    });
    let translucent = colors.as_ref().is_some_and(|c| c.iter().any(|c| c.w < 1.0));
    if comments.iter().any(|c| c.starts_with("TextureFile")) {
        warnings.push(Warning("the PLY file's texture image is not shown".into()));
    }
    let mut bounds = Aabb::EMPTY;
    for &p in &positions {
        bounds.extend(p);
    }
    let primitive = Primitive {
        positions,
        normals,
        uv0,
        colors,
        indices,
        material: Some(0),
        bounds,
        ..Default::default()
    };
    let material = Material {
        name: Some("PLY".into()),
        metallic: 0.0,
        roughness: 0.8,
        // Scans often wind their faces either way.
        double_sided: true,
        alpha_mode: if translucent {
            AlphaMode::Blend
        } else {
            AlphaMode::Opaque
        },
        ..Default::default()
    };
    let info = ModelInfo {
        meshes: 1,
        primitives: 1,
        nodes: 1,
        materials: 1,
        generator: Some("PLY (mesh)".into()),
        ..Default::default()
    };
    finish(Scene {
        meshes: vec![Mesh {
            name: None,
            primitives: vec![primitive],
            weights: Vec::new(),
        }],
        instances: vec![Instance {
            mesh: 0,
            node_name: None,
            world: Mat4::IDENTITY,
            node: 0,
            local: Mat4::IDENTITY,
            skin: None,
        }],
        nodes: vec![Node {
            name: Some("mesh".into()),
            parent: None,
            children: Vec::new(),
            translation: Vec3::ZERO,
            rotation: Quat::IDENTITY,
            scale: Vec3::ONE,
            weights: None,
        }],
        roots: vec![0],
        materials: vec![material],
        info,
        warnings: std::mem::take(warnings),
        ..Default::default()
    })
}

/// Vertex normals averaged from the faces around each vertex, weighted by
/// their area.
fn smooth_normals(positions: &[Vec3], indices: &[u32]) -> Vec<Vec3> {
    let mut normals = vec![Vec3::ZERO; positions.len()];
    for t in indices.as_chunks::<3>().0 {
        let [a, b, c] = t.map(|i| i as usize);
        let n = (positions[b] - positions[a]).cross(positions[c] - positions[a]);
        normals[a] += n;
        normals[b] += n;
        normals[c] += n;
    }
    for n in &mut normals {
        *n = n.normalize_or(Vec3::Y);
    }
    normals
}

// ---------------------------------------------------------------- points

/// A point cloud as round splats about as wide as the gaps between points.
fn points(v: &Element) -> Result<Splats> {
    let (x, y, z) = (v.need("x")?, v.need("y")?, v.need("z")?);
    let n = v.count;
    let positions: Vec<Vec3> = (0..n)
        .map(|i| Vec3::new(x.get(i), y.get(i), z.get(i)))
        .collect();
    let size = point_spacing(&positions) * 0.6;
    let colors = vertex_colors(v)
        .map(|c| c.into_iter().map(|c| c.truncate().extend(1.0)).collect())
        .unwrap_or_else(|| vec![Vec4::new(0.8, 0.8, 0.8, 1.0); n]);
    Ok(Splats {
        positions,
        rotations: vec![Quat::IDENTITY; n],
        scales: vec![Vec3::splat(size); n],
        colors,
        ..Default::default()
    })
}

/// The typical distance between neighbouring points, taking them as
/// samples of surfaces (as scans are): the points per occupied cell of a
/// grid give the spacing within a cell.
fn point_spacing(positions: &[Vec3]) -> f32 {
    let mut bounds = Aabb::EMPTY;
    for p in positions.iter().filter(|p| p.is_finite()) {
        bounds.extend(*p);
    }
    let size = bounds.size().max_element();
    if positions.len() < 2 || size <= 0.0 {
        return size.max(1e-3) * 0.01 + 1e-3;
    }
    // Coarser grids until the cells hold a few points each.
    let mut bits = 8u32;
    loop {
        let side = 1u32 << bits;
        let cell = size / side as f32;
        let mut occupied = vec![0u64; ((1usize << (3 * bits)) / 64).max(1)];
        let mut cells = 0usize;
        for p in positions.iter().filter(|p| p.is_finite()) {
            let c = ((*p - bounds.min) / cell)
                .as_uvec3()
                .min(glam::UVec3::splat(side - 1));
            let i = ((c.x << (2 * bits)) | (c.y << bits) | c.z) as usize;
            let (word, bit) = (i / 64, i % 64);
            if occupied[word] & (1 << bit) == 0 {
                occupied[word] |= 1 << bit;
                cells += 1;
            }
        }
        let per_cell = positions.len() as f32 / cells.max(1) as f32;
        if per_cell >= 4.0 || bits == 0 {
            return cell / per_cell.sqrt();
        }
        bits -= 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_an_ascii_mesh() {
        let text = "ply\nformat ascii 1.0\ncomment made by hand\nelement vertex 4\n\
                    property float x\nproperty float y\nproperty float z\n\
                    property uchar red\nproperty uchar green\nproperty uchar blue\n\
                    element face 1\nproperty list uchar int vertex_indices\nend_header\n\
                    0 0 0 255 0 0\n1 0 0 0 255 0\n1 1 0 0 0 255\n0 1 0 255 255 255\n\
                    4 0 1 2 3\n";
        let scene = load_slice(text.as_bytes()).unwrap();
        assert_eq!(scene.info.triangles, 2);
        let p = &scene.meshes[0].primitives[0];
        assert_eq!(p.indices, [0, 1, 2, 0, 2, 3]);
        assert_eq!(p.colors.as_ref().unwrap()[0], Vec4::new(1.0, 0.0, 0.0, 1.0));
        assert!(p.normals[0].abs_diff_eq(Vec3::Z, 1e-6));
    }

    fn binary_splats(big: bool) -> Vec<u8> {
        let fmt = if big {
            "binary_big_endian"
        } else {
            "binary_little_endian"
        };
        let names = [
            "x", "y", "z", "nx", "ny", "nz", "f_dc_0", "f_dc_1", "f_dc_2", "opacity", "scale_0",
            "scale_1", "scale_2", "rot_0", "rot_1", "rot_2", "rot_3",
        ];
        let mut out = format!("ply\nformat {fmt} 1.0\nelement vertex 2\n");
        for n in names {
            out += &format!("property float {n}\n");
        }
        out += "end_header\n";
        let mut bytes = out.into_bytes();
        for i in 0..2 {
            let values = [
                i as f32, 2.0, 3.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0,
                0.0, 0.0,
            ];
            for v in values {
                bytes.extend(if big {
                    v.to_be_bytes()
                } else {
                    v.to_le_bytes()
                });
            }
        }
        bytes
    }

    #[test]
    fn reads_binary_splats() {
        for big in [false, true] {
            let scene = load_slice(&binary_splats(big)).unwrap();
            let s = scene.splats.as_ref().unwrap();
            assert_eq!(scene.info.splats, 2);
            // Turned Y up.
            assert_eq!(s.positions[1], Vec3::new(1.0, -2.0, -3.0));
            assert_eq!(s.scales[0], Vec3::ONE);
            assert!((s.colors[0] - Vec4::splat(0.5)).abs().max_element() < 1e-6);
        }
    }

    #[test]
    fn reads_a_point_cloud() {
        let mut text = String::from(
            "ply\nformat ascii 1.0\nelement vertex 100\nproperty double x\n\
             property double y\nproperty double z\nend_header\n",
        );
        for i in 0..100 {
            text += &format!("{} {} 0\n", i % 10, i / 10);
        }
        let scene = load_slice(text.as_bytes()).unwrap();
        let s = scene.splats.unwrap();
        assert_eq!(s.len(), 100);
        // Points one unit apart: splats about that wide.
        assert!(
            s.scales[0].x > 0.2 && s.scales[0].x < 1.5,
            "{}",
            s.scales[0]
        );
    }
}
