# Test models

Copied unchanged from the Khronos
[glTF-Sample-Assets](https://github.com/KhronosGroup/glTF-Sample-Assets)
repository at commit `e124e8d8d7330a5372bc2b4d00d39a4a9d7997ea`. Each folder
keeps its upstream `LICENSE.md`; read it before reusing a model outside this
repository's tests.

| Model | Files | What it tests | Licence |
|---|---|---|---|
| Box | `glTF-Binary/Box.glb` | Smallest valid GLB, one untextured material | CC-BY-4.0 |
| BoxTextured | `glTF/` (external `.bin` + `.png`), `glTF-Embedded/` (data URIs) | External resources vs. embedded resources | CC-BY-4.0; Cesium logo is a trademark |
| Duck | `glTF-Binary/Duck.glb` | Node hierarchy with transforms, textured GLB | SCEA Shared Source 1.0 and CC-BY-4.0 |
| DamagedHelmet | `glTF-Binary/DamagedHelmet.glb` | Full PBR texture set, larger mesh | CC-BY-4.0 and CC-BY-NC-4.0 (non-commercial) |
| AlphaBlendModeTest | `glTF-Binary/AlphaBlendModeTest.glb` | `OPAQUE` / `MASK` / `BLEND` alpha modes | CC-BY-4.0 |

DamagedHelmet carries a non-commercial licence for part of its content. It is
here only as a test fixture; do not ship it.
