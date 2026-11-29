# Model Viewer

A desktop viewer for 3D models on Windows and macOS, with model thumbnails in
Explorer and Finder. It opens glTF 2.0 (`.glb`, `.gltf`), FBX (`.fbx`) and
USD (`.usd`, `.usda`, `.usdc`, `.usdz`), and updates itself from GitHub
releases.

![The viewer showing the DamagedHelmet sample](docs/images/viewer.png)

## Download

Get it from the
[releases page](https://github.com/directivegames/model-viewer/releases):

- **Windows:** `ModelViewer-<version>-windows-x64-setup.exe` installs for
  you only (no administrator rights, except for the optional Explorer
  thumbnails) or for all users (into Program Files), with a Start menu
  entry and an uninstaller in Settings → Apps.
- **macOS:** open `ModelViewer-<version>-macos-universal.dmg` and drag
  `ModelViewer.app` to Applications.

The `README.txt` that comes with it covers first steps, and the
[Explorer](#explorer-integration-windows) and [Finder](#finder-integration-macos)
sections below cover double-click and thumbnails.

The builds are not code-signed yet: Windows SmartScreen and macOS Gatekeeper
warn on first launch (see [docs/packaging.md](docs/packaging.md)).

## Using the viewer

Open a model with **Open…** (Ctrl+O, Cmd+O on macOS), by dropping it on the
window, by double-clicking it in Explorer or Finder once Model Viewer is
registered, or from a terminal:

```sh
ModelViewer model.glb
```

Loading runs in the background; a file that fails to load shows its error in
the window.

| Input | Action |
|---|---|
| Left drag | Orbit |
| Right or middle drag, Shift/Alt + left drag | Pan |
| Wheel, trackpad pinch | Zoom towards the cursor |
| Double-click, `F` | Frame the model (the camera glides there) |
| `R`, Home | Reset to the home view (glides) |
| Click an axis end on the gizmo | Look along that axis: front, top, … (glides) |
| `1` / `2` / `3` | Shaded / base colour / normals |
| `L`, `S`, `W`, `G` | Toggle lighting, shadows, wireframe, grid |
| `A`, `V` | Toggle the axis gizmo, vsync |
| `M` | Toggle the materials list |
| Up, Down | Select the previous / next material in the list |
| `D` | Toggle draw call colours |
| `B` | Skeleton: off, bones, bones and names |
| Space | Play / pause the animation |
| Left, Right | Step the paused animation one frame back / forward |
| Ctrl+C (Cmd+C on macOS) | Copy an image of the 3D view to the clipboard |

The window has:

- a **menu bar** (under the title bar on Windows, at the top of the screen on
  macOS) with **File** (Open, Exit), **Edit** (Copy View: the 3D view without
  its overlays, at its size in pixels, as an image on the clipboard) and
  **Help** (Check for updates, Release notes, About);
- the **view bar** at the top left of the 3D view: Lighting, Shadows,
  Wireframe, Grid, Gizmo, Materials, Draw calls, Bones and Vsync with their
  hotkeys (a lit entry is on; clicking one toggles it), and a swatch for the
  background colour;
- **draw call colours** (Draw calls, `D`): each draw call in its own
  colour, the same one every time the model is shown, lit from the camera
  so the shape still reads. It and the materials list are one at a time:
  turning one on turns the other off;
- the **materials list** (Materials, `M`) under the stats overlay: each
  material with a swatch of its base colour (times its texture's average
  colour) and the number of draw calls using it. Clicking a material (again
  to clear it), or moving to it with Up / Down, tints its parts orange,
  greys out the rest and shows its parts hidden behind others in
  see-through orange;
- the **skeleton** (Bones, `B`; each press goes off, bones, bones and
  names), for models with a skin: each joint as a dot (roots larger) and
  each bone as a tapered shape from the joint it hangs from, posed with
  the animation and drawn over the model; with names, each joint's name on
  a dark tag, growing as you zoom in (names that would overlap are left
  out). For a file with animations but no mesh, the skeleton is its node
  hierarchy and is never off;
- the **stats overlay** under it: frame rate and frame time, and the
  triangles, vertices and draw calls of the last frame;
- the **axis gizmo** at the bottom right: world X (red), Y (green, up) and Z
  (blue, front) as the camera sees them;
- the **timeline** at the bottom, for models with animations: play/pause, the
  clip (or the rest pose), a scrubber, the time and the current and last
  frame (counted at 60 fps), and the playback speed;
- the **Details** panel on the right: shading mode; the model's counts,
  size, load time, generator, glTF extensions (coloured by how well they are
  supported) and loading warnings; Explorer or Finder integration; and the
  controls.

The view toggles, background colour and shading mode are remembered between
runs, as are the window's position, size and maximized state (a position
that is off every screen, after a monitor was unplugged, is ignored).
Settings live in `%APPDATA%\ModelViewer\settings.json` on Windows and
`~/Library/Application Support/ModelViewer/settings.json` on macOS.

### Rendering

- Metallic-roughness PBR: base colour, metallic-roughness, normal, occlusion
  and emissive textures, vertex colours, alpha mask and blend (sorted),
  double-sided materials; 4× MSAA; mipmapped, anisotropic texture filtering.
- The key light is fixed in the world, above and to the left as seen from
  the home view, so orbiting moves the camera around a still light (from
  behind, the model is backlit).
- **Shadows** (Shaded view with lighting on): the key light casts shadows on
  the model and on the ground under it from a 2048² shadow map fitted to the
  model.
  Alpha-masked and blended parts cast cut-out shadows; the ground shadow
  fades out as the light nears the horizon.
- The view redraws continuously. With vsync on (the default) the frame rate
  matches the display's refresh rate; with it off, the stats show how fast
  the GPU draws the model. Drawing pauses while the window is minimized.
- Direct3D 12 or Vulkan on Windows, Metal on macOS.

### Animation

Node animation (translation, rotation, scale) and morph target weights, with
linear, step and cubic-spline keys; skinning on the GPU (linear blend, four
joints per vertex); morph targets blended on the CPU. The first animation
plays when a model opens. While paused, Left and Right step one frame,
wrapping at the ends. Thumbnails show skinned and morphed models in their
rest pose. A file with animations but no meshes (a clip meant for another
model) opens as its skeleton, playing the animation, and its thumbnail
shows the skeleton at the start of the first animation.

## Supported formats

### glTF 2.0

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

An unknown extension in `extensionsRequired` is reported as a warning and the
model still loads. The list lives in `crates/mv-core/src/extensions.rs`.

### FBX and USD

Both are converted on load to what glTF would describe (Y up, metres,
metallic-roughness materials), so the viewer, thumbnails and every toggle
work the same. The Details panel's generator line names the source, for
example `Maya 2014 (FBX 7.4 binary)` or `USD (Z up, 0.01 m per unit)`.

| | FBX ([ufbx](https://github.com/ufbx/ufbx)) | USD ([openusd](https://github.com/mxpv/openusd), pure Rust) |
|---|---|---|
| Files | binary and ASCII | `.usda`, `.usdc`, `.usdz`; references, payloads, variants, instancing |
| Geometry | polygons (triangulated), normals, two UV sets, vertex colours; NURBS and lines not shown | `Mesh` (triangulated), normals (smooth normals for subdivision surfaces without them), UVs, `displayColor`; built-in shapes (Cube, Sphere, …) not shown |
| Materials | Lambert, Phong and PBR through ufbx's PBR view; base colour, normal, occlusion and emissive textures; metalness and roughness as factors | `UsdPreviewSurface`: base colour, emissive, normal and occlusion textures; metallic, roughness, opacity (blend or cut-out) and IOR as factors; per-face materials from `materialBind` subsets |
| Textures | embedded, or next to the file (also in `textures/`); PNG, JPEG, TGA, BMP, WebP | inside the `.usdz`, or resolved as USD does |
| Animation | node animation (every stack); skinning; blend shapes as morph targets, without their animated weights | not yet: no skinning (`UsdSkel`) or time-sampled transforms; meshes show their authored points |

## Updates

Model Viewer updates itself from the
[GitHub releases](https://github.com/directivegames/model-viewer/releases).

- Every time it starts it asks GitHub for the latest release; a failed check
  (no network) stays quiet. Turn this off with **Check automatically** in
  the **Updates** dialog (**Help > Check for updates**), which also has
  **Check now**.
- When a newer release exists, an **Update to <version>** button appears at
  the top right of the 3D view. The dialog offers **Install**, **Release
  notes** and **Skip** (a skipped version is not offered automatically
  again).
- **Install** downloads the installer for this platform and checks it
  against the release's `SHA256SUMS.txt`.
  - Windows: **Restart for <version>** runs the new setup silently (an
    all-users install asks for administrator rights), which keeps your
    folder and choices and then starts the new version with the same
    model.
  - macOS: it replaces `ModelViewer.app` from the disk image (its folder
    must be writable); **Restart for <version>** starts the new version
    with the same model.
- On Windows only a copy the installer put in place updates itself; on
  macOS, the app bundle. Development builds check only on demand and link
  to the release page. Copies of 0.3.0 and earlier update from zips,
  which releases no longer have: install the new version by hand once.
- From a terminal: `ModelViewer --update` checks and installs;
  `ModelViewer --version` prints the version.

The checksum guards against a damaged download, not against a compromised
release, since the builds are not code-signed yet.

## Explorer integration (Windows)

```sh
ModelViewer --register                # current user, no administrator rights
ModelViewer --register --all-users    # all users, run as administrator
ModelViewer --unregister [--all-users]
```

The same actions are in the Details panel under **Explorer**.

- **`--register`** makes Model Viewer the program for model files (`.glb`,
  `.gltf`, `.fbx`, `.usd`, `.usda`, `.usdc`, `.usdz`) for the current user,
  adds it to "Open with", and lists it in Settings → Apps → Default apps.
- **`--register --all-users`** does the same for every user and turns on
  **Explorer thumbnails** (`ModelViewerShell.dll`, which must stay next to
  the exe). The panel's **Turn on thumbnails…** button runs this step, and
  Windows asks for administrator rights: Explorer runs thumbnail handlers in
  an isolated process that only finds handlers registered for all users.
- **`--unregister`** removes what `--register` wrote in that scope and
  restores the values it replaced.
- **Double-click.** Windows does not let programs make themselves the default
  app. If another program was already chosen for one of these types (Blender
  for `.fbx`, say), it stays the default until you pick Model Viewer in
  **Default apps** (the panel has a button for it) or with Open with →
  Choose another app → Always.
- **External files.** Explorer gives the thumbnail handler only the file's
  bytes, not its folder: a `.gltf` whose buffers are separate files gets no
  thumbnail, and FBX or USD with separate texture files gets an untextured
  one. `.glb`, `.gltf` with embedded data, `.usdz` and FBX with embedded
  textures are complete.
- **Troubleshooting.** Create an empty file
  `%LOCALAPPDATA%\ModelViewer\shell.log` and the handler logs each call
  (process, file, result, time) from processes allowed to write there.
  Explorer's isolated thumbnail process did not write to it in testing; use
  the `shell_thumbnail` check under [Development](#development) instead.
  Delete the file to stop logging.

## Finder integration (macOS)

Opening `ModelViewer.app` once registers it with Finder and turns on its
Quick Look thumbnails for glTF and FBX (macOS draws USD and USDZ thumbnails
itself). Double-click and Open With send files to the running viewer. The
Details panel's **Finder** section shows which app opens each model type and
can make Model Viewer the default (macOS 12 or later). Model Viewer is only
an alternative for USD, so it never takes over from Apple's apps unless you
make it the default. More in [docs/macos.md](docs/macos.md).

## Development

### Build

Requires a Rust toolchain (see `rust-version` in `Cargo.toml`) and a C/C++
compiler: the Visual Studio C++ build tools on Windows, the Xcode command
line tools on macOS. The Basis Universal transcoder, meshoptimizer and ufbx
are compiled from source.

```sh
cargo build --release
```

This produces `target/release/ModelViewer.exe` (the viewer),
`target/release/ModelViewerShell.dll` (the Explorer thumbnail handler, kept
next to the exe) and `target/release/mv-thumb.exe` (the thumbnail CLI).
Release builds of the viewer open no console window; command-line modes print
to the terminal that started them.

- macOS: `platform/macos/bundle.sh` builds `target/macos/ModelViewer.app`
  with the Quick Look extension; see [docs/macos.md](docs/macos.md).
- Release installers (binaries, user README, third-party notices, optional
  signing and notarization): `cargo xtask dist`; see
  [docs/packaging.md](docs/packaging.md). Pushing a `v<version>` tag builds
  them on GitHub and publishes the release.

### Screenshot mode

Renders one frame (scene and UI) to a PNG without opening a window, for
checking rendering changes and for documentation. It uses the default view
settings, not the saved ones.

```sh
ModelViewer --screenshot out.png [--size 1280x800] [--no-ui] \
    [--shading shaded|base|normals] [--wireframe] [--draw-calls] \
    [--materials] [--material <n>] [--skeleton bones|names] \
    [--yaw 35] [--pitch 20] [--animation <n|none>] [--time <s>] model.glb
```

### Thumbnail CLI

![Thumbnails of the test models](docs/images/thumbnails.png)

```sh
cargo run --release -p mv-cli -- tests/models/Duck/glTF-Binary/Duck.glb duck.png --size 256
```

- `--size <px>`: output width and height (default 256).
- `--background <hex>`: `RRGGBB` or `RRGGBBAA` (default transparent).
- `--yaw <deg>`, `--pitch <deg>`: camera angles (default 35 and 20).
- `--supersample <n>`: samples per pixel along each axis, 1–4 (default 3).

### Other checks

```sh
# Explorer's thumbnail path through the real shell (thumbnail cache and
# isolated process), without opening Explorer. Needs --register --all-users.
cargo run --release -p mv-shell-win --example shell_thumbnail -- model.glb out.png 256

# Load every model under some folders and group the errors and warnings.
cargo run --release -p mv-core --example survey -- <folder>...
```

### Crates

| Crate | What it is |
|---|---|
| `mv-core` | Loads glTF, FBX and USD into one render-ready scene (meshes, instances, materials, decoded textures, animation, bounds). |
| `mv-thumb` | CPU rasteriser that renders a scene to an RGBA image with an automatic framing camera. |
| `mv-cli` | `mv-thumb` command: model file → PNG. |
| `mv-viewer` | `ModelViewer` app: winit window, wgpu renderer, egui overlay, orbit camera, updater, screenshot mode, `--register`. |
| `mv-basisu` | KTX2 / Basis Universal decoding: the official transcoder (vendored C++, see `crates/mv-basisu/vendor/NOTICE.md`) behind a small C shim. |
| `mv-shell-win` | `ModelViewerShell.dll`: Explorer thumbnail handler (COM `IThumbnailProvider`), plus the registry code the viewer uses for `--register`. |
| `mv-quicklook` | `libmv_quicklook.a`: C interface to the thumbnail renderer for the macOS Quick Look extension (`platform/macos/quicklook/`). |
| `xtask` | Packaging commands (`cargo xtask dist`, `cargo xtask notices`); not shipped. |

Design notes and roadmap: [docs/PLAN.md](docs/PLAN.md).

### Test models

`tests/models/` holds a few models from the Khronos
[glTF-Sample-Assets](https://github.com/KhronosGroup/glTF-Sample-Assets)
repository, each with its licence file, and FBX and USD cubes written by
`tests/models/Cube/make_cube.py`. See
[tests/models/README.md](tests/models/README.md).

### Status

CI runs formatting, clippy and the tests on Windows and macOS for every pull
request and push to `main`; the release workflow also builds the
installers and smoke-tests them as installed (renders, the Explorer
thumbnail through the shell, a self-update, the uninstaller, an all-users
install, Finder open and Quick Look). Not yet seen in normal use: Explorer thumbnails in
Explorer itself, interactive use on a Mac, the FBX and USD types on macOS,
and code signing.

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
