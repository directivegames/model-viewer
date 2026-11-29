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
| 3. Viewer | done; on macOS checked in CI and on a real Mac (Metal render, Finder open), not yet used interactively |
| 4. Explorer integration | file association done; thumbnail DLL done and tested through the Windows shell, not yet seen in Explorer (needs the administrator step) |
| 5. macOS | done: `.app` bundle, Finder open events, Quick Look thumbnails; built and smoke-tested in CI and on a real Mac (macOS 27), not yet used interactively; see [docs/macos.md](docs/macos.md) |
| 6. Packaging | `cargo xtask dist`: release zip with README and third-party notices; Windows zip built and checked; macOS path and signing untested; see [docs/packaging.md](docs/packaging.md) |

## Build

Requires a Rust toolchain (see `rust-version` in `Cargo.toml`) and a C/C++
compiler: the Visual Studio C++ build tools on Windows, the Xcode command
line tools on macOS (the Basis Universal transcoder and meshoptimizer are
compiled from source).

```sh
cargo build --release
```

This produces `target/release/ModelViewer.exe` (the viewer),
`target/release/ModelViewerShell.dll` (the Explorer thumbnail handler, kept
next to the exe) and `target/release/mv-thumb.exe` (the thumbnail CLI).
Release builds of the viewer are GUI applications: they open no console
window (command-line modes print to the terminal that started them).

On macOS, `platform/macos/bundle.sh` builds `target/macos/ModelViewer.app`
with the Quick Look thumbnail extension; see [docs/macos.md](docs/macos.md).

To make a release zip (binaries, user README, third-party notices; optional
signing and notarization), run `cargo xtask dist`; see
[docs/packaging.md](docs/packaging.md).

## Viewer

```sh
ModelViewer [model.glb|model.gltf]
```

Open a model by passing it on the command line, dropping it on the window, or
with **Open…** / Ctrl+O (Cmd+O on macOS). On macOS, Finder's double-click
and Open With send the file to the running viewer. Loading runs in the background; a file that fails to
load shows its error in the window.

| Input | Action |
|---|---|
| Left drag | Orbit |
| Right or middle drag, Shift/Alt + left drag | Pan |
| Wheel, trackpad pinch | Zoom towards the cursor |
| Double-click, `F` | Frame the model |
| `R`, Home | Reset to the home view |
| `1` / `2` / `3` | Shaded / base colour / normals |
| `W`, `G`, `L` | Toggle wireframe, grid, lighting |
| `H` | Toggle shadows |
| `S` | Toggle the stats overlay |
| `A` | Toggle the axis gizmo |
| `V` | Toggle vsync |
| Click an axis end on the gizmo | Look along that axis (front, top, …) |
| Space | Play / pause the animation |
| Left, Right | Step the paused animation one frame back / forward |
| Ctrl+O (Cmd+O on macOS) | Open a file |

The **menu bar** (under the title bar on Windows, at the top of the screen
on macOS) has **File** (Open, Exit) and **Help** (Check for updates,
Release notes, About). The file name is in the window title, and the
**Details** panel is always shown on the right.

The **view bar** (top left of the 3D view) shows Lighting, Shadows, Wireframe,
Grid, Gizmo, Stats and Vsync with their hotkeys; a lit entry is on, and
clicking one toggles it like its key. The swatch at its end sets the
background colour.

**Shadows** (on by default, Shaded view with lighting on): the key light,
which sits above and to the left of the camera and turns with it, casts
shadows on the model and on the ground under it, from a 2048² shadow map
fitted to the model. Alpha-masked and blended parts cast cut-out shadows.
The ground shadow fades out when the camera is low enough to bring the
light near the horizon.
These toggles, the background colour and the shading mode are remembered
between runs (in `settings.json`, see [Updates](#updates)), as are the
window's position, size and maximized state. A position that is off every
screen (after a monitor was unplugged) is ignored.

The **stats overlay** (under the view bar, on by default) shows the frame rate and frame
time, and the triangles, vertices and draw calls of the last frame. The viewer
draws continuously; with vsync on (the default) the frame rate matches the
display's refresh rate unless rendering is slower, and with it off it shows
how fast the GPU can draw the model. Drawing pauses while the window is
minimized.

The **axis gizmo** (bottom right) shows the world X (red), Y (green, up) and Z
(blue, front) axes as the camera sees them; clicking an axis end looks along
it, from that side.

The **Details** panel has cards for the shading mode (with its `1` / `2` /
`3` keys); the model (meshes, nodes, materials, textures, size, load time,
generator, its glTF extensions as chips coloured by how well they are
supported, with a tooltip each, and loading warnings); Explorer or Finder
integration; and the controls.
On macOS its **Finder** section shows which app opens `.glb` and `.gltf`
files and can make Model Viewer the default.

Rendering: metallic-roughness PBR with base colour, metallic-roughness,
normal, occlusion and emissive textures, vertex colours, alpha mask and blend
(sorted), double-sided materials, 4× MSAA and mipmapped, anisotropic texture
filtering. The GPU backend is Direct3D 12 or Vulkan on Windows and Metal on
macOS.

**Animation**: node (translation, rotation, scale) and morph target weight
animations with linear, step and cubic-spline keys; skinning on the GPU (linear
blend, four joints per vertex); morph targets blended on the CPU. The first
animation plays when a model opens; the **timeline** at the bottom of the 3D
view plays and pauses (Space), picks another clip or the rest pose, scrubs
and sets the speed. It shows the time and the current and last frame, at
60 fps (glTF has no frame rate of its own); while paused, Left and Right
step one frame, wrapping at the ends. Thumbnails
show skinned and morphed models in their rest pose. A file with animations but
no meshes (a clip for another model) is reported as such.

### glTF extensions

| Extension | Support |
|---|---|
| `KHR_draco_mesh_compression` | yes (pure-Rust `draco-core` decoder) |
| `EXT_meshopt_compression`, `KHR_meshopt_compression` | yes (meshoptimizer), all filters |
| `KHR_mesh_quantization` | yes |
| `EXT_mesh_gpu_instancing` | yes |
| `KHR_texture_basisu` | yes: KTX2 with ETC1S or UASTC, zstd (Basis Universal transcoder); not HDR |
| `EXT_texture_webp` | yes |
| `EXT_texture_avif` | no: the plain image is used if the file has one, else the texture is left out |
| `KHR_texture_transform` | yes |
| `KHR_materials_unlit`, `_emissive_strength`, `_ior` | yes |
| `KHR_materials_specular` | factors (textures ignored) |
| `KHR_materials_pbrSpecularGlossiness` | converted to metallic-roughness |
| `KHR_materials_transmission` | drawn as transparency |
| `KHR_materials_volume`, `_clearcoat`, `_sheen`, `_iridescence`, `_anisotropy`, `_dispersion`, `_diffuse_transmission`, `_variants`, `KHR_lights_punctual` | loaded, no visible effect |

An unknown extension in `extensionsRequired` no longer stops a model from
loading; it is reported as a warning. The list lives in
`crates/mv-core/src/extensions.rs`.

### Screenshot mode

Renders one frame (scene and UI) to a PNG without opening a window. Useful
for checking rendering changes and for documentation. It starts from the
default view settings, not the saved ones, so its output does not depend on
how the window was last left.

```sh
ModelViewer --screenshot out.png [--size 1280x800] [--no-ui] \
    [--shading shaded|base|normals] [--wireframe] [--yaw 35] [--pitch 20] \
    [--animation <n|none>] [--time <s>] model.glb
```

## Updates

Model Viewer updates itself from the
[GitHub releases](https://github.com/directivegames/model-viewer/releases):

- **Help > Check for updates** checks and opens the **Updates** dialog
  (version, status, actions, settings).
- At start it asks GitHub for the latest release, at most once a day (turn
  this off with **Check automatically** in the dialog; **Check now** checks
  on demand). Development builds only check on demand.
- When a newer release exists, an **Update to <version>** button appears
  at the top right of the 3D view (also while downloading, after
  installing, or when an
  update failed); it opens the dialog, which offers **Install**, **Release
  notes** and **Skip** (a skipped version is not offered automatically
  again).
- **Install** downloads the zip for this platform, checks it against the
  release's `SHA256SUMS.txt` and replaces the installed files: on Windows
  the exe, the thumbnail DLL and the text files in its folder (the old ones
  are kept as `*.old` and deleted at the next start); on macOS the whole
  `ModelViewer.app`. **Restart for <version>** then starts the new version
  with the same model.
- Only a copy unpacked from a release zip replaces itself; a development
  build links to the release page instead. The folder must be writable
  (not `Program Files`).
- From a terminal: `ModelViewer --update` checks and installs;
  `ModelViewer --version` prints the version.

The checksum guards against a damaged download, not against a compromised
release: the builds are not code-signed yet (see
[docs/packaging.md](docs/packaging.md)). Settings live in
`%APPDATA%\ModelViewer\settings.json` (Windows) or
`~/Library/Application Support/ModelViewer/settings.json` (macOS).

## Explorer integration (Windows)

```sh
ModelViewer --register                # current user, no administrator rights
ModelViewer --register --all-users    # all users, run as administrator
ModelViewer --unregister [--all-users]
```

The same actions are in the viewer's **Details** panel under **Explorer**.

- **`--register`** makes Model Viewer the program for `.glb` and `.gltf`
  files for the current user, adds it to "Open with", and lists it in
  Settings → Apps → Default apps.
- **`--register --all-users`** does the same for every user and also turns on
  **Explorer thumbnails** (`ModelViewerShell.dll`, which must stay next to the
  exe). The panel's **Turn on thumbnails…** button runs this step and Windows
  asks for administrator rights. Thumbnails need it because Explorer runs
  thumbnail handlers in an isolated process that only finds handlers
  registered for all users.
- **`--unregister`** removes what `--register` wrote in that scope and
  restores the values it had replaced.
- **Double-click.** Windows does not let programs make themselves the default
  app. If you had already chosen another program for `.glb` or `.gltf`,
  that choice stays until you pick Model Viewer in **Default apps** (the
  panel has a button for it) or with Open with → Choose another app →
  Always.
- **`.gltf` with external files.** Explorer gives the thumbnail handler only
  the file's bytes, not its folder, so a `.gltf` whose buffers are separate
  files gets no thumbnail. `.glb` and `.gltf` with embedded data work.
- **Troubleshooting.** Create an empty file
  `%LOCALAPPDATA%\ModelViewer\shell.log` and the handler logs each call
  (process, file, result, time) from processes that may write there.
  Explorer's isolated thumbnail process did not write to it in testing, so
  for Explorer use the `shell_thumbnail` check below. Delete the file to stop
  logging.

To check the handler through the real shell (thumbnail cache and isolated
process) without opening Explorer:

```sh
cargo run --release -p mv-shell-win --example shell_thumbnail -- model.glb out.png 256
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
| `mv-viewer` | `ModelViewer` app: winit window, wgpu renderer, egui overlay, orbit camera, screenshot mode, `--register`. |
| `mv-basisu` | KTX2 / Basis Universal decoding: the official transcoder (vendored C++, see `crates/mv-basisu/vendor/NOTICE.md`) behind a small C shim. |
| `mv-shell-win` | `ModelViewerShell.dll`: Explorer thumbnail handler (COM `IThumbnailProvider`), plus the registry code the viewer uses for `--register`. |
| `xtask` | Packaging commands (`cargo xtask dist`, `cargo xtask notices`); not shipped. |
| `mv-quicklook` | `libmv_quicklook.a`: C interface to the thumbnail renderer for the macOS Quick Look extension (`platform/macos/quicklook/`). |

## Test models

`tests/models/` holds a few models from the Khronos
[glTF-Sample-Assets](https://github.com/KhronosGroup/glTF-Sample-Assets)
repository. Each folder keeps the model's licence file; see
[tests/models/README.md](tests/models/README.md).

## Licence

Model Viewer is licensed under either of

- MIT licence ([LICENSE-MIT](LICENSE-MIT))
- Apache License, Version 2.0 ([LICENSE-APACHE](LICENSE-APACHE))

at your option. Unless you state otherwise, any contribution you submit for
inclusion is dual-licensed as above, without additional terms.

Third-party code keeps its own licence: the vendored Basis Universal
transcoder and zstd (`crates/mv-basisu/vendor/NOTICE.md`), the crates in
`Cargo.lock` (`cargo xtask notices` lists them), and the test models
(`tests/models/README.md`; not shipped).
