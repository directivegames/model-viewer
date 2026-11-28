//! `KHR_draco_mesh_compression`: decodes a compressed primitive with the
//! pure-Rust `draco-core` decoder.

use draco_core::draco_types::DataType;
use draco_core::{DecoderBuffer, FaceIndex, Mesh, MeshDecoder};
use gltf::json::Value;
use gltf::mesh::Semantic;

use crate::data::Data;

pub const EXTENSION: &str = "KHR_draco_mesh_compression";

/// A decoded primitive: attributes as `f32` (with their component count),
/// keyed by glTF semantic, plus triangle indices.
pub struct Decoded {
    pub indices: Vec<u32>,
    attributes: Vec<(String, Vec<f32>, usize)>,
}

impl Decoded {
    /// The attribute for a glTF semantic name (`POSITION`, `TEXCOORD_0`, ...).
    pub fn get(&self, name: &str) -> Option<(&[f32], usize)> {
        self.attributes
            .iter()
            .find(|(n, _, _)| n == name)
            .map(|(_, v, c)| (v.as_slice(), *c))
    }
}

pub fn decode(primitive: &gltf::Primitive, ext: &Value, data: &Data) -> Result<Decoded, String> {
    let view = ext
        .get("bufferView")
        .and_then(Value::as_u64)
        .ok_or("missing bufferView")? as usize;
    let bytes = data.view(view).ok_or("compressed data is missing")?;
    let ids = ext
        .get("attributes")
        .and_then(Value::as_object)
        .ok_or("missing attributes")?;

    let mut buffer = DecoderBuffer::new(bytes);
    let mut mesh = Mesh::new();
    MeshDecoder::new()
        .decode(&mut buffer, &mut mesh)
        .map_err(|e| format!("{e:?}"))?;
    let points = mesh.num_points();

    let mut attributes = Vec::new();
    for (name, id) in ids {
        let Some(id) = id.as_u64() else { continue };
        let Some(att) = (0..mesh.num_attributes())
            .map(|i| mesh.attribute(i))
            .find(|a| a.unique_id() as u64 == id)
        else {
            continue;
        };
        let comps = att.num_components() as usize;
        let mut values = att.read_f32s(points, comps);
        // Integer attributes the glTF accessor marks as normalized.
        let normalized = semantic(name)
            .and_then(|s| primitive.get(&s))
            .is_some_and(|a| a.normalized());
        if normalized && let Some(max) = integer_max(att.data_type()) {
            for v in &mut values {
                *v = (*v / max).max(-1.0);
            }
        }
        attributes.push((name.clone(), values, comps));
    }

    let mut indices = Vec::with_capacity(mesh.num_faces() * 3);
    for f in 0..mesh.num_faces() {
        indices.extend(mesh.face(FaceIndex(f as u32)).map(|p| p.0));
    }
    Ok(Decoded {
        indices,
        attributes,
    })
}

fn semantic(name: &str) -> Option<Semantic> {
    Some(match name {
        "POSITION" => Semantic::Positions,
        "NORMAL" => Semantic::Normals,
        "TANGENT" => Semantic::Tangents,
        _ => {
            let (kind, n) = name.rsplit_once('_')?;
            let n: u32 = n.parse().ok()?;
            match kind {
                "TEXCOORD" => Semantic::TexCoords(n),
                "COLOR" => Semantic::Colors(n),
                "JOINTS" => Semantic::Joints(n),
                "WEIGHTS" => Semantic::Weights(n),
                _ => return None,
            }
        }
    })
}

fn integer_max(ty: DataType) -> Option<f32> {
    Some(match ty {
        DataType::Int8 => 127.0,
        DataType::Uint8 => 255.0,
        DataType::Int16 => 32767.0,
        DataType::Uint16 => 65535.0,
        DataType::Int32 => i32::MAX as f32,
        DataType::Uint32 => u32::MAX as f32,
        _ => return None,
    })
}
