//! Which glTF extensions the loader understands, and how far.

/// How an extension is handled.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Support {
    /// Decoded or rendered as specified.
    Full,
    /// Rendered with a simplification (see [`EXTENSIONS`]).
    Approximate,
    /// Read without error but has no visible effect.
    Ignored,
    /// Not known to the loader. A required unknown extension is reported as
    /// a warning; the model may look wrong.
    Unknown,
}

/// Every extension the loader knows, with how it is handled.
pub const EXTENSIONS: &[(&str, Support, &str)] = &[
    (
        "KHR_draco_mesh_compression",
        Support::Full,
        "Draco mesh decoding",
    ),
    (
        "EXT_meshopt_compression",
        Support::Full,
        "meshoptimizer buffer decoding",
    ),
    (
        "KHR_meshopt_compression",
        Support::Full,
        "meshoptimizer buffer decoding",
    ),
    (
        "KHR_mesh_quantization",
        Support::Full,
        "integer vertex attributes",
    ),
    (
        "EXT_mesh_gpu_instancing",
        Support::Full,
        "per-node instances",
    ),
    (
        "KHR_texture_basisu",
        Support::Full,
        "KTX2 / Basis Universal textures",
    ),
    ("EXT_texture_webp", Support::Full, "WebP textures"),
    (
        "EXT_texture_avif",
        Support::Ignored,
        "AVIF not decoded; a fallback image is used if present",
    ),
    (
        "KHR_texture_transform",
        Support::Full,
        "texture offset, rotation, scale",
    ),
    ("KHR_materials_unlit", Support::Full, "unlit materials"),
    (
        "KHR_materials_emissive_strength",
        Support::Full,
        "emissive strength",
    ),
    ("KHR_materials_ior", Support::Full, "index of refraction"),
    (
        "KHR_materials_specular",
        Support::Approximate,
        "factors only, no textures",
    ),
    (
        "KHR_materials_pbrSpecularGlossiness",
        Support::Approximate,
        "converted to metallic-roughness",
    ),
    (
        "KHR_materials_transmission",
        Support::Approximate,
        "drawn as transparency",
    ),
    (
        "KHR_materials_volume",
        Support::Ignored,
        "no refraction or absorption",
    ),
    (
        "KHR_materials_clearcoat",
        Support::Ignored,
        "no clear coat layer",
    ),
    ("KHR_materials_sheen", Support::Ignored, "no sheen layer"),
    (
        "KHR_materials_iridescence",
        Support::Ignored,
        "no thin-film effect",
    ),
    (
        "KHR_materials_anisotropy",
        Support::Ignored,
        "isotropic highlights",
    ),
    (
        "KHR_materials_dispersion",
        Support::Ignored,
        "no dispersion",
    ),
    (
        "KHR_materials_diffuse_transmission",
        Support::Ignored,
        "no diffuse transmission",
    ),
    (
        "KHR_materials_variants",
        Support::Ignored,
        "the default variant is shown",
    ),
    (
        "KHR_lights_punctual",
        Support::Approximate,
        "used with Lights from the file in the View panel (no shadows)",
    ),
    ("KHR_xmp_json_ld", Support::Ignored, "metadata"),
    ("KHR_animation_pointer", Support::Ignored, "not animated"),
];

/// How `name` is handled.
pub fn support(name: &str) -> Support {
    EXTENSIONS
        .iter()
        .find(|(n, _, _)| *n == name)
        .map_or(Support::Unknown, |(_, s, _)| *s)
}

/// A short note on how `name` is handled, if it is not fully supported.
pub fn note(name: &str) -> Option<&'static str> {
    EXTENSIONS
        .iter()
        .find(|(n, s, _)| *n == name && *s != Support::Full)
        .map(|(_, _, note)| *note)
}
