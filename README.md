# Model Viewer

A desktop viewer for glTF 2.0 models (`.glb`, `.gltf`) on Windows and macOS,
with model thumbnails in Explorer and Finder. See [docs/PLAN.md](docs/PLAN.md)
for the design and roadmap.

## Status

| Phase | State |
|---|---|
| 1. Scaffold | done |
| 2. Core loader + CPU thumbnail renderer + CLI | done |
| 3. Viewer (Windows) | not started |
| 4. Explorer integration | not started |
| 5. macOS | not started |
| 6. Packaging | not started |

## Build

Requires a Rust toolchain (see `rust-version` in `Cargo.toml`). On Windows the
MSVC toolchain needs the Visual Studio C++ build tools.

```sh
cargo build --release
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
| `mv-core` | Loads glTF into a flat, render-ready scene (world-space meshes, materials, decoded textures, bounds). |
| `mv-thumb` | CPU rasteriser that renders a scene to an RGBA image with an automatic framing camera. |
| `mv-cli` | `mv-thumb` command: model file → PNG. |

## Test models

`tests/models/` holds a few models from the Khronos
[glTF-Sample-Assets](https://github.com/KhronosGroup/glTF-Sample-Assets)
repository. Each folder keeps the model's licence file; see
[tests/models/README.md](tests/models/README.md).
