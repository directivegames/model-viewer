//! Checks on a loaded model, whatever its format: invalid or suspicious
//! geometry, materials that ask for data the mesh lacks, textures that
//! are large or not a power of two, unused materials and images. Not the
//! Khronos glTF validator; these look at the scene as loaded.

use glam::Vec3;

use crate::scene::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Severity {
    /// The file is wrong: some of it cannot be shown correctly.
    Error,
    /// Probably a mistake, or something that shows differently in other
    /// viewers.
    Warning,
    /// Worth knowing; often fine.
    Note,
}

/// One finding.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Issue {
    pub severity: Severity,
    pub message: String,
    /// Why it matters, when that is not obvious.
    pub hint: Option<&'static str>,
}

/// Textures larger than this on a side do not load on some GPUs.
const LARGE_TEXTURE: u32 = 8192;
/// How many names an issue lists before "and N more".
const EXAMPLES: usize = 3;

/// Checks `scene`; findings are sorted, errors first.
pub fn check(scene: &Scene) -> Vec<Issue> {
    let mut out = Vec::new();
    geometry(scene, &mut out);
    materials(scene, &mut out);
    images(scene, &mut out);
    nodes(scene, &mut out);
    out.sort_by_key(|i| i.severity);
    out
}

/// Collects the names of the meshes an issue occurs in, for one message.
#[derive(Default)]
struct Tally {
    count: usize,
    names: Vec<String>,
}

impl Tally {
    fn add(&mut self, n: usize, name: &str) {
        if n == 0 {
            return;
        }
        self.count += n;
        if !self.names.iter().any(|x| x == name) {
            self.names.push(name.to_string());
        }
    }

    /// "in Body, Head and 3 more".
    fn place(&self) -> String {
        let shown: Vec<&str> = self
            .names
            .iter()
            .take(EXAMPLES)
            .map(String::as_str)
            .collect();
        let more = self.names.len().saturating_sub(EXAMPLES);
        let list = match (shown.as_slice(), more) {
            ([one], 0) => (*one).to_string(),
            ([a, b], 0) => format!("{a} and {b}"),
            (many, 0) => format!(
                "{} and {}",
                many[..many.len() - 1].join(", "),
                many[many.len() - 1]
            ),
            (many, more) => format!("{} and {more} more", many.join(", ")),
        };
        format!("in {list}")
    }

    /// Reports the count with `one` or `many` after it ("1 vertex …",
    /// "3 vertices …"), and where.
    fn report(
        &self,
        out: &mut Vec<Issue>,
        severity: Severity,
        one: &str,
        many: &str,
        hint: Option<&'static str>,
    ) {
        if self.count > 0 {
            let what = if self.count == 1 { one } else { many };
            out.push(Issue {
                severity,
                message: format!("{} {what} {}", self.count, self.place()),
                hint,
            });
        }
    }
}

fn plural(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

fn mesh_name(scene: &Scene, i: usize) -> String {
    scene.meshes[i]
        .name
        .clone()
        .filter(|n| !n.trim().is_empty())
        .unwrap_or_else(|| format!("mesh {i}"))
}

fn material_name(scene: &Scene, i: usize) -> String {
    scene.materials[i]
        .name
        .clone()
        .filter(|n| !n.trim().is_empty())
        .unwrap_or_else(|| format!("material {i}"))
}

fn geometry(scene: &Scene, out: &mut Vec<Issue>) {
    let mut bad_positions = Tally::default();
    let mut bad_normals = Tally::default();
    let mut bad_uvs = Tally::default();
    let mut bad_indices = Tally::default();
    let mut degenerate = Tally::default();
    let mut unnormalised = Tally::default();
    let mut weights = Tally::default();
    let mut missing_uv = Tally::default();
    let mut no_tangents = Tally::default();
    let mut big = Tally::default();
    let mut no_material = Tally::default();
    for (mi, mesh) in scene.meshes.iter().enumerate() {
        let name = mesh_name(scene, mi);
        for p in &mesh.primitives {
            let n = p.positions.len();
            bad_positions.add(p.positions.iter().filter(|v| !v.is_finite()).count(), &name);
            bad_normals.add(p.normals.iter().filter(|v| !v.is_finite()).count(), &name);
            for uvs in [&p.uv0, &p.uv1].into_iter().flatten() {
                bad_uvs.add(uvs.iter().filter(|v| !v.is_finite()).count(), &name);
            }
            unnormalised.add(
                p.normals
                    .iter()
                    .filter(|v| v.is_finite() && (v.length() - 1.0).abs() > 0.05)
                    .count(),
                &name,
            );
            let mut out_of_range = 0;
            let mut zero_area = 0;
            for t in p.indices.as_chunks::<3>().0 {
                if t.iter().any(|&i| i as usize >= n) {
                    out_of_range += 1;
                    continue;
                }
                let [a, b, c] = t.map(|i| p.positions[i as usize]);
                if t[0] == t[1]
                    || t[1] == t[2]
                    || t[0] == t[2]
                    || (b - a).cross(c - a) == Vec3::ZERO
                {
                    zero_area += 1;
                }
            }
            bad_indices.add(out_of_range, &name);
            degenerate.add(zero_area, &name);
            if let Some(w) = &p.weights {
                weights.add(
                    w.iter()
                        .filter(|w| (w.x + w.y + w.z + w.w - 1.0).abs() > 0.01)
                        .count(),
                    &name,
                );
            }
            if n > 65_535 {
                big.add(1, &name);
            }
            match p.material.and_then(|m| scene.materials.get(m)) {
                None => no_material.add(1, &name),
                Some(m) => {
                    let slots = [
                        &m.base_color_texture,
                        &m.metallic_roughness_texture,
                        &m.normal_texture,
                        &m.occlusion_texture,
                        &m.emissive_texture,
                    ];
                    let lacking = slots
                        .iter()
                        .filter_map(|s| s.as_ref())
                        .any(|t| p.uv(t.tex_coord).is_none());
                    if lacking {
                        missing_uv.add(1, &name);
                    }
                    if m.normal_texture.is_some() && p.tangents.is_none() {
                        no_tangents.add(1, &name);
                    }
                }
            }
        }
    }
    let r =
        |t: &Tally, out: &mut Vec<Issue>, sev, one, many, hint| t.report(out, sev, one, many, hint);
    r(
        &bad_positions,
        out,
        Severity::Error,
        "vertex with an invalid position",
        "vertices with an invalid position",
        None,
    );
    r(
        &bad_indices,
        out,
        Severity::Error,
        "triangle with an index out of range",
        "triangles with an index out of range",
        None,
    );
    r(
        &bad_normals,
        out,
        Severity::Error,
        "vertex with an invalid normal",
        "vertices with an invalid normal",
        None,
    );
    r(
        &bad_uvs,
        out,
        Severity::Error,
        "vertex with an invalid UV",
        "vertices with an invalid UV",
        None,
    );
    r(
        &missing_uv,
        out,
        Severity::Warning,
        "part whose material uses a UV set it does not have",
        "parts whose material uses a UV set they do not have",
        None,
    );
    r(
        &degenerate,
        out,
        Severity::Warning,
        "triangle with no area",
        "triangles with no area",
        None,
    );
    r(
        &unnormalised,
        out,
        Severity::Warning,
        "normal that is not unit length",
        "normals that are not unit length",
        None,
    );
    r(
        &weights,
        out,
        Severity::Warning,
        "vertex whose skin weights do not add up to 1",
        "vertices whose skin weights do not add up to 1",
        None,
    );
    r(
        &no_tangents,
        out,
        Severity::Note,
        "part with a normal map but no tangents",
        "parts with a normal map but no tangents",
        Some(
            "Tangents are worked out per pixel, which can differ from the MikkTSpace tangents the normal map was baked with.",
        ),
    );
    r(
        &no_material,
        out,
        Severity::Note,
        "part without a material",
        "parts without a material",
        Some("Drawn with the default grey material."),
    );
    r(
        &big,
        out,
        Severity::Note,
        "part with more than 65,535 vertices",
        "parts with more than 65,535 vertices",
        Some("Some engines and older GPUs need 16-bit indices."),
    );
}

fn materials(scene: &Scene, out: &mut Vec<Issue>) {
    let mut used = vec![false; scene.materials.len()];
    for inst in &scene.instances {
        for p in &scene.meshes[inst.mesh].primitives {
            if let Some(u) = p.material.and_then(|m| used.get_mut(m)) {
                *u = true;
            }
        }
    }
    let unused: Vec<String> = (0..used.len())
        .filter(|&i| !used[i])
        .map(|i| material_name(scene, i))
        .collect();
    if !unused.is_empty() {
        let tally = Tally {
            count: unused.len(),
            names: unused,
        };
        out.push(Issue {
            severity: Severity::Note,
            message: format!(
                "{} no part uses: {}",
                plural(tally.count, "material", "materials"),
                tally.place().trim_start_matches("in ")
            ),
            hint: None,
        });
    }
}

fn images(scene: &Scene, out: &mut Vec<Issue>) {
    let mut used = vec![false; scene.images.len()];
    for m in &scene.materials {
        for t in [
            &m.base_color_texture,
            &m.metallic_roughness_texture,
            &m.normal_texture,
            &m.occlusion_texture,
            &m.emissive_texture,
        ]
        .into_iter()
        .flatten()
        {
            if let Some(u) = scene
                .textures
                .get(t.texture)
                .and_then(|t| t.image)
                .and_then(|i| used.get_mut(i))
            {
                *u = true;
            }
        }
    }
    let name = |i: usize, img: &Image| {
        img.name
            .clone()
            .filter(|n| !n.trim().is_empty())
            .unwrap_or_else(|| format!("image {i}"))
    };
    let mut large = Tally::default();
    let mut odd = Tally::default();
    let mut unused = Tally::default();
    for (i, img) in scene.images.iter().enumerate() {
        let Some(img) = img else { continue };
        let n = name(i, img);
        if img.width.max(img.height) > LARGE_TEXTURE {
            large.add(1, &n);
        }
        if !img.width.is_power_of_two() || !img.height.is_power_of_two() {
            odd.add(1, &n);
        }
        if !used[i] {
            unused.add(1, &n);
        }
    }
    large.report(
        out,
        Severity::Warning,
        &format!("texture larger than {LARGE_TEXTURE} pixels"),
        &format!("textures larger than {LARGE_TEXTURE} pixels"),
        Some("Some GPUs cannot load textures this large."),
    );
    odd.report(
        out,
        Severity::Note,
        "texture whose size is not a power of two",
        "textures whose size is not a power of two",
        Some("Some engines and texture compressors need power-of-two sizes."),
    );
    unused.report(
        out,
        Severity::Note,
        "image no material uses",
        "images no material uses",
        None,
    );
}

fn nodes(scene: &Scene, out: &mut Vec<Issue>) {
    let mut mirrored = Tally::default();
    for inst in &scene.instances {
        if inst.skin.is_none() && inst.world.determinant() < 0.0 {
            let name = inst
                .node_name
                .clone()
                .filter(|n| !n.trim().is_empty())
                .unwrap_or_else(|| format!("node {}", inst.node));
            mirrored.add(1, &name);
        }
    }
    mirrored.report(
        out,
        Severity::Note,
        "mirrored part",
        "mirrored parts",
        Some("Negatively scaled: their faces wind the other way."),
    );
    let size = scene.bounds.size().max_element();
    if !scene.bounds.is_empty() && size > 0.0 && !(0.01..=10_000.0).contains(&size) {
        out.push(Issue {
            severity: Severity::Note,
            message: format!("The model is {size:.3e} units across"),
            hint: Some("Check its units: glTF uses metres."),
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::{Mat4, Vec4};

    fn scene_with(p: Primitive, materials: Vec<Material>) -> Scene {
        Scene {
            meshes: vec![Mesh {
                name: Some("Body".into()),
                primitives: vec![p],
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
            materials,
            ..Default::default()
        }
    }

    fn triangle() -> Primitive {
        Primitive {
            positions: vec![Vec3::ZERO, Vec3::X, Vec3::Y],
            normals: vec![Vec3::Z; 3],
            indices: vec![0, 1, 2],
            ..Default::default()
        }
    }

    #[test]
    fn a_clean_triangle_has_only_notes() {
        let issues = check(&scene_with(triangle(), Vec::new()));
        assert!(
            issues.iter().all(|i| i.severity == Severity::Note),
            "{issues:?}"
        );
    }

    #[test]
    fn finds_broken_geometry() {
        let mut p = triangle();
        p.positions[1] = Vec3::NAN;
        p.indices.extend([0, 0, 1, 0, 1, 9]);
        p.normals[2] = Vec3::Z * 3.0;
        p.weights = Some(vec![Vec4::new(0.5, 0.2, 0.0, 0.0); 3]);
        p.material = Some(0);
        let m = Material {
            base_color_texture: Some(TexRef {
                texture: 0,
                tex_coord: 1,
                transform: None,
            }),
            ..Default::default()
        };
        let issues = check(&scene_with(p, vec![m]));
        let text: Vec<&str> = issues.iter().map(|i| i.message.as_str()).collect();
        assert!(
            text.contains(&"1 vertex with an invalid position in Body"),
            "{text:?}"
        );
        assert!(text.contains(&"1 triangle with an index out of range in Body"));
        assert!(text.contains(&"1 triangle with no area in Body"));
        assert!(text.contains(&"1 normal that is not unit length in Body"));
        assert!(text.contains(&"3 vertices whose skin weights do not add up to 1 in Body"));
        assert!(text.iter().any(|t| t.contains("UV set it does not have")));
        assert_eq!(issues[0].severity, Severity::Error);
    }

    #[test]
    fn notes_unused_materials_and_odd_textures() {
        let mut scene = scene_with(triangle(), vec![Material::default()]);
        scene.images = vec![Some(Image {
            name: Some("wood.png".into()),
            width: 300,
            height: 256,
            rgba: Vec::new(),
        })];
        let issues = check(&scene);
        let text: Vec<&str> = issues.iter().map(|i| i.message.as_str()).collect();
        assert!(
            text.iter()
                .any(|t| t.starts_with("1 material no part uses")),
            "{text:?}"
        );
        assert!(text.contains(&"1 texture whose size is not a power of two in wood.png"));
        assert!(
            text.iter()
                .any(|t| t.starts_with("1 image no material uses"))
        );
    }

    #[test]
    fn lists_a_few_names() {
        let mut t = Tally::default();
        for n in ["a", "b", "c", "d", "e"] {
            t.add(1, n);
        }
        assert_eq!(t.place(), "in a, b, c and 2 more");
        let mut t = Tally::default();
        t.add(2, "a");
        t.add(1, "b");
        assert_eq!(t.place(), "in a and b");
        assert_eq!(plural(1, "vertex", "vertices"), "1 vertex");
    }
}
