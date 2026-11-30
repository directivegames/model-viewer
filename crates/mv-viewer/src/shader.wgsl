// Model shader: glTF metallic-roughness with one directional light (with a
// shadow map) and a hemisphere ambient, plus debug views. Outputs linear
// colour to an sRGB target.

struct Globals {
    view_proj: mat4x4<f32>,
    eye: vec4<f32>,
    // Direction towards the light (xyz).
    light_dir: vec4<f32>,
    // Light colour times intensity (rgb).
    light_color: vec4<f32>,
    sky: vec4<f32>,
    ground: vec4<f32>,
    // x: 0 shaded, 1 base colour, 2 normals, 3 UV checker. y: 1 = lighting
    // on. z: 1 = shadows on. w: how many of `lights` light the model
    // instead of the key light (0: the key light).
    mode: vec4<u32>,
    // Ground grid: x height, y cell size, z half extent, w unused.
    grid: vec4<f32>,
    grid_color: vec4<f32>,
    // Grid centre on the ground plane: x, z.
    grid_center: vec4<f32>,
    // World to shadow map clip space (the key light's orthographic view).
    light_view_proj: mat4x4<f32>,
    // x: one shadow map texel in world units, y: ground shadow opacity.
    shadow: vec4<f32>,
    // x: 1 = highlight the draws flagged in `highlighted`, y: 1 = draw
    // call colours (over any shading mode).
    debug: vec4<u32>,
    // x: exposure factor, y: 1 = environment lighting, z: the reflection
    // map's last level.
    env: vec4<f32>,
    // The environment's diffuse light: SH coefficients (rgb), already
    // convolved and divided by pi.
    sh: array<vec4<f32>, 9>,
    // Clip space back to world space.
    inv_view_proj: mat4x4<f32>,
};
@group(0) @binding(0) var<uniform> g: Globals;

// One of the file's lights (KHR_lights_punctual), in world space.
struct Light {
    // xyz position; w: 0 directional, 1 point, 2 spot.
    position: vec4<f32>,
    // xyz the direction it shines; w: range (0: none).
    direction: vec4<f32>,
    // rgb colour times intensity.
    color: vec4<f32>,
    // Spot cone: x scale, y offset.
    cone: vec4<f32>,
};
@group(0) @binding(1) var<storage, read> lights: array<Light>;

// The key light's depth from the shadow pass. Not bound in that pass.
@group(3) @binding(0) var shadow_map: texture_depth_2d;
@group(3) @binding(1) var shadow_smp: sampler_comparison;
// The environment (equirectangular), one roughness per mip level, and the
// split-sum BRDF table (n.v across, roughness down).
@group(3) @binding(2) var env_tex: texture_2d<f32>;
@group(3) @binding(3) var env_smp: sampler;
@group(3) @binding(4) var brdf_lut: texture_2d<f32>;

struct Draw {
    model: mat4x4<f32>,
    // Inverse-transpose of the model matrix (upper 3x3 used).
    normal: mat4x4<f32>,
    // x: 1 when skinned, y: index of the skin's first joint matrix,
    // z: the draw's index (its debug colour), w: its material.
    skin: vec4<u32>,
};
@group(1) @binding(0) var<uniform> d: Draw;
// Joint matrices of every skin for the current pose (joint world * inverse bind).
@group(1) @binding(1) var<storage, read> joints: array<mat4x4<f32>>;
// Per draw: 1 when highlighted (while g.debug.x is 1).
@group(1) @binding(2) var<storage, read> highlighted: array<u32>;

struct Material {
    base_color: vec4<f32>,
    // rgb emissive, w alpha cutoff.
    emissive: vec4<f32>,
    // metallic, roughness, normal scale, occlusion strength.
    params: vec4<f32>,
    // x alpha mode (0 opaque, 1 mask, 2 blend), y unlit.
    flags: vec4<u32>,
    // UV set for base colour, metallic-roughness, normal, occlusion.
    uv_sets: vec4<u32>,
    // x: UV set for emissive.
    uv_sets2: vec4<u32>,
    // KHR_texture_transform rows for base colour, metallic-roughness, emissive.
    base_tf0: vec4<f32>,
    base_tf1: vec4<f32>,
    mr_tf0: vec4<f32>,
    mr_tf1: vec4<f32>,
    em_tf0: vec4<f32>,
    em_tf1: vec4<f32>,
    // rgb: dielectric reflectance at normal incidence (KHR_materials_ior /
    // specular / pbrSpecularGlossiness; 0.04 by default).
    specular_f0: vec4<f32>,
};
@group(2) @binding(0) var<uniform> m: Material;
@group(2) @binding(1) var base_tex: texture_2d<f32>;
@group(2) @binding(2) var mr_tex: texture_2d<f32>;
@group(2) @binding(3) var normal_tex: texture_2d<f32>;
@group(2) @binding(4) var occlusion_tex: texture_2d<f32>;
@group(2) @binding(5) var emissive_tex: texture_2d<f32>;
@group(2) @binding(6) var base_smp: sampler;
@group(2) @binding(7) var mr_smp: sampler;
@group(2) @binding(8) var normal_smp: sampler;
@group(2) @binding(9) var occlusion_smp: sampler;
@group(2) @binding(10) var emissive_smp: sampler;

struct VsIn {
    @location(0) position: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) tangent: vec4<f32>,
    @location(3) uv0: vec2<f32>,
    @location(4) uv1: vec2<f32>,
    @location(5) color: vec4<f32>,
    @location(6) weights: vec4<f32>,
    @location(7) joint_ids: vec4<u32>,
};

struct VsOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) world: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) tangent: vec4<f32>,
    @location(3) uv0: vec2<f32>,
    @location(4) uv1: vec2<f32>,
    @location(5) color: vec4<f32>,
};

@vertex
fn vs_main(v: VsIn) -> VsOut {
    return transform(v, g.view_proj);
}

// The shadow pass: the same geometry seen from the key light.
// The wireframe as a line list of triangle edges, where the GPU cannot
// draw triangles as outlines (WebGPU). Lines take no depth bias, so each
// vertex is pulled a little towards the eye to stay in front of its own
// surface.
@vertex
fn vs_wire_lines(v: VsIn) -> VsOut {
    var o = transform(v, g.view_proj);
    let pulled = mix(o.world, g.eye.xyz, 0.002);
    o.clip = g.view_proj * vec4<f32>(pulled, 1.0);
    return o;
}

@vertex
fn vs_shadow(v: VsIn) -> VsOut {
    return transform(v, g.light_view_proj);
}

fn transform(v: VsIn, view_proj: mat4x4<f32>) -> VsOut {
    var o: VsOut;
    // Linear blend skinning: the skin matrix replaces the model matrix
    // (glTF ignores a skinned mesh's node transform).
    var model = d.model;
    var normal_m = d.normal;
    if (d.skin.x == 1u) {
        let total = dot(v.weights, vec4<f32>(1.0));
        let w = select(vec4<f32>(1.0, 0.0, 0.0, 0.0), v.weights / total, total > 0.0);
        let base = d.skin.y;
        model = joints[base + v.joint_ids.x] * w.x + joints[base + v.joint_ids.y] * w.y
            + joints[base + v.joint_ids.z] * w.z + joints[base + v.joint_ids.w] * w.w;
        // Joints are rigid or uniformly scaled in practice; the model
        // matrix itself is a good enough normal matrix.
        normal_m = model;
    }
    let world = model * vec4<f32>(v.position, 1.0);
    o.clip = view_proj * world;
    o.world = world.xyz;
    o.normal = (normal_m * vec4<f32>(v.normal, 0.0)).xyz;
    o.tangent = vec4<f32>((model * vec4<f32>(v.tangent.xyz, 0.0)).xyz, v.tangent.w);
    o.uv0 = v.uv0;
    o.uv1 = v.uv1;
    o.color = v.color;
    return o;
}

fn pick_uv(uv_set: u32, v: VsOut) -> vec2<f32> {
    return select(v.uv0, v.uv1, uv_set == 1u);
}

fn transform_uv(uv: vec2<f32>, r0: vec4<f32>, r1: vec4<f32>) -> vec2<f32> {
    let h = vec3<f32>(uv, 1.0);
    return vec2<f32>(dot(r0.xyz, h), dot(r1.xyz, h));
}

const PI: f32 = 3.14159265;

fn d_ggx(n_h: f32, a: f32) -> f32 {
    let a2 = a * a;
    let f = n_h * n_h * (a2 - 1.0) + 1.0;
    return a2 / (PI * f * f);
}

fn v_smith(n_v: f32, n_l: f32, a: f32) -> f32 {
    let a2 = a * a;
    let gv = n_l * sqrt(n_v * n_v * (1.0 - a2) + a2);
    let gl = n_v * sqrt(n_l * n_l * (1.0 - a2) + a2);
    return 0.5 / max(gv + gl, 1e-5);
}

// Khronos PBR Neutral tone mapper.
fn tonemap(c_in: vec3<f32>) -> vec3<f32> {
    let start = 0.8 - 0.04;
    let desat = 0.15;
    let x = min(c_in.r, min(c_in.g, c_in.b));
    let offset = select(0.04, x - 6.25 * x * x, x < 0.08);
    var c = c_in - offset;
    let peak = max(c.r, max(c.g, c.b));
    if (peak < start) {
        return c;
    }
    let d2 = 1.0 - start;
    let new_peak = 1.0 - d2 * d2 / (peak + d2 - start);
    c = c * (new_peak / peak);
    let gg = 1.0 - 1.0 / (desat * (peak - new_peak) + 1.0);
    return mix(c, vec3<f32>(new_peak), gg);
}

// How much of the key light reaches `world` (0 in shadow, 1 lit), with a
// 3x3 filter over the shadow map. `n` is the surface normal; the point is
// pushed along it a little so surfaces do not shadow themselves.
fn shadow_visibility(world: vec3<f32>, n: vec3<f32>) -> f32 {
    if (g.mode.z == 0u) {
        return 1.0;
    }
    let c = g.light_view_proj * vec4<f32>(world + n * g.shadow.x * 1.5, 1.0);
    let uv = vec2<f32>(c.x * 0.5 + 0.5, 0.5 - c.y * 0.5);
    // Outside the map nothing casts a shadow.
    if (any(uv < vec2<f32>(0.0)) || any(uv > vec2<f32>(1.0))) {
        return 1.0;
    }
    // A point beyond the far plane is behind every caster: clamp it so it
    // is still shadowed where something is in front of it.
    let depth = min(c.z, 1.0);
    let texel = 1.0 / vec2<f32>(textureDimensions(shadow_map));
    var lit = 0.0;
    for (var y = -1; y <= 1; y++) {
        for (var x = -1; x <= 1; x++) {
            let at = uv + vec2<f32>(f32(x), f32(y)) * texel;
            lit += textureSampleCompareLevel(shadow_map, shadow_smp, at, depth);
        }
    }
    return lit / 9.0;
}

struct Shaded {
    color: vec4<f32>,
    discard_it: bool,
};

fn shade(v: VsOut, front: bool) -> Shaded {
    // Sample everything up front: implicit-derivative sampling must stay in
    // uniform control flow.
    let base_s = textureSample(base_tex, base_smp,
        transform_uv(pick_uv(m.uv_sets.x, v), m.base_tf0, m.base_tf1));
    let mr_s = textureSample(mr_tex, mr_smp,
        transform_uv(pick_uv(m.uv_sets.y, v), m.mr_tf0, m.mr_tf1));
    let normal_uv = pick_uv(m.uv_sets.z, v);
    let normal_s = textureSample(normal_tex, normal_smp, normal_uv);
    let occ_s = textureSample(occlusion_tex, occlusion_smp, pick_uv(m.uv_sets.w, v));
    let em_s = textureSample(emissive_tex, emissive_smp,
        transform_uv(pick_uv(m.uv_sets2.x, v), m.em_tf0, m.em_tf1));

    // Tangent frame from screen-space derivatives, for meshes without tangents.
    let dp1 = dpdx(v.world);
    let dp2 = dpdy(v.world);
    let duv1 = dpdx(normal_uv);
    let duv2 = dpdy(normal_uv);

    var out: Shaded;
    out.discard_it = false;

    var base = m.base_color * v.color * base_s;
    let alpha_mode = m.flags.x;
    if (alpha_mode == 0u) {
        base.a = 1.0;
    } else if (alpha_mode == 1u) {
        if (base.a < m.emissive.w) {
            out.discard_it = true;
        }
        base.a = 1.0;
    }

    var n = normalize(v.normal);
    if (!front) {
        n = -n;
    }
    let n_geo = n;
    var t: vec3<f32>;
    var b: vec3<f32>;
    if (v.tangent.w != 0.0) {
        t = normalize(v.tangent.xyz - n * dot(n, v.tangent.xyz));
        b = cross(n, t) * v.tangent.w;
    } else {
        let dp2perp = cross(dp2, n);
        let dp1perp = cross(n, dp1);
        let tt = dp2perp * duv1.x + dp1perp * duv2.x;
        let bb = dp2perp * duv1.y + dp1perp * duv2.y;
        let inv = inverseSqrt(max(max(dot(tt, tt), dot(bb, bb)), 1e-20));
        t = tt * inv;
        b = bb * inv;
    }
    let nm = (normal_s.xyz * 2.0 - 1.0) * vec3<f32>(m.params.z, m.params.z, 1.0);
    let n_mapped = normalize(t * nm.x + b * nm.y + n * nm.z);
    // Fall back to the geometric normal when the tangent frame is degenerate.
    if (all(n_mapped == n_mapped)) {
        n = n_mapped;
    }

    if (g.debug.y == 1u) {
        // Lit from the eye, so every face shows its shape.
        let n_v = abs(dot(n_geo, normalize(g.eye.xyz - v.world)));
        out.color = vec4<f32>(draw_color(d.skin.z) * (0.3 + 0.7 * n_v), base.a);
        return out;
    }
    let mode = g.mode.x;
    if (mode == 1u) {
        out.color = vec4<f32>(base.rgb, base.a);
        return out;
    }
    if (mode == 2u) {
        out.color = vec4<f32>(n * 0.5 + 0.5, base.a);
        return out;
    }
    if (mode == 3u) {
        out.color = vec4<f32>(uv_checker(v.uv0, n_geo, normalize(g.eye.xyz - v.world)), base.a);
        return out;
    }

    let emissive = m.emissive.rgb * em_s.rgb;
    if (m.flags.y == 1u || g.mode.y == 0u) {
        out.color = vec4<f32>(tonemap(base.rgb + emissive), base.a);
        return out;
    }

    let metallic = clamp(m.params.x * mr_s.b, 0.0, 1.0);
    let roughness = clamp(m.params.y * mr_s.g, 0.04, 1.0);
    let a = roughness * roughness;
    let occlusion = mix(1.0, occ_s.r, m.params.w);

    let view = normalize(g.eye.xyz - v.world);
    let n_v = max(dot(n, view), 1e-4);
    let f0 = mix(m.specular_f0.rgb, base.rgb, metallic);
    let diffuse_color = base.rgb * (1.0 - metallic);

    var direct = vec3<f32>(0.0);
    var ambient_scale = 1.0;
    let count = g.mode.w;
    if (count == 0u) {
        let shadow = shadow_visibility(v.world, n_geo);
        direct = brdf(n, view, normalize(g.light_dir.xyz), diffuse_color, f0, a)
            * g.light_color.rgb * PI * shadow;
    } else {
        // The file's lights, in physical units (candela, lux).
        ambient_scale = 0.3;
        for (var i = 0u; i < count; i++) {
            let li = lights[i];
            var l = -li.direction.xyz;
            var strength = 1.0;
            if (li.position.w > 0.5) {
                let to = li.position.xyz - v.world;
                let dist2 = max(dot(to, to), 1e-8);
                let dist = sqrt(dist2);
                l = to / dist;
                strength = 1.0 / dist2;
                let range = li.direction.w;
                if (range > 0.0) {
                    let r = dist / range;
                    let window = clamp(1.0 - r * r * r * r, 0.0, 1.0);
                    strength *= window * window;
                }
                if (li.position.w > 1.5) {
                    let cd = dot(li.direction.xyz, -l);
                    let spot = clamp(cd * li.cone.x + li.cone.y, 0.0, 1.0);
                    strength *= spot * spot;
                }
            }
            direct += brdf(n, view, l, diffuse_color, f0, a) * li.color.rgb * strength;
        }
    }

    let r = reflect(-view, n);
    var ambient: vec3<f32>;
    if (g.env.y > 0.5) {
        // The environment: its diffuse light, and its reflection blurred
        // to the roughness, scaled by the split-sum table.
        let lut = textureSampleLevel(brdf_lut, env_smp,
            clamp(vec2<f32>(n_v, roughness), vec2<f32>(0.02), vec2<f32>(0.98)), 0.0).rg;
        let reflected = textureSampleLevel(env_tex, env_smp, equirect(r),
            roughness * g.env.z).rgb;
        ambient = diffuse_color * sh_light(n) + reflected * (f0 * lut.x + lut.y);
    } else {
        // Hemisphere light for diffuse, and a rough environment stand-in
        // for reflections so metals are not black.
        let hemi = mix(g.ground.rgb, g.sky.rgb, n.y * 0.5 + 0.5);
        let env = mix(g.ground.rgb, g.sky.rgb, r.y * 0.5 + 0.5);
        let f_amb = f0 + (max(vec3<f32>(1.0 - roughness), f0) - f0) * pow(1.0 - n_v, 5.0);
        ambient = diffuse_color * hemi + f_amb * env * (1.2 - 0.6 * roughness);
    }
    ambient *= occlusion * ambient_scale;

    out.color = vec4<f32>(tonemap((direct + ambient + emissive) * g.env.x), base.a);
    return out;
}

struct BgOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) ndc: vec2<f32>,
};

// The environment behind everything: one triangle covering the view.
@vertex
fn vs_background(@builtin(vertex_index) i: u32) -> BgOut {
    let p = vec2<f32>(f32((i << 1u) & 2u), f32(i & 2u)) * 2.0 - 1.0;
    var o: BgOut;
    o.clip = vec4<f32>(p, 1.0, 1.0);
    o.ndc = p;
    return o;
}

@fragment
fn fs_background(v: BgOut) -> @location(0) vec4<f32> {
    let far = g.inv_view_proj * vec4<f32>(v.ndc, 1.0, 1.0);
    let dir = normalize(far.xyz / far.w - g.eye.xyz);
    let c = textureSampleLevel(env_tex, env_smp, equirect(dir), 0.0).rgb;
    return vec4<f32>(tonemap(c * g.env.x), 1.0);
}

// Equirectangular coordinates of a direction (u from -Z through +X, v from
// the top), as `env.rs` lays the image out.
fn equirect(d: vec3<f32>) -> vec2<f32> {
    let u = fract(atan2(d.x, -d.z) / (2.0 * PI));
    let v = acos(clamp(d.y, -1.0, 1.0)) / PI;
    return vec2<f32>(u, v);
}

// The environment's diffuse light on a surface facing `n`.
fn sh_light(n: vec3<f32>) -> vec3<f32> {
    let b = array<f32, 9>(
        0.282095,
        0.488603 * n.y,
        0.488603 * n.z,
        0.488603 * n.x,
        1.092548 * n.x * n.y,
        1.092548 * n.y * n.z,
        0.315392 * (3.0 * n.z * n.z - 1.0),
        1.092548 * n.x * n.z,
        0.546274 * (n.x * n.x - n.y * n.y),
    );
    var c = vec3<f32>(0.0);
    for (var i = 0; i < 9; i++) {
        c += g.sh[i].rgb * b[i];
    }
    return max(c, vec3<f32>(0.0));
}

// Light reflected towards `view` per unit of light arriving from `l`
// (diffuse and GGX specular, times the cosine).
fn brdf(n: vec3<f32>, view: vec3<f32>, l: vec3<f32>, diffuse_color: vec3<f32>, f0: vec3<f32>,
        a: f32) -> vec3<f32> {
    let h = normalize(l + view);
    let n_v = max(dot(n, view), 1e-4);
    let n_l = max(dot(n, l), 0.0);
    let n_h = max(dot(n, h), 0.0);
    let v_h = max(dot(view, h), 0.0);
    let fresnel = f0 + (1.0 - f0) * pow(1.0 - v_h, 5.0);
    let spec = fresnel * d_ggx(n_h, a) * v_smith(n_v, n_l, a);
    return ((1.0 - fresnel) * diffuse_color / PI + spec) * n_l;
}

// The UV checker: 8 × 8 squares per UV unit, tinted red across U and green
// across V within each unit (so flips and seams show), lit from the eye.
fn uv_checker(uv: vec2<f32>, n: vec3<f32>, view: vec3<f32>) -> vec3<f32> {
    let cell = vec2<i32>(floor(uv * 8.0));
    let dark = ((cell.x + cell.y) & 1) == 1;
    let f = fract(uv);
    let tint = vec3<f32>(0.25 + 0.75 * f.x, 0.25 + 0.75 * f.y, 0.55);
    let square = select(tint, tint * 0.22, dark);
    let lit = 0.35 + 0.65 * abs(dot(n, view));
    return pow(square, vec3<f32>(2.2)) * lit;
}

// A draw call's debug colour: hues a golden-ratio step apart, so draws
// next to each other differ, and the same draw keeps its colour.
fn draw_color(i: u32) -> vec3<f32> {
    let h = fract(f32(i) * 0.618034 + 0.1);
    let s = select(0.7, 0.45, (i / 7u) % 2u == 1u);
    let rgb = clamp(abs(fract(h + vec3<f32>(0.0, 2.0 / 3.0, 1.0 / 3.0)) * 6.0 - 3.0) - 1.0,
        vec3<f32>(0.0), vec3<f32>(1.0));
    let srgb = mix(vec3<f32>(1.0), rgb, s) * 0.95;
    return pow(srgb, vec3<f32>(2.2));
}

// The material highlight's colour (linear).
const HIGHLIGHT: vec3<f32> = vec3<f32>(1.0, 0.42, 0.05);

@fragment
fn fs_main(v: VsOut, @builtin(front_facing) front: bool) -> @location(0) vec4<f32> {
    let s = shade(v, front);
    if (s.discard_it) {
        discard;
    }
    var c = s.color;
    // Highlight: the flagged draws tinted, everything else greyed out.
    if (g.debug.x != 0u) {
        if (highlighted[d.skin.z] != 0u) {
            c = vec4<f32>(mix(c.rgb, HIGHLIGHT, 0.45), c.a);
        } else {
            let grey = dot(c.rgb, vec3<f32>(0.2126, 0.7152, 0.0722));
            c = vec4<f32>(vec3<f32>(grey * 0.35 + 0.01), c.a * 0.6);
        }
    }
    return c;
}

// The highlighted draws where other parts hide them.
@fragment
fn fs_xray() -> @location(0) vec4<f32> {
    return vec4<f32>(HIGHLIGHT, 0.28);
}

@fragment
fn fs_wire() -> @location(0) vec4<f32> {
    return vec4<f32>(0.02, 0.02, 0.02, 1.0);
}

// Shadow pass for alpha-masked and blended materials: cut-out parts cast
// no shadow. (Opaque materials use a depth-only pipeline.)
@fragment
fn fs_shadow(v: VsOut) {
    let base_s = textureSample(base_tex, base_smp,
        transform_uv(pick_uv(m.uv_sets.x, v), m.base_tf0, m.base_tf1));
    let alpha = m.base_color.a * v.color.a * base_s.a;
    let cutoff = select(0.5, m.emissive.w, m.flags.x == 1u);
    if (alpha < cutoff) {
        discard;
    }
}

// ---- Ground grid ---------------------------------------------------------

struct GridOut {
    @builtin(position) clip: vec4<f32>,
    // World x/z, and offset from the grid centre.
    @location(0) pos: vec2<f32>,
    @location(1) local: vec2<f32>,
};

@vertex
fn vs_grid(@builtin(vertex_index) i: u32) -> GridOut {
    var corners = array<vec2<f32>, 6>(
        vec2<f32>(-1.0, -1.0), vec2<f32>(1.0, -1.0), vec2<f32>(1.0, 1.0),
        vec2<f32>(-1.0, -1.0), vec2<f32>(1.0, 1.0), vec2<f32>(-1.0, 1.0),
    );
    let local = corners[i] * g.grid.z;
    let p = local + g.grid_center.xy;
    var o: GridOut;
    o.clip = g.view_proj * vec4<f32>(p.x, g.grid.x, p.y, 1.0);
    o.pos = p;
    o.local = local;
    return o;
}

@fragment
fn fs_grid(v: GridOut) -> @location(0) vec4<f32> {
    let cell = v.pos / g.grid.y;
    let fw = fwidth(cell);
    let lines = abs(fract(cell - 0.5) - 0.5) / max(fw, vec2<f32>(1e-6));
    let minor = 1.0 - min(min(lines.x, lines.y), 1.0);
    let major_cell = cell / 10.0;
    let mfw = fwidth(major_cell);
    let mlines = abs(fract(major_cell - 0.5) - 0.5) / max(mfw, vec2<f32>(1e-6));
    let major = 1.0 - min(min(mlines.x, mlines.y), 1.0);
    let fade = 1.0 - smoothstep(0.4, 1.0, length(v.local) / g.grid.z);
    let a = max(minor * 0.12, major * 0.3) * fade * g.grid_color.a;
    if (a <= 0.001) {
        discard;
    }
    return vec4<f32>(g.grid_color.rgb, a);
}

// The model's shadow on the ground plane (the grid's quad): transparent
// where lit, darker where shadowed. Drawn whether or not the grid is.
@fragment
fn fs_ground(v: GridOut) -> @location(0) vec4<f32> {
    let world = vec3<f32>(v.pos.x, g.grid.x, v.pos.y);
    let lit = shadow_visibility(world, vec3<f32>(0.0, 1.0, 0.0));
    let fade = 1.0 - smoothstep(0.4, 1.0, length(v.local) / g.grid.z);
    let a = (1.0 - lit) * g.shadow.y * fade;
    if (a <= 0.001) {
        discard;
    }
    return vec4<f32>(0.0, 0.0, 0.0, a);
}
