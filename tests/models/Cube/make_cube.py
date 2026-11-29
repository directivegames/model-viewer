"""Writes the FBX and USD cube test models in this folder.

    python make_cube.py

Standard library only. The files are committed; run this again only to
change them. Every model is a 1 m cube resting on the ground, authored in
centimetres so the loaders' unit conversion shows in the bounds:

- usda/Cube.usda, usdz/Cube.usdz: Z up, metersPerUnit 0.01. The top face is
  red through a `materialBind` subset; the rest use a textured material.
  Face-varying normals and `st`.
- fbx/Cube.fbx (ASCII FBX 7.4): Y up, centimetres, a textured Lambert
  material, normals and UVs, and a one-second animation moving the cube 1 m
  along X.
"""

import struct
import zipfile
import zlib
from pathlib import Path

HERE = Path(__file__).resolve().parent


def checker_png(size=8):
    """A small black-and-white checker as a PNG."""
    rows = b""
    for y in range(size):
        rows += b"\x00"
        for x in range(size):
            v = 255 if (x + y) % 2 == 0 else 32
            rows += bytes([v, v, v])

    def chunk(kind, data):
        body = kind + data
        return struct.pack(">I", len(data)) + body + struct.pack(">I", zlib.crc32(body))

    header = struct.pack(">IIBBBBB", size, size, 8, 2, 0, 0, 0)
    return (
        b"\x89PNG\r\n\x1a\n"
        + chunk(b"IHDR", header)
        + chunk(b"IDAT", zlib.compress(rows))
        + chunk(b"IEND", b"")
    )


# Corners of a 100-unit cube, z from 0 to 100 (USD, Z up).
CORNERS = [
    (-50, -50, 0), (50, -50, 0), (50, 50, 0), (-50, 50, 0),
    (-50, -50, 100), (50, -50, 100), (50, 50, 100), (-50, 50, 100),
]
# Quads, counter-clockwise seen from outside: bottom, top, then the sides.
FACES = [
    (0, 3, 2, 1), (4, 5, 6, 7),
    (0, 1, 5, 4), (1, 2, 6, 5), (2, 3, 7, 6), (3, 0, 4, 7),
]
FACE_NORMALS = [(0, 0, -1), (0, 0, 1), (0, -1, 0), (1, 0, 0), (0, 1, 0), (-1, 0, 0)]
QUAD_UVS = [(0, 0), (1, 0), (1, 1), (0, 1)]


def usda(texture_path):
    def tuples(items):
        return ", ".join("(" + ", ".join(str(c) for c in t) + ")" for t in items)

    indices = ", ".join(str(i) for f in FACES for i in f)
    normals = tuples(n for n in FACE_NORMALS for _ in range(4))
    uvs = tuples(QUAD_UVS * len(FACES))
    return f'''#usda 1.0
(
    defaultPrim = "Cube"
    metersPerUnit = 0.01
    upAxis = "Z"
)

def Xform "Cube" (
    kind = "component"
)
{{
    def Mesh "Mesh" (
        prepend apiSchemas = ["MaterialBindingAPI"]
    )
    {{
        int[] faceVertexCounts = [4, 4, 4, 4, 4, 4]
        int[] faceVertexIndices = [{indices}]
        point3f[] points = [{tuples(CORNERS)}]
        normal3f[] normals = [{normals}] (
            interpolation = "faceVarying"
        )
        texCoord2f[] primvars:st = [{uvs}] (
            interpolation = "faceVarying"
        )
        uniform token subdivisionScheme = "none"
        rel material:binding = </Cube/Materials/Checker>

        def GeomSubset "Top" (
            prepend apiSchemas = ["MaterialBindingAPI"]
        )
        {{
            uniform token elementType = "face"
            uniform token familyName = "materialBind"
            int[] indices = [1]
            rel material:binding = </Cube/Materials/Red>
        }}
    }}

    def Scope "Materials"
    {{
        def Material "Red"
        {{
            token outputs:surface.connect = </Cube/Materials/Red/Surface.outputs:surface>

            def Shader "Surface"
            {{
                uniform token info:id = "UsdPreviewSurface"
                color3f inputs:diffuseColor = (0.8, 0.05, 0.05)
                float inputs:roughness = 0.6
                token outputs:surface
            }}
        }}

        def Material "Checker"
        {{
            token outputs:surface.connect = </Cube/Materials/Checker/Surface.outputs:surface>

            def Shader "Surface"
            {{
                uniform token info:id = "UsdPreviewSurface"
                color3f inputs:diffuseColor.connect = </Cube/Materials/Checker/Texture.outputs:rgb>
                float inputs:metallic = 0
                token outputs:surface
            }}

            def Shader "Texture"
            {{
                uniform token info:id = "UsdUVTexture"
                asset inputs:file = @{texture_path}@
                float2 inputs:st.connect = </Cube/Materials/Checker/Reader.outputs:result>
                float3 outputs:rgb
            }}

            def Shader "Reader"
            {{
                uniform token info:id = "UsdPrimvarReader_float2"
                string inputs:varname = "st"
                float2 outputs:result
            }}
        }}
    }}
}}
'''


def fbx():
    # FBX is Y up: swap the USD corners' y and z, keeping the winding.
    corners = [(x, z, -y) for x, y, z in CORNERS]
    vertices = ",".join(f"{c}" for p in corners for c in p)
    # Negative index marks a polygon's last vertex (bitwise not).
    poly = []
    for f in FACES:
        poly += list(f[:-1]) + [~f[-1]]
    polygon = ",".join(str(i) for i in poly)
    normals = ",".join(
        f"{c}" for n in FACE_NORMALS for _ in range(4) for c in (n[0], n[2], -n[1])
    )
    uvs = ",".join(f"{c}" for uv in QUAD_UVS for c in uv)
    uv_index = ",".join(str(i) for _ in FACES for i in range(4))
    second = 46186158000  # FBX time units per second
    return f'''; FBX 7.4.0 project file
; Written by make_cube.py for the model-viewer tests.

FBXHeaderExtension:  {{
    FBXHeaderVersion: 1003
    FBXVersion: 7400
    Creator: "model-viewer make_cube.py"
}}
GlobalSettings:  {{
    Version: 1000
    Properties70:  {{
        P: "UpAxis", "int", "Integer", "",1
        P: "UpAxisSign", "int", "Integer", "",1
        P: "FrontAxis", "int", "Integer", "",2
        P: "FrontAxisSign", "int", "Integer", "",1
        P: "CoordAxis", "int", "Integer", "",0
        P: "CoordAxisSign", "int", "Integer", "",1
        P: "UnitScaleFactor", "double", "Number", "",1
    }}
}}
Objects:  {{
    Geometry: 100, "Geometry::Cube", "Mesh" {{
        Vertices: *{len(corners) * 3} {{
            a: {vertices}
        }}
        PolygonVertexIndex: *{len(poly)} {{
            a: {polygon}
        }}
        GeometryVersion: 124
        LayerElementNormal: 0 {{
            Version: 101
            Name: ""
            MappingInformationType: "ByPolygonVertex"
            ReferenceInformationType: "Direct"
            Normals: *{len(FACES) * 12} {{
                a: {normals}
            }}
        }}
        LayerElementUV: 0 {{
            Version: 101
            Name: "UVMap"
            MappingInformationType: "ByPolygonVertex"
            ReferenceInformationType: "IndexToDirect"
            UV: *8 {{
                a: {uvs}
            }}
            UVIndex: *{len(FACES) * 4} {{
                a: {uv_index}
            }}
        }}
        LayerElementMaterial: 0 {{
            Version: 101
            Name: ""
            MappingInformationType: "AllSame"
            ReferenceInformationType: "IndexToDirect"
            Materials: *1 {{
                a: 0
            }}
        }}
        Layer: 0 {{
            Version: 100
            LayerElement:  {{
                Type: "LayerElementNormal"
                TypedIndex: 0
            }}
            LayerElement:  {{
                Type: "LayerElementUV"
                TypedIndex: 0
            }}
            LayerElement:  {{
                Type: "LayerElementMaterial"
                TypedIndex: 0
            }}
        }}
    }}
    Model: 200, "Model::Cube", "Mesh" {{
        Version: 232
        Properties70:  {{
            P: "Lcl Translation", "Lcl Translation", "", "A",0,0,0
        }}
    }}
    Material: 300, "Material::Checker", "" {{
        Version: 102
        ShadingModel: "lambert"
        Properties70:  {{
            P: "DiffuseColor", "Color", "", "A",1,1,1
        }}
    }}
    Texture: 400, "Texture::Checker", "" {{
        Type: "TextureVideoClip"
        Version: 202
        TextureName: "Texture::Checker"
        FileName: "checker.png"
        RelativeFilename: "checker.png"
    }}
    AnimationStack: 500, "AnimStack::Slide", "" {{
        Properties70:  {{
            P: "LocalStart", "KTime", "Time", "",0
            P: "LocalStop", "KTime", "Time", "",{second}
        }}
    }}
    AnimationLayer: 600, "AnimLayer::Base", "" {{
    }}
    AnimationCurveNode: 700, "AnimCurveNode::T", "" {{
        Properties70:  {{
            P: "d|X", "Number", "", "A",0
            P: "d|Y", "Number", "", "A",0
            P: "d|Z", "Number", "", "A",0
        }}
    }}
    AnimationCurve: 800, "AnimCurve::", "" {{
        Default: 0
        KeyVer: 4009
        KeyTime: *2 {{
            a: 0,{second}
        }}
        KeyValueFloat: *2 {{
            a: 0,100
        }}
        KeyAttrFlags: *1 {{
            a: 24836
        }}
        KeyAttrDataFloat: *4 {{
            a: 0,0,0,0
        }}
        KeyAttrRefCount: *1 {{
            a: 2
        }}
    }}
}}
Connections:  {{
    C: "OO",200,0
    C: "OO",100,200
    C: "OO",300,200
    C: "OP",400,300, "DiffuseColor"
    C: "OO",600,500
    C: "OO",700,600
    C: "OP",700,200, "Lcl Translation"
    C: "OP",800,700, "d|X"
}}
'''


def main():
    png = checker_png()
    for sub in ["usda", "usdz", "fbx"]:
        (HERE / sub).mkdir(exist_ok=True)
    (HERE / "usda" / "checker.png").write_bytes(png)
    (HERE / "usda" / "Cube.usda").write_text(usda("checker.png"), newline="\n")
    (HERE / "fbx" / "checker.png").write_bytes(png)
    (HERE / "fbx" / "Cube.fbx").write_text(fbx(), newline="\n")
    # USDZ: uncompressed, root layer first (the format requires both).
    with zipfile.ZipFile(HERE / "usdz" / "Cube.usdz", "w", zipfile.ZIP_STORED) as z:
        z.writestr("Cube.usda", usda("textures/checker.png"))
        z.writestr("textures/checker.png", png)


if __name__ == "__main__":
    main()
