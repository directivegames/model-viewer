# Development

How to build, check and package Model Viewer. For using it, see the
[README](../README.md). How the parts fit together (crates, loading,
rendering, platforms, thumbnails, the web version): [architecture.html](architecture.html),
an illustrated page to open in a browser. Design notes and roadmap: [PLAN.md](PLAN.md).
Packaging and releases: [packaging.md](packaging.md). macOS bundle and
checklist: [macos.md](macos.md).

## Editor

`model-viewer.code-workspace` sets up VS Code:
- rust-analyzer runs clippy, in its own target folder;
- format on save, with LF line endings;
- tasks for building, the pre-commit checks, screenshots, thumbnails, the web build and installers;
- CodeLLDB debug configurations for the viewer and the `mv-core` tests;
- recommended extensions.

## Build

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
  with the Quick Look extension; see [macos.md](macos.md).
- Release installers (binaries, user README, third-party notices, optional
  signing and notarization): `cargo xtask dist`; see
  [packaging.md](packaging.md). Pushing a `v<version>` tag builds them on
  GitHub and publishes the release.

Before committing, run `cargo fmt --all`, `cargo clippy --workspace
--all-targets` and `cargo test --workspace`.

The colour themes and the button that picks one come from `dg-ui` in
[dg-app-kit](https://github.com/directivegames/dg-app-kit), with its `egui`
feature. Until a version with that feature is on crates.io, the
`[patch.crates-io]` lines in `Cargo.toml` take it from `../dg-app-kit`, so
dg-app-kit must be checked out beside this repository. CI cannot build this:
publish dg-ui first, then remove those lines and raise the version.

## Command line

```sh
ModelViewer [model | https://…]         # open the viewer, with a file or link
ModelViewer --register [--all-users]    # file types (and, for all users, thumbnails)
ModelViewer --unregister [--all-users]
ModelViewer --update                    # install the latest release
ModelViewer --version
```

`--register` and `--unregister` change the registry (`--all-users` for every
user, run as administrator); see [Explorer integration](#explorer-integration).

### Screenshot mode

Renders one frame (scene and UI) to a PNG without opening a window, for
checking rendering changes and for documentation (the README's images are
made this way). It uses the default view settings, not the saved ones, and the
GitHub Dark theme unless `--theme` names another. The model can be a link (see
[formats.md](formats.md#models-on-the-web)); in Git Bash, set
`MSYS_ARG_CONV_EXCL="*"` if arguments get mangled.

```sh
ModelViewer --screenshot out.png [--size 1280x800] [--no-ui] \
    [--theme <name>] \
    [--shading shaded|base|normals|uv] [--wireframe] [--draw-calls] \
    [--materials] [--material <n>] [--textures] [--texture <n>] \
    [--skeleton bones|names] \
    [--yaw 35] [--pitch 20] [--fly] [--animation <n|none>] [--time <s>] \
    [--click <x>,<y>] [--node <n>] [--channel rgba|rgb|r|g|b|a] [--uv]     [--transparent] [--camera <n>] [--file-lights]     [--environment studio|none|<file.hdr>] [--exposure <ev>] model.glb
```

The README images are 1440×810:

```sh
ModelViewer --screenshot docs/images/viewer.png --size 1440x810 tests/models/DamagedHelmet/glTF-Binary/DamagedHelmet.glb
ModelViewer --screenshot docs/images/materials.png --size 1440x810 --material 2 tests/models/AlphaBlendModeTest/glTF-Binary/AlphaBlendModeTest.glb
ModelViewer --screenshot docs/images/textures.png --size 1440x810 --texture 3 tests/models/AlphaBlendModeTest/glTF-Binary/AlphaBlendModeTest.glb
ModelViewer --screenshot docs/images/inspect.png --size 1440x810 --click 560,420 tests/models/AlphaBlendModeTest/glTF-Binary/AlphaBlendModeTest.glb
ModelViewer --screenshot docs/images/uv-checker.png --size 1440x810 --shading uv tests/models/DamagedHelmet/glTF-Binary/DamagedHelmet.glb
ModelViewer --screenshot docs/images/draw-calls.png --size 1440x810 --draw-calls --yaw 20 tests/models/AlphaBlendModeTest/glTF-Binary/AlphaBlendModeTest.glb
ModelViewer --screenshot docs/images/splats.png --size 1440x810 --fly --yaw 180 --pitch 0 https://wlt-ai-cdn.art/example_exports/elegant_library_with_fireplace/elegant_library_with_fireplace_2m.spz
```

`--fly` takes the shot in fly mode from the middle of the model, looking
along `--yaw` and `--pitch`: the way to show a captured room from inside.
The splat image is one of World Labs' example worlds.

`skeleton.png` shows CesiumMan (from glTF-Sample-Assets) with its meshes
removed, at `--skeleton names --time 0.6`.

### Thumbnail CLI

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

# Load every model under some folders and group the errors, warnings and
# check findings (mv_core::check).
cargo run --release -p mv-core --example survey -- <folder>...
```

## Explorer integration

- `--register` makes Model Viewer the program for model files (`.glb`,
  `.gltf`, `.fbx`, `.usd`, `.usda`, `.usdc`, `.usdz`) for the current user,
  adds it to "Open with", and lists it in Settings → Apps → Default apps.
- `--register --all-users` does the same for every user and turns on
  Explorer thumbnails (`ModelViewerShell.dll`, which must stay next to the
  exe). Explorer runs thumbnail handlers in an isolated process that only
  finds handlers registered for all users, hence administrator rights.
- `--unregister` removes what `--register` wrote in that scope and restores
  the values it replaced.
- Windows does not let programs make themselves the default app; the user
  picks it in Default apps or with Open with → Always.
- **Troubleshooting.** Create an empty file
  `%LOCALAPPDATA%\ModelViewer\shell.log` and the handler logs each call
  (process, file, result, time) from processes allowed to write there.
  Explorer's isolated thumbnail process did not write to it in testing; use
  the `shell_thumbnail` check above instead. Delete the file to stop
  logging.

## Updates

The updater (`dg_update::Updater` from
[dg-app-kit](https://github.com/directivegames/dg-app-kit), shared with
grit, periscope and winnow; `crates/mv-viewer/src/update/` holds the spec)
asks GitHub for the latest release at start, every 6 hours and on Help →
Check for updates. The status bar along the bottom of the window
(`ui/updates.rs`, as in the other apps) draws what it says at each step. **Update** downloads the
installer for this platform and checks it against the release's
`SHA256SUMS.txt`. **Restart to update** checks it again and installs it: on
Windows only a copy the installer put in place updates itself (the new
setup runs silently and starts the app with the same model); on macOS the
app bundle is replaced from the disk image; on Linux the new `install.sh`
runs. Only builds made by `cargo xtask dist` (which sets
`MODELVIEWER_DIST`) check by themselves; other builds check only on demand
(or with `MODELVIEWER_CHECK_UPDATES` set), and a copy that cannot update
itself links to the release page.
`app-spec.rs` holds the release names the updater and `cargo xtask dist`
share; dg-app-kit's README says how to try a change to the kit here before
it is published. [packaging.md](packaging.md) lists the
asset names and command lines the updater depends on.

To test it, use an installed copy with `MODELVIEWER_FAKE_VERSION=0.0.1`
(and `APPDATA` / `HOME` pointed at a scratch folder); never run `--update`
on a copy you need.

## Web version (prototype)

`mv-viewer` also builds for `wasm32-unknown-unknown` and runs in a browser
with WebGPU (current Chrome, Edge and Safari; Firefox on Windows). It shares
the renderer, the viewer, the UI and the input handling (`input.rs`) with the
desktop app; `src/web.rs` replaces `app.rs`. Build it with:

```powershell
rustup target add wasm32-unknown-unknown
cargo install wasm-bindgen-cli --version <wasm-bindgen's version in Cargo.lock> --locked
cargo xtask web
```

It also needs clang and `llvm-ar` (LLVM; on Windows the LLVM installer,
on Linux the `clang` and `llvm` packages): the C/C++ libraries are compiled
for wasm32 without a C library.

- **ufbx** (FBX) is compiled with `UFBX_NO_LIBC` and `UFBX_NO_STDIO`
  (`.cargo/config.toml`). The memory, string and math functions it then
  calls are in `crates/mv-core/src/ufbx_libc.rs`.
- **meshoptimizer** (the `meshopt` crate) brings its own stand-in headers.
  The math functions they lack are mapped to clang builtins in
  `.cargo/config.toml`.
- **KTX2** decodes with the pure-Rust port of the Basis Universal
  transcoder (the `basisu` crate) instead of the vendored C++, which needs
  a C++ library. A test compares the two on every `.ktx2` file under
  `MV_KTX2_DIR`; no KTX2 files are checked in.

This writes `target/web/`: `index.html` (from `platform/web/`),
`ModelViewer.js` and `ModelViewer_bg.wasm`. Serve the folder over HTTP (a
`file://` page cannot load the WebAssembly), for example with
`python -m http.server -d target/web`, and open it. `?url=<link>` in the
page's address opens a model at start, and the page puts the open link
there, so the address can be shared.

Files arrive as bytes, and `mv-core` takes the files a model refers to from
memory (`load_slice_with_files`):

- A dropped folder is walked (`webkitGetAsEntry`), and the model least
  deep in it opens with the files beside it.
- Several picked or dropped files work the same way, matched by name.
- A link's files are fetched from beside it: a `.gltf`'s buffers and
  images up front (`referenced_files`), and FBX and USD textures once a
  first load reports them missing. The site must allow other pages to read
  its files (CORS).

Copy View writes a PNG to the browser's clipboard. Save View downloads one.
Both read the view back from the GPU asynchronously (`readback.rs`).

What the web version does not do:

- **Updates, reload on change, file thumbnails.**
- **Threads.** Loading and preparing the environment run on the page's
  one thread between frames (the environment's GGX blur takes a moment at
  start). Threads would need cross-origin isolation headers, which GitHub
  Pages cannot send.

Settings, the theme and recent links are kept in the browser's local storage. CI runs
clippy on the wasm32 build, and `.github/workflows/web.yml` builds it and
publishes it on GitHub Pages
(<https://directivegames.github.io/model-viewer/>) for every push to `main`
that touches the viewer (or by hand from the Actions tab).

## Crates

| Crate | What it is |
|---|---|
| `mv-core` | Loads glTF, FBX, USD, MagicaVoxel `.vox`, PLY and Gaussian splats (`.ply`, `.splat`, `.spz`) into one render-ready scene (meshes, instances, materials, decoded textures, animation, splats, bounds). |
| `mv-thumb` | CPU rasteriser that renders a scene to an RGBA image with an automatic framing camera. |
| `mv-cli` | `mv-thumb` command: model file → PNG. |
| `mv-viewer` | `ModelViewer` app: winit window, wgpu renderer, egui overlay, orbit camera, updater, screenshot mode, `--register`. |
| `mv-basisu` | KTX2 / Basis Universal decoding: the official transcoder (vendored C++, see `crates/mv-basisu/vendor/NOTICE.md`) behind a small C shim; in the web version, its pure-Rust port (the `basisu` crate). |
| `mv-shell-win` | `ModelViewerShell.dll`: Explorer thumbnail handler (COM `IThumbnailProvider`), plus the registry code the viewer uses for `--register`. |
| `mv-quicklook` | `libmv_quicklook.a`: C interface to the thumbnail renderer for the macOS Quick Look extension (`platform/macos/quicklook/`). |
| `xtask` | Packaging commands (`cargo xtask dist`, `cargo xtask notices`, `cargo xtask web`); not shipped. |

Supported glTF extensions are listed in `crates/mv-core/src/extensions.rs`;
keep it and the table in [formats.md](formats.md) in step.

## Test models

`tests/models/` holds a few models from the Khronos
[glTF-Sample-Assets](https://github.com/KhronosGroup/glTF-Sample-Assets)
repository, each with its licence file, and FBX and USD cubes written by
`tests/models/Cube/make_cube.py`. See
[tests/models/README.md](../tests/models/README.md).

## Status

CI runs formatting, clippy and the tests on Windows, macOS and Linux for every pull
request and push to `main`; the release workflow also builds the
installers and smoke-tests them as installed (renders, the Explorer
thumbnail through the shell, a self-update, the uninstaller, an all-users
install, Finder open and Quick Look). Not yet seen in normal use: Explorer
thumbnails in Explorer itself, interactive use on a Mac, the FBX and USD
types on macOS, and code signing.

## Contributing and licences

Unless you state otherwise, any contribution you submit for inclusion is
dual-licensed under MIT or Apache-2.0, without additional terms.

Third-party code keeps its own licence: the vendored Basis Universal
transcoder and zstd (`crates/mv-basisu/vendor/NOTICE.md`), the crates in
`Cargo.lock` (`cargo xtask notices` lists them), and the test models
(`tests/models/README.md`; not shipped).
