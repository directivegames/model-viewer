"""Writes the MagicaVoxel test models in this folder.

    python make_vox.py

Standard library only. The files are committed; run this again only to
change them.

- vox/Voxels.vox: a scene graph like MagicaVoxel's (format 200). A 4 x 4 x 2
  model: a one-voxel slab of diffuse red, with a metal, an emissive and a
  glass voxel on top. A 1 x 1 x 3 pillar placed twice (one turned a
  quarter turn about Z), both 4 voxels from the centre. Also a hidden node
  and a node on a hidden layer, which must not show. Expected bounds, in
  glTF's Y-up metres: (-4, 0, -2) to (4, 4, 2).
- vox/Legacy.vox: an old file (format 150): one 2 x 2 x 2 model of palette
  colour 2, no scene graph and no palette chunk (MagicaVoxel's default
  palette applies). Bounds (-1, -1, -1) to (1, 1, 1).
"""

import struct
from pathlib import Path

HERE = Path(__file__).resolve().parent


def chunk(kind, content=b"", children=b""):
    return kind + struct.pack("<II", len(content), len(children)) + content + children


def string(s):
    b = s.encode()
    return struct.pack("<I", len(b)) + b


def dict_(d):
    out = struct.pack("<I", len(d))
    for k, v in d.items():
        out += string(k) + string(v)
    return out


def model(size, voxels):
    """SIZE and XYZI chunks: voxels are (x, y, z, palette index)."""
    xyzi = struct.pack("<I", len(voxels)) + b"".join(bytes(v) for v in voxels)
    return chunk(b"SIZE", struct.pack("<III", *size)) + chunk(b"XYZI", xyzi)


def transform(node, child, frame, layer=0, attrs=None):
    content = struct.pack("<i", node) + dict_(attrs or {})
    content += struct.pack("<iiiI", child, -1, layer, 1) + dict_(frame)
    return chunk(b"nTRN", content)


def group(node, children):
    content = struct.pack("<i", node) + dict_({}) + struct.pack("<I", len(children))
    content += b"".join(struct.pack("<i", c) for c in children)
    return chunk(b"nGRP", content)


def shape(node, model_id):
    content = struct.pack("<i", node) + dict_({}) + struct.pack("<I", 1)
    content += struct.pack("<i", model_id) + dict_({})
    return chunk(b"nSHP", content)


def material(index, props):
    return chunk(b"MATL", struct.pack("<i", index) + dict_(props))


def vox(version, children):
    return b"VOX " + struct.pack("<I", version) + chunk(b"MAIN", b"", children)


def voxels_file():
    red, metal, emit, glass, grey = 1, 2, 3, 4, 5
    slab = [(x, y, 0, red) for x in range(4) for y in range(4)]
    slab += [(0, 0, 1, metal), (3, 3, 1, emit), (1, 2, 1, glass)]
    pillar = [(0, 0, z, grey) for z in range(3)]

    palette = [(0, 0, 0, 0)] * 256
    colours = {
        red: (200, 40, 40, 255),
        metal: (180, 180, 190, 255),
        emit: (255, 200, 60, 255),
        glass: (120, 200, 255, 255),
        grey: (120, 120, 120, 255),
    }
    for index, c in colours.items():
        palette[index - 1] = c  # colour i is palette index i + 1
    rgba = b"".join(bytes(c) for c in palette)

    # A quarter turn about Z: rows (0 -1 0), (1 0 0), (0 0 1).
    quarter = (1 << 0) | (0 << 2) | (1 << 4)
    scene = [
        transform(0, 1, {}),
        group(1, [2, 4, 6, 8, 10]),
        transform(2, 3, {"_t": "0 0 1"}, attrs={"_name": "slab"}),
        shape(3, 0),
        transform(4, 5, {"_t": "4 0 2", "_r": str(quarter)}, attrs={"_name": "turned pillar"}),
        shape(5, 1),
        transform(6, 7, {"_t": "-4 0 2"}, attrs={"_name": "pillar"}),
        shape(7, 1),
        transform(8, 9, {"_t": "10 0 0"}, attrs={"_name": "hidden", "_hidden": "1"}),
        shape(9, 1),
        transform(10, 11, {"_t": "0 0 20"}, layer=1, attrs={"_name": "on a hidden layer"}),
        shape(11, 0),
    ]
    layers = [
        chunk(b"LAYR", struct.pack("<i", 0) + dict_({}) + struct.pack("<i", -1)),
        chunk(b"LAYR", struct.pack("<i", 1) + dict_({"_hidden": "1"}) + struct.pack("<i", -1)),
    ]
    materials = [
        material(metal, {"_type": "_metal", "_metal": "1", "_rough": "0.2"}),
        material(emit, {"_type": "_emit", "_emit": "1", "_flux": "1"}),
        material(glass, {"_type": "_glass", "_trans": "0.6", "_rough": "0.1"}),
    ]
    children = (
        model((4, 4, 2), slab)
        + model((1, 1, 3), pillar)
        + b"".join(scene)
        + b"".join(layers)
        + chunk(b"RGBA", rgba)
        + b"".join(materials)
    )
    return vox(200, children)


def legacy_file():
    cube = [(x, y, z, 2) for x in range(2) for y in range(2) for z in range(2)]
    return vox(150, model((2, 2, 2), cube))


def main():
    out = HERE / "vox"
    out.mkdir(exist_ok=True)
    (out / "Voxels.vox").write_bytes(voxels_file())
    (out / "Legacy.vox").write_bytes(legacy_file())


if __name__ == "__main__":
    main()
