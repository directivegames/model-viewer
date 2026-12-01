"""Writes the Gaussian splat and PLY test models in this folder.

    python make_splats.py

Standard library only. The files are committed; run this again only to
change them.

The splat files hold the same model, a mushroom made of 2,400 flat splats
lying on its surfaces: a red cap with white spots on a cream stem, about
1.6 units tall, standing on y = 0 (Y up once loaded). The view-dependent
colour (spherical harmonics, degree 1) makes it brighter seen from +X
than from -X. The four formats must load and look the same:

- splat/Mushroom.ply: Gaussian splatting's binary PLY (stored Y down,
  Z forward, as training writes it; with SH degree 1).
- splat/Mushroom.splat: antimatter15's .splat (Y down; no SH).
- splat/Mushroom.spz: Niantic's .spz version 3 (gzip; SH degree 1; stored
  Y down like the others, as World Labs and Spark write it, although the
  SPZ specification says Y up).
- splat/Mushroom.compressed.ply: SuperSplat's compressed PLY (chunks of
  256 splats with their bounds, 32-bit packed values; Y down; SH degree 1).

And two plain PLY files:

- ply/Mesh.ply: a binary mesh, a cube of six quads with a colour per
  corner (bounds -1..1).
- ply/Points.ply: an ASCII point cloud: 2,000 coloured points on a unit
  sphere around (0, 1, 0).
"""

import gzip
import math
import struct
from pathlib import Path

HERE = Path(__file__).resolve().parent
SH_C0 = 0.28209479177387814
# The SH coefficient of the x basis function (-C1 * x), per channel: the
# colour changes by -0.15 times the view direction's x, so it is brighter
# seen from +X (looking towards -X).
SH_X = 0.3


def normalize(v):
    n = math.sqrt(sum(c * c for c in v))
    return [c / n for c in v]


def cross(a, b):
    return [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]


def quat_from_basis(x, y, z):
    """Quaternion (x, y, z, w) of the rotation whose columns are x, y, z."""
    m00, m01, m02 = x[0], y[0], z[0]
    m10, m11, m12 = x[1], y[1], z[1]
    m20, m21, m22 = x[2], y[2], z[2]
    t = m00 + m11 + m22
    if t > 0:
        s = math.sqrt(t + 1.0) * 2
        return [(m21 - m12) / s, (m02 - m20) / s, (m10 - m01) / s, 0.25 * s]
    if m00 > m11 and m00 > m22:
        s = math.sqrt(1.0 + m00 - m11 - m22) * 2
        return [0.25 * s, (m01 + m10) / s, (m02 + m20) / s, (m21 - m12) / s]
    if m11 > m22:
        s = math.sqrt(1.0 + m11 - m00 - m22) * 2
        return [(m01 + m10) / s, 0.25 * s, (m12 + m21) / s, (m02 - m20) / s]
    s = math.sqrt(1.0 + m22 - m00 - m11) * 2
    return [(m02 + m20) / s, (m12 + m21) / s, 0.25 * s, (m10 - m01) / s]


def surface_splat(p, n, color, size):
    """A flat splat at p facing n: (position, quaternion xyzw, scales, rgba)."""
    n = normalize(n)
    t = normalize(cross(n, [0.0, 1.0, 0.0] if abs(n[1]) < 0.9 else [1.0, 0.0, 0.0]))
    b = cross(n, t)
    return (p, quat_from_basis(t, b, n), [size, size, size * 0.15], color)


def mushroom():
    """Splats in Y-up coordinates."""
    out = []
    golden = math.pi * (3 - math.sqrt(5))
    # Cap: the upper half of an ellipsoid, radius 1, height 0.7, at y 0.9.
    count = 1600
    for i in range(count):
        y = i / (count - 1)
        r = math.sqrt(1 - y * y)
        a = i * golden
        d = [r * math.cos(a), y, r * math.sin(a)]
        p = [d[0], 0.9 + 0.7 * d[1], d[2]]
        n = [d[0], d[1] / 0.7, d[2]]
        spot = (math.sin(a * 3) * math.sin(y * 9) > 0.55)
        color = [0.95, 0.92, 0.85, 0.95] if spot else [0.80, 0.10, 0.08, 0.95]
        out.append(surface_splat(p, n, color, 0.05))
    # Underside of the cap: a flat ring.
    for i in range(300):
        r = 0.3 + 0.7 * math.sqrt((i + 0.5) / 300)
        a = i * golden
        out.append(surface_splat([r * math.cos(a), 0.9, r * math.sin(a)], [0, -1, 0],
                                 [0.75, 0.68, 0.55, 0.95], 0.06))
    # Stem: a cylinder, radius 0.3, from y 0 to 0.9.
    for i in range(500):
        a = i * golden
        y = 0.9 * (i + 0.5) / 500
        p = [0.3 * math.cos(a), y, 0.3 * math.sin(a)]
        out.append(surface_splat(p, [math.cos(a), 0, math.sin(a)], [0.92, 0.88, 0.76, 0.95], 0.04))
    return out


def logit(x):
    return math.log(x / (1 - x))


def y_down(p):
    """Gaussian splatting's convention (a half turn about X), for positions
    and quaternions (xyzw)."""
    return [p[0], -p[1], -p[2]]


def write_ply(splats, path):
    props = ["x", "y", "z", "nx", "ny", "nz", "f_dc_0", "f_dc_1", "f_dc_2"]
    props += [f"f_rest_{i}" for i in range(9)]
    props += ["opacity", "scale_0", "scale_1", "scale_2", "rot_0", "rot_1", "rot_2", "rot_3"]
    header = "ply\nformat binary_little_endian 1.0\n"
    header += f"element vertex {len(splats)}\n"
    header += "".join(f"property float {p}\n" for p in props)
    header += "end_header\n"
    out = bytearray(header.encode())
    for p, q, s, c in splats:
        p = y_down(p)
        qx, qy, qz, qw = q
        q = [qx, -qy, -qz, qw]
        dc = [(c[i] - 0.5) / SH_C0 for i in range(3)]
        # f_rest: all red coefficients, then green, then blue. Degree 1:
        # basis order y, z, x. The x one keeps its sign in Y-down.
        rest = []
        for _ in range(3):
            rest += [0.0, 0.0, SH_X]
        values = p + [0, 0, 0] + dc + rest + [logit(c[3])]
        values += [math.log(v) for v in s] + [q[3], q[0], q[1], q[2]]
        out += struct.pack(f"<{len(values)}f", *values)
    path.write_bytes(out)


def write_splat(splats, path):
    out = bytearray()
    for p, q, s, c in splats:
        p = y_down(p)
        qx, qy, qz, qw = q
        q = [qw, qx, -qy, -qz]
        out += struct.pack("<6f", *p, *s)
        out += bytes(round(min(max(v, 0), 1) * 255) for v in c)
        out += bytes(min(max(round(v * 128 + 128), 0), 255) for v in q)
    path.write_bytes(out)


def write_spz(splats, path):
    n = len(splats)
    raw = bytearray(struct.pack("<IIIBBBB", 0x5053474E, 3, n, 1, 12, 0, 0))
    for p, _, _, _ in splats:
        for v in y_down(p):
            raw += struct.pack("<i", round(v * 4096))[:3]
    for _, _, _, c in splats:
        raw.append(round(c[3] * 255))
    for _, _, _, c in splats:
        for v in c[:3]:
            dc = (v - 0.5) / SH_C0
            raw.append(min(max(round(dc * 0.15 * 255 + 127.5), 0), 255))
    for _, _, s, _ in splats:
        for v in s:
            raw.append(min(max(round((math.log(v) + 10) * 16), 0), 255))
    for _, q, _, _ in splats:
        q = [q[0], -q[1], -q[2], q[3]]
        # Smallest three: the largest component's index in the top bits.
        if q[3] < 0:
            q = [-v for v in q]
        largest = max(range(4), key=lambda i: abs(q[i]))
        if q[largest] < 0:
            q = [-v for v in q]
        bits = largest
        for i in range(4):
            if i == largest:
                continue
            mag = round(511 * abs(q[i]) / math.sqrt(0.5))
            bits = (bits << 10) | ((1 << 9) if q[i] < 0 else 0) | min(mag, 511)
        raw += struct.pack("<I", bits)
    for _ in splats:
        # Coefficient by coefficient, RGB interleaved: y, z, x.
        for coefficient in (0.0, 0.0, SH_X):
            raw += bytes([min(max(round(coefficient * 128 + 128), 0), 255)] * 3)
    path.write_bytes(gzip.compress(bytes(raw), mtime=0))


def write_compressed_ply(splats, path):
    n = len(splats)
    chunks = [splats[i:i + 256] for i in range(0, n, 256)]
    names = ["min_x", "min_y", "min_z", "max_x", "max_y", "max_z",
             "min_scale_x", "min_scale_y", "min_scale_z", "max_scale_x", "max_scale_y", "max_scale_z",
             "min_r", "min_g", "min_b", "max_r", "max_g", "max_b"]
    header = "ply\nformat binary_little_endian 1.0\n"
    header += f"element chunk {len(chunks)}\n" + "".join(f"property float {x}\n" for x in names)
    header += f"element vertex {n}\n" + "".join(
        f"property uint packed_{x}\n" for x in ("position", "rotation", "scale", "color"))
    header += f"element sh {n}\n" + "".join(f"property uchar f_rest_{i}\n" for i in range(9))
    header += "end_header\n"
    out = bytearray(header.encode())
    rows = bytearray()

    def unorm(v, lo, hi, bits):
        t = 0.0 if hi <= lo else (v - lo) / (hi - lo)
        return min(max(round(t * ((1 << bits) - 1)), 0), (1 << bits) - 1)

    def pack_11_10_11(v, lo, hi):
        return ((unorm(v[0], lo[0], hi[0], 11) << 21) | (unorm(v[1], lo[1], hi[1], 10) << 11)
                | unorm(v[2], lo[2], hi[2], 11))

    for chunk in chunks:
        pos = [y_down(p) for p, _, _, _ in chunk]
        logs = [[math.log(v) for v in s] for _, _, s, _ in chunk]
        cols = [c for _, _, _, c in chunk]
        lo = [min(p[i] for p in pos) for i in range(3)]
        hi = [max(p[i] for p in pos) for i in range(3)]
        slo = [min(s[i] for s in logs) for i in range(3)]
        shi = [max(s[i] for s in logs) for i in range(3)]
        clo = [min(c[i] for c in cols) for i in range(3)]
        chi = [max(c[i] for c in cols) for i in range(3)]
        out += struct.pack("<18f", *lo, *hi, *slo, *shi, *clo, *chi)
        for p, (_, q, _, c), s in zip(pos, chunk, logs):
            qx, qy, qz, qw = q
            # w, x, y, z (rot_0..rot_3), Y down; the largest left out.
            comps = [qw, qx, -qy, -qz]
            largest = max(range(4), key=lambda i: abs(comps[i]))
            if comps[largest] < 0:
                comps = [-v for v in comps]
            rest = [comps[i] for i in range(4) if i != largest]
            r = largest << 30
            for k, v in enumerate(rest):
                r |= unorm(v / math.sqrt(2) + 0.5, 0, 1, 10) << (20 - 10 * k)
            color = ((unorm(c[0], clo[0], chi[0], 8) << 24) | (unorm(c[1], clo[1], chi[1], 8) << 16)
                     | (unorm(c[2], clo[2], chi[2], 8) << 8) | unorm(c[3], 0, 1, 8))
            rows += struct.pack("<4I", pack_11_10_11(p, lo, hi), r, pack_11_10_11(s, slo, shi), color)
    out += rows
    # f_rest: all red coefficients, then green, then blue (y, z, x each).
    sh = bytes(min(max(round((v + 4) * 255 / 8), 0), 255) for v in [0.0, 0.0, SH_X] * 3)
    out += sh * n
    path.write_bytes(out)


def write_mesh(path):
    corners = [(x, y, z) for x in (-1, 1) for y in (-1, 1) for z in (-1, 1)]
    colors = [(round(255 * (x + 1) / 2), round(255 * (y + 1) / 2), round(255 * (z + 1) / 2))
              for x, y, z in corners]
    # Quads wound counter-clockwise seen from outside.
    faces = [(0, 1, 3, 2), (4, 6, 7, 5), (0, 4, 5, 1), (2, 3, 7, 6), (0, 2, 6, 4), (1, 5, 7, 3)]
    header = ("ply\nformat binary_little_endian 1.0\ncomment written by make_splats.py\n"
              "element vertex 8\nproperty float x\nproperty float y\nproperty float z\n"
              "property uchar red\nproperty uchar green\nproperty uchar blue\n"
              "element face 6\nproperty list uchar int vertex_indices\nend_header\n")
    out = bytearray(header.encode())
    for p, c in zip(corners, colors):
        out += struct.pack("<3f3B", *p, *c)
    for f in faces:
        out += struct.pack("<B4i", 4, *f)
    path.write_bytes(out)


def write_points(path):
    n = 2000
    golden = math.pi * (3 - math.sqrt(5))
    lines = ["ply", "format ascii 1.0", f"element vertex {n}", "property float x",
             "property float y", "property float z", "property uchar red",
             "property uchar green", "property uchar blue", "end_header"]
    for i in range(n):
        y = 1 - 2 * (i + 0.5) / n
        r = math.sqrt(1 - y * y)
        a = i * golden
        x, z = r * math.cos(a), r * math.sin(a)
        c = [round(255 * (v + 1) / 2) for v in (x, y, z)]
        lines.append(f"{x:.5f} {y + 1:.5f} {z:.5f} {c[0]} {c[1]} {c[2]}")
    path.write_text("\n".join(lines) + "\n", newline="\n")


def main():
    splats = mushroom()
    (HERE / "splat").mkdir(exist_ok=True)
    (HERE / "ply").mkdir(exist_ok=True)
    write_ply(splats, HERE / "splat" / "Mushroom.ply")
    write_splat(splats, HERE / "splat" / "Mushroom.splat")
    write_spz(splats, HERE / "splat" / "Mushroom.spz")
    write_compressed_ply(splats, HERE / "splat" / "Mushroom.compressed.ply")
    write_mesh(HERE / "ply" / "Mesh.ply")
    write_points(HERE / "ply" / "Points.ply")


if __name__ == "__main__":
    main()
