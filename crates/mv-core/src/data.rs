//! Buffer views and accessors.
//!
//! Resolves every buffer view to bytes, decoding `EXT_meshopt_compression`
//! / `KHR_meshopt_compression` views with meshoptimizer, and reads accessors
//! of any component type (`KHR_mesh_quantization`), normalized or not, with
//! byte strides and sparse substitution.

use std::borrow::Cow;

use glam::{Vec2, Vec3, Vec4};
use gltf::accessor::{DataType, Dimensions};
use gltf::json::Value;

use crate::scene::Warning;

const MESHOPT: [&str; 2] = ["EXT_meshopt_compression", "KHR_meshopt_compression"];

pub struct Data<'a> {
    views: Vec<Option<Cow<'a, [u8]>>>,
}

impl<'a> Data<'a> {
    pub fn new(
        document: &gltf::Document,
        buffers: &'a [Option<Vec<u8>>],
        warnings: &mut Vec<Warning>,
    ) -> Self {
        let views = document
            .views()
            .map(|view| {
                let compressed = MESHOPT.iter().find_map(|n| view.extension_value(n));
                if let Some(ext) = compressed {
                    match decode_meshopt(ext, buffers) {
                        Ok(bytes) => return Some(Cow::Owned(bytes)),
                        Err(e) => warnings.push(Warning(format!(
                            "buffer view {}: meshopt: {e}",
                            view.index()
                        ))),
                    }
                }
                let buffer = buffers.get(view.buffer().index())?.as_deref()?;
                buffer
                    .get(view.offset()..view.offset().checked_add(view.length())?)
                    .map(Cow::Borrowed)
            })
            .collect();
        Data { views }
    }

    /// The bytes of a buffer view, if they could be loaded.
    pub fn view(&self, index: usize) -> Option<&[u8]> {
        self.views.get(index)?.as_deref()
    }

    /// Reads an accessor as `f32`s (`count * components`), applying the
    /// normalization rules of glTF for integer types.
    pub fn floats(&self, accessor: &gltf::Accessor) -> Option<(Vec<f32>, usize)> {
        let comps = components(accessor.dimensions());
        let ty = accessor.data_type();
        let count = accessor.count();
        let normalized = accessor.normalized();
        let mut out = vec![0.0f32; count.checked_mul(comps)?];
        let read = |bytes: &[u8], at: usize| component(bytes, at, ty, normalized);

        if let Some(view) = accessor.view() {
            let bytes = self.view(view.index())?;
            let elem = comps * ty.size();
            let stride = view.stride().unwrap_or(elem).max(elem);
            for (i, chunk) in out.chunks_exact_mut(comps).enumerate() {
                let base = accessor.offset() + i * stride;
                for (c, v) in chunk.iter_mut().enumerate() {
                    *v = read(bytes, base + c * ty.size())?;
                }
            }
        }
        if let Some(sparse) = accessor.sparse() {
            let idx = sparse.indices();
            let idx_bytes = self.view(idx.view().index())?;
            let idx_ty = match idx.index_type() {
                gltf::accessor::sparse::IndexType::U8 => DataType::U8,
                gltf::accessor::sparse::IndexType::U16 => DataType::U16,
                gltf::accessor::sparse::IndexType::U32 => DataType::U32,
            };
            let values = sparse.values();
            let val_bytes = self.view(values.view().index())?;
            for k in 0..sparse.count() {
                let target = integer(idx_bytes, idx.offset() + k * idx_ty.size(), idx_ty)? as usize;
                let dst = out.get_mut(target * comps..(target + 1) * comps)?;
                for (c, v) in dst.iter_mut().enumerate() {
                    *v = read(val_bytes, values.offset() + (k * comps + c) * ty.size())?;
                }
            }
        }
        Some((out, comps))
    }

    /// Reads an index accessor (or any unsigned integer scalar accessor).
    pub fn indices(&self, accessor: &gltf::Accessor) -> Option<Vec<u32>> {
        let ty = accessor.data_type();
        if components(accessor.dimensions()) != 1 || accessor.sparse().is_some() {
            // Sparse index accessors do not occur in practice; go through floats.
            return self
                .floats(accessor)
                .map(|(v, _)| v.into_iter().map(|f| f as u32).collect());
        }
        let view = accessor.view()?;
        let bytes = self.view(view.index())?;
        let stride = view.stride().unwrap_or(ty.size()).max(ty.size());
        (0..accessor.count())
            .map(|i| integer(bytes, accessor.offset() + i * stride, ty))
            .collect()
    }

    pub fn vec2(&self, accessor: &gltf::Accessor) -> Option<Vec<Vec2>> {
        let (v, n) = self.floats(accessor)?;
        (n == 2).then(|| {
            v.as_chunks::<2>()
                .0
                .iter()
                .map(|c| Vec2::from(*c))
                .collect()
        })
    }

    pub fn vec3(&self, accessor: &gltf::Accessor) -> Option<Vec<Vec3>> {
        let (v, n) = self.floats(accessor)?;
        (n == 3).then(|| {
            v.as_chunks::<3>()
                .0
                .iter()
                .map(|c| Vec3::from(*c))
                .collect()
        })
    }

    pub fn vec4(&self, accessor: &gltf::Accessor) -> Option<Vec<Vec4>> {
        let (v, n) = self.floats(accessor)?;
        (n == 4).then(|| {
            v.as_chunks::<4>()
                .0
                .iter()
                .map(|c| Vec4::from(*c))
                .collect()
        })
    }

    /// `COLOR_n`: RGB or RGBA, returned as RGBA.
    pub fn colors(&self, accessor: &gltf::Accessor) -> Option<Vec<Vec4>> {
        let (v, n) = self.floats(accessor)?;
        match n {
            3 => Some(
                v.as_chunks::<3>()
                    .0
                    .iter()
                    .map(|c| Vec3::from(*c).extend(1.0))
                    .collect(),
            ),
            4 => Some(
                v.as_chunks::<4>()
                    .0
                    .iter()
                    .map(|c| Vec4::from(*c))
                    .collect(),
            ),
            _ => None,
        }
    }
}

pub fn components(d: Dimensions) -> usize {
    match d {
        Dimensions::Scalar => 1,
        Dimensions::Vec2 => 2,
        Dimensions::Vec3 => 3,
        Dimensions::Vec4 | Dimensions::Mat2 => 4,
        Dimensions::Mat3 => 9,
        Dimensions::Mat4 => 16,
    }
}

fn bytes<const N: usize>(data: &[u8], at: usize) -> Option<[u8; N]> {
    data.get(at..at.checked_add(N)?)?.try_into().ok()
}

fn integer(data: &[u8], at: usize, ty: DataType) -> Option<u32> {
    Some(match ty {
        DataType::U8 => *data.get(at)? as u32,
        DataType::U16 => u16::from_le_bytes(bytes(data, at)?) as u32,
        DataType::U32 => u32::from_le_bytes(bytes(data, at)?),
        DataType::I8 => *data.get(at)? as i8 as u32,
        DataType::I16 => i16::from_le_bytes(bytes(data, at)?) as u32,
        DataType::F32 => f32::from_le_bytes(bytes(data, at)?) as u32,
    })
}

fn component(data: &[u8], at: usize, ty: DataType, normalized: bool) -> Option<f32> {
    Some(match ty {
        DataType::F32 => f32::from_le_bytes(bytes(data, at)?),
        DataType::U8 => {
            let v = *data.get(at)? as f32;
            if normalized { v / 255.0 } else { v }
        }
        DataType::I8 => {
            let v = *data.get(at)? as i8 as f32;
            if normalized { (v / 127.0).max(-1.0) } else { v }
        }
        DataType::U16 => {
            let v = u16::from_le_bytes(bytes(data, at)?) as f32;
            if normalized { v / 65535.0 } else { v }
        }
        DataType::I16 => {
            let v = i16::from_le_bytes(bytes(data, at)?) as f32;
            if normalized {
                (v / 32767.0).max(-1.0)
            } else {
                v
            }
        }
        DataType::U32 => {
            let v = u32::from_le_bytes(bytes(data, at)?) as f32;
            if normalized { v / u32::MAX as f32 } else { v }
        }
    })
}

/// meshoptimizer is a C++ library, not built for the web.
#[cfg(target_arch = "wasm32")]
fn decode_meshopt(_: &Value, _: &[Option<Vec<u8>>]) -> Result<Vec<u8>, String> {
    Err("not supported in the web version".into())
}

/// Decodes one meshopt-compressed buffer view.
#[cfg(not(target_arch = "wasm32"))]
fn decode_meshopt(ext: &Value, buffers: &[Option<Vec<u8>>]) -> Result<Vec<u8>, String> {
    let num = |k: &str| ext.get(k).and_then(Value::as_u64).map(|v| v as usize);
    let text = |k: &str| ext.get(k).and_then(Value::as_str);
    let buffer = num("buffer").ok_or("missing buffer")?;
    let offset = num("byteOffset").unwrap_or(0);
    let length = num("byteLength").ok_or("missing byteLength")?;
    let stride = num("byteStride").ok_or("missing byteStride")?;
    let count = num("count").ok_or("missing count")?;
    let src = buffers
        .get(buffer)
        .and_then(|b| b.as_deref())
        .and_then(|b| b.get(offset..offset.checked_add(length)?))
        .ok_or("compressed data is missing")?;
    let size = count.checked_mul(stride).ok_or("too large")?;
    if size > 1 << 31 {
        return Err("too large".into());
    }
    let mut out = vec![0u8; size];
    let dst = out.as_mut_ptr().cast();
    let (s, n) = (src.as_ptr(), src.len());
    use meshopt::ffi;
    let rc = unsafe {
        match text("mode").unwrap_or("ATTRIBUTES") {
            "ATTRIBUTES" => {
                if stride == 0 || stride % 4 != 0 || stride > 256 {
                    return Err(format!("bad byteStride {stride}"));
                }
                ffi::meshopt_decodeVertexBuffer(dst, count, stride, s, n)
            }
            "TRIANGLES" | "INDICES" if !matches!(stride, 2 | 4) => {
                return Err(format!("bad index size {stride}"));
            }
            "TRIANGLES" => ffi::meshopt_decodeIndexBuffer(dst, count, stride, s, n),
            "INDICES" => ffi::meshopt_decodeIndexSequence(dst, count, stride, s, n),
            other => return Err(format!("unknown mode {other}")),
        }
    };
    if rc != 0 {
        return Err(format!("decoding failed ({rc})"));
    }
    unsafe {
        match text("filter").unwrap_or("NONE") {
            "NONE" => {}
            "OCTAHEDRAL" if matches!(stride, 4 | 8) => {
                ffi::meshopt_decodeFilterOct(dst, count, stride)
            }
            "QUATERNION" if stride == 8 => ffi::meshopt_decodeFilterQuat(dst, count, stride),
            "EXPONENTIAL" if stride % 4 == 0 => ffi::meshopt_decodeFilterExp(dst, count, stride),
            "COLOR" if matches!(stride, 4 | 8) => {
                ffi::meshopt_decodeFilterColor(dst, count, stride)
            }
            other => return Err(format!("unsupported filter {other} for stride {stride}")),
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalization() {
        assert_eq!(component(&[255], 0, DataType::U8, true), Some(1.0));
        assert_eq!(component(&[0x81], 0, DataType::I8, true), Some(-1.0));
        assert_eq!(component(&[0x80], 0, DataType::I8, true), Some(-1.0));
        assert_eq!(component(&[0xFF, 0x7F], 0, DataType::I16, true), Some(1.0));
        assert_eq!(component(&[5, 0], 0, DataType::U16, false), Some(5.0));
        assert_eq!(component(&[5], 1, DataType::U8, false), None);
    }

    #[test]
    fn meshopt_round_trip() {
        // Encode a small vertex buffer with meshoptimizer and decode it
        // through the glTF extension path.
        let verts: Vec<[u16; 4]> = (0..100u16).map(|i| [i, i * 2, i * 3, 1]).collect();
        let encoded = meshopt::encode_vertex_buffer(&verts).unwrap();
        let ext = meshopt_ext(encoded.len(), 100);
        let decoded = decode_meshopt(&ext, &[Some(encoded)]).unwrap();
        let expect: Vec<u8> = verts
            .iter()
            .flatten()
            .flat_map(|v| v.to_le_bytes())
            .collect();
        assert_eq!(decoded, expect);
    }

    fn meshopt_ext(len: usize, count: usize) -> Value {
        let mut v = Value::Object(Default::default());
        let m = v.as_object_mut().unwrap();
        m.insert("buffer".into(), 0.into());
        m.insert("byteLength".into(), len.into());
        m.insert("byteStride".into(), 8.into());
        m.insert("count".into(), count.into());
        m.insert("mode".into(), "ATTRIBUTES".into());
        v
    }
}
