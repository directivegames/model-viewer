// Gaussian splats: each one a screen-aligned quad around the ellipse its 3D
// Gaussian projects to (the 2D covariance, as in Gaussian splatting),
// drawn back to front (`order`, sorted on the CPU) with premultiplied
// alpha blending. Outputs linear colour to an sRGB target.

struct Uniforms {
    view: mat4x4<f32>,
    proj: mat4x4<f32>,
    eye: vec4<f32>,
    // xy: the view's size in pixels.
    viewport: vec4<f32>,
    // x: 32-bit words of view-dependent colour per splat, y: its
    // coefficients per channel (0, 3, 8 or 15), z: 1 = anti-aliased
    // (opacity compensated for the screen-space filter).
    params: vec4<u32>,
    // x: the view-dependent colour's scale (byte / 127 * x), y: exposure
    // factor.
    factors: vec4<f32>,
};

// Centre, covariance (xx, xy, xz, yy, yz, zz) and colour (RGBA as four
// 16-bit fractions: display RGB before the view-dependent part, as
// x * 4 - 1.5, and opacity).
struct Splat {
    px: f32, py: f32, pz: f32,
    c0: f32, c1: f32, c2: f32, c3: f32, c4: f32, c5: f32,
    rg: u32, ba: u32,
};

@group(0) @binding(0) var<uniform> u: Uniforms;
@group(0) @binding(1) var<storage, read> splats: array<Splat>;
// Splat indices, farthest first.
@group(0) @binding(2) var<storage, read> order: array<u32>;
// View-dependent colour: signed bytes, coefficient by coefficient (RGB).
@group(0) @binding(3) var<storage, read> sh: array<u32>;

struct VsOut {
    @builtin(position) clip: vec4<f32>,
    // Position in the quad: 1 is the Gaussian's sqrt(2) standard deviations.
    @location(0) offset: vec2<f32>,
    @location(1) color: vec4<f32>,
};

fn sh_value(base: u32, index: u32) -> f32 {
    let word = sh[base + index / 4u];
    return unpack4x8snorm(word)[index % 4u];
}

// The view-dependent part of the colour along unit direction `d`.
fn sh_color(splat: u32, d: vec3<f32>) -> vec3<f32> {
    let k = u.params.y;
    if (k == 0u) {
        return vec3<f32>(0.0);
    }
    let base = splat * u.params.x;
    var basis: array<f32, 15>;
    let x = d.x;
    let y = d.y;
    let z = d.z;
    let xx = x * x;
    let yy = y * y;
    let zz = z * z;
    basis[0] = -0.48860252 * y;
    basis[1] = 0.48860252 * z;
    basis[2] = -0.48860252 * x;
    basis[3] = 1.0925484 * x * y;
    basis[4] = -1.0925484 * y * z;
    basis[5] = 0.31539157 * (2.0 * zz - xx - yy);
    basis[6] = -1.0925484 * x * z;
    basis[7] = 0.5462742 * (xx - yy);
    basis[8] = -0.5900436 * y * (3.0 * xx - yy);
    basis[9] = 2.8906114 * x * y * z;
    basis[10] = -0.4570458 * y * (4.0 * zz - xx - yy);
    basis[11] = 0.37317634 * z * (2.0 * zz - 3.0 * xx - 3.0 * yy);
    basis[12] = -0.4570458 * x * (4.0 * zz - xx - yy);
    basis[13] = 1.4453057 * z * (xx - yy);
    basis[14] = -0.5900436 * x * (xx - 3.0 * yy);
    var c = vec3<f32>(0.0);
    for (var j = 0u; j < k; j++) {
        let v = vec3<f32>(
            sh_value(base, j * 3u),
            sh_value(base, j * 3u + 1u),
            sh_value(base, j * 3u + 2u),
        );
        c += v * basis[j];
    }
    return c * u.factors.x;
}

fn srgb_to_linear(c: vec3<f32>) -> vec3<f32> {
    let lo = c / 12.92;
    let hi = pow((c + 0.055) / 1.055, vec3<f32>(2.4));
    return select(hi, lo, c <= vec3<f32>(0.04045));
}

// Row `r` (xyz) of a matrix.
fn row(m: mat4x4<f32>, r: u32) -> vec3<f32> {
    return vec3<f32>(m[0][r], m[1][r], m[2][r]);
}

@vertex
fn vs_splat(@builtin(vertex_index) vi: u32, @builtin(instance_index) ii: u32) -> VsOut {
    var out: VsOut;
    // Culled: outside the clip volume.
    out.clip = vec4<f32>(0.0, 0.0, 2.0, 1.0);
    out.offset = vec2<f32>(0.0);
    out.color = vec4<f32>(0.0);

    let index = order[ii];
    let s = splats[index];
    let p = vec3<f32>(s.px, s.py, s.pz);
    let v = u.view * vec4<f32>(p, 1.0);
    let clip = u.proj * v;
    if (clip.w <= 0.0 || clip.z < 0.0 || clip.z > clip.w) {
        return out;
    }
    let ndc = clip.xy / clip.w;
    if (any(abs(ndc) > vec2<f32>(1.3))) {
        return out;
    }

    // The projection's derivative at the centre (perspective or
    // orthographic), in pixels per view-space unit.
    let half = u.viewport.xy * 0.5;
    let w = clip.w;
    let p3 = row(u.proj, 3u);
    let j0 = (row(u.proj, 0u) * w - clip.x * p3) / (w * w) * half.x;
    let j1 = (row(u.proj, 1u) * w - clip.y * p3) / (w * w) * half.y;
    // Columns of the 2x3 Jacobian (third row zero).
    let jac = mat3x3<f32>(
        vec3<f32>(j0.x, j1.x, 0.0),
        vec3<f32>(j0.y, j1.y, 0.0),
        vec3<f32>(j0.z, j1.z, 0.0),
    );
    let rot = mat3x3<f32>(u.view[0].xyz, u.view[1].xyz, u.view[2].xyz);
    let cov3 = mat3x3<f32>(
        vec3<f32>(s.c0, s.c1, s.c2),
        vec3<f32>(s.c1, s.c3, s.c4),
        vec3<f32>(s.c2, s.c4, s.c5),
    );
    let t = jac * rot;
    let cov2 = t * cov3 * transpose(t);
    // A low-pass filter: every splat covers at least about a pixel.
    let a = cov2[0][0] + 0.3;
    let b = cov2[1][0];
    let c = cov2[1][1] + 0.3;
    var opacity_scale = 1.0;
    if (u.params.z == 1u) {
        let det0 = max(cov2[0][0] * cov2[1][1] - b * b, 0.0);
        opacity_scale = sqrt(det0 / max(a * c - b * b, 1e-12));
    }

    // The ellipse's axes.
    let mid = 0.5 * (a + c);
    let radius = length(vec2<f32>(0.5 * (a - c), b));
    let l1 = mid + radius;
    let l2 = mid - radius;
    if (l2 <= 0.0) {
        return out;
    }
    var axis = vec2<f32>(1.0, 0.0);
    if (abs(b) > 1e-9) {
        axis = normalize(vec2<f32>(b, l1 - a));
    } else if (c > a) {
        axis = vec2<f32>(0.0, 1.0);
    }
    let major = min(sqrt(2.0 * l1), 2048.0) * axis;
    let minor = min(sqrt(2.0 * l2), 2048.0) * vec2<f32>(axis.y, -axis.x);

    // Corners at 2 units: a cut-off at 2.8 standard deviations.
    let corner = vec2<f32>(f32(vi & 1u), f32(vi >> 1u)) * 4.0 - 2.0;
    let pixels = corner.x * major + corner.y * minor;
    out.clip = vec4<f32>(clip.xy + pixels / half * w, clip.z, w);
    out.offset = corner;

    let rg = unpack2x16unorm(s.rg) * 4.0 - 1.5;
    let ba = unpack2x16unorm(s.ba);
    let base = vec4<f32>(rg, ba.x * 4.0 - 1.5, ba.y);
    let dir = normalize(p - u.eye.xyz);
    let display = clamp(base.rgb + sh_color(index, dir), vec3<f32>(0.0), vec3<f32>(1.0));
    out.color = vec4<f32>(
        srgb_to_linear(display) * u.factors.y,
        min(base.a * opacity_scale, 0.99),
    );
    return out;
}

@fragment
fn fs_splat(v: VsOut) -> @location(0) vec4<f32> {
    let r2 = dot(v.offset, v.offset);
    if (r2 > 4.0) {
        discard;
    }
    let alpha = v.color.a * exp(-r2);
    if (alpha < 1.0 / 255.0) {
        discard;
    }
    return vec4<f32>(v.color.rgb * alpha, alpha);
}
