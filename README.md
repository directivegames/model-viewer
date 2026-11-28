# Model Viewer

A desktop viewer for glTF 2.0 models (`.glb`, `.gltf`) on Windows and macOS,
with model thumbnails in Explorer and Finder. See [docs/PLAN.md](docs/PLAN.md)
for the design and roadmap.

![The viewer showing the DamagedHelmet sample](docs/images/viewer.png)

## Status

| Phase | State |
|---|---|
| 1. Scaffold | done |
| 2. Core loader + CPU thumbnail renderer + CLI | done |
| 3. Viewer | done on Windows; type-checks for macOS but not yet run there |
| 4. Explorer integration | not started |
| 5. macOS | not started |
| 6. Packaging | not started |

## Build

Requires a Rust toolchain (see `rust-version` in `Cargo.toml`). On Windows the
MSVC toolchain needs the Visual Studio C++ build tools.

```sh
cargo build --release
```

This produces `target/release/ModelViewer.exe` (the viewer) and
`target/release/mv-thumb.exe` (the thumbnail CLI). Release builds of the
viewer are GUI applications: they open no console window.

## Viewer

```sh
ModelViewer [model.glb|model.gltf]
```

Open a model by passing it on the command line, dropping it on the window, or
with **Open…** / Ctrl+O. Loading runs in the background; a file that fails to
load shows its error in the window.

| Input | Action |
|---|---|
| Left drag | Orbit |
| Right or middle drag | Pan |
| Wheel | Zoom towards the cursor |
| Double-click, `F` | Frame the model |
| `R`, Home | Reset to the home view |
| `1` / `2` / `3` | Shaded / base colour / normals |
| `W`, `G`, `L` | Toggle wireframe, grid, lighting |
| Ctrl+O | Open a file |

The **Details** panel shows triangle, vertex, mesh, node, material and texture
counts, the model's size, load time, generator, glTF extensions and any
loading warnings, plus the view settings (including the background colour).

Rendering: metallic-roughness PBR with base colour, metallic-roughness,
normal, occlusion and emissive textures, `KHR_texture_transform`,
`KHR_materials_unlit`, vertex colours, alpha mask and blend (sorted), double-
sided materials, 4× MSAA and mipmapped, anisotropic texture filtering. The
GPU backend is Direct3D 12 or Vulkan on Windows and Metal on macOS.
Animations and skins are counted but not played yet.

### Screenshot mode

Renders one frame (scene and UI) to a PNG without opening a window. Useful
for checking rendering changes and for documentation.

```sh
ModelViewer --screenshot out.png [--size 1280x800] [--no-ui] \
    [--shading shaded|base|normals] [--wireframe] [--yaw 35] [--pitch 20] model.glb
```

## Thumbnail CLI

![Thumbnails of the test models](docs/images/thumbnails.png)

```sh
cargo run --release -p mv-cli -- tests/models/Duck/glTF-Binary/Duck.glb duck.png --size 256
```

Options:

- `--size <px>` — output width and height (default 256).
- `--background <hex>` — `RRGGBB` or `RRGGBBAA`; default is transparent.
- `--yaw <deg>`, `--pitch <deg>` — camera angles (default 35 and 20).
- `--supersample <n>` — samples per pixel along each axis, 1–4 (default 3).

## Crates

| Crate | What it is |
|---|---|
| `mv-core` | Loads glTF into a flat, render-ready scene (meshes, instances, materials, decoded textures, bounds). |
| `mv-thumb` | CPU rasteriser that renders a scene to an RGBA image with an automatic framing camera. |
| `mv-cli` | `mv-thumb` command: model file → PNG. |
| `mv-viewer` | `ModelViewer` app: winit window, wgpu renderer, egui overlay, orbit camera, screenshot mode. |

## Test models

`tests/models/` holds a few models from the Khronos
[glTF-Sample-Assets](https://github.com/KhronosGroup/glTF-Sample-Assets)
repository. Each folder keeps the model's licence file; see
[tests/models/README.md](tests/models/README.md).
