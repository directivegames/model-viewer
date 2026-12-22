# model-viewer

Rust cargo workspace for a 3D model viewer (glTF, FBX, USD) with
Explorer/Finder thumbnails.
Design and roadmap: `docs/PLAN.md`. Build, checks and tools:
`docs/development.md`. Architecture overview: `docs/architecture.html`
(one self-contained page; keep it in step when a crate's job, a module's
place or the startup or frame order changes). `README.md` is for end users: short, with
screenshots (`docs/images/`, made with `--screenshot`, commands in
`docs/development.md`); developer detail goes in `docs/`.

- Default branch: `main`. Commit and push straight to `main`; do not create
  feature branches or pull requests unless the user asks for one.
- Run `cargo fmt --all`, `cargo clippy --workspace --all-targets` and
  `cargo test --workspace` before committing. CI (`.github/workflows/ci.yml`)
  runs the same on Windows, macOS and Linux for every pull request and push to
  main, with clippy warnings as errors; pull requests that touch packaging
  or platform code also run the release build and smoke tests
  (`release.yml`, no release).
- Every new feature ships on the desktop and in the web version alike, by
  default: implement, build (clippy for `wasm32-unknown-unknown`) and check
  both, unless the browser makes it technically impossible (as with
  Explorer registration or the updater). Then say so in the change: gate
  the code with `cfg(target_arch = "wasm32")`, hide what cannot work there
  in the web UI, and list the gap under "What the web version does not do"
  in `docs/development.md`.
- `mv-core` and `mv-thumb` must stay platform-independent: no windowing, GPU or
  OS APIs. Platform code goes in `mv-viewer`, `mv-shell-win` and
  `platform/macos/`.
- Code that runs inside Explorer or Quick Look (the thumbnail paths) must never
  panic across an FFI boundary: catch errors and return a failure code, and
  run parsing and rendering under `guard` (`catch_unwind`) in
  `mv-shell-win/src/provider.rs`. This needs `panic = "unwind"`, which the
  release profile keeps; do not switch it to `abort`.
- Check the thumbnail DLL through the real shell with
  `cargo run --release -p mv-shell-win --example shell_thumbnail -- <model> <out.png>`
  (needs `ModelViewer --register --all-users`, run as administrator). An empty
  `%LOCALAPPDATA%\ModelViewer\shell.log` turns on the handler's log (not
  written from Explorer's isolated process; unit tests also write to it). While
  Explorer or `dllhost.exe` has the DLL loaded, rebuilding it fails (file in
  use); close the folder windows showing models or wait for it to unload.
- `--register` and `--unregister` change the user's registry; `--all-users`
  changes it for every user. Do not run them for tests without asking.
- Building needs a C/C++ compiler: `mv-basisu` compiles the vendored Basis
  Universal transcoder and zstd (`crates/mv-basisu/vendor/`, unmodified; see
  its `NOTICE.md`) and `meshopt` compiles meshoptimizer. No libclang/bindgen.
- To check loader coverage on a folder of models, run
  `cargo run --release -p mv-core --example survey -- <folder>...`; it groups
  load errors and warnings, and the findings of `mv_core::check` (the
  Checks card: format-independent checks on the loaded scene). Supported glTF extensions are listed in
  `crates/mv-core/src/extensions.rs` (keep it and the table in
  `docs/formats.md` in step).
- File formats: `mv-core` loads glTF (`load.rs`), FBX (`fbx.rs`, through the
  ufbx C library), USD (`usd.rs`, through the pure-Rust `openusd`, with UsdSkel skinning and
  animation from `openusd-schemas`), MagicaVoxel `.vox` (`vox.rs`, own
  parser and greedy mesher), PLY (`ply.rs`: meshes, point clouds and
  Gaussian splats) and the splat formats `.splat` and `.spz` (`splat.rs`,
  `spz.rs`) into
  the same `Scene`. Splats live in `Scene::splats`: the viewer draws them
  with `splats.rs` and `splat.wgsl` (sorted on a worker thread, in the
  browser right away), thumbnails with `mv-thumb/src/splat.rs`. A new file extension goes in `mv_core::FILE_EXTENSIONS`,
  `mv-shell-win`'s `register::FILE_TYPES` (a test keeps them equal), the
  macOS `Info.plist` types (and the Quick Look extension's) and `macos.rs`,
  the Linux MIME types (`platform/linux/*.xml`, `.desktop`, `.thumbnailer`),
  the open dialog, `remote.rs` (link sniffing), the README, the platform
  READMEs and `docs/formats.md`.
  `tests/models/Cube/make_cube.py` writes the FBX and USD test models,
  `tests/models/Voxels/make_vox.py` the `.vox` ones,
  `tests/models/Splats/make_splats.py` the splat and PLY ones.
  A file with animations but no meshes loads only with
  `LoadOptions::animation_only` (the viewer and thumbnails set it); the
  viewer shows its node hierarchy as the skeleton (`skeleton.rs`) and
  thumbnails draw it as bone shapes (`mv-thumb/src/skeleton.rs`).
- The app icon master is `assets/icon/icon.png`. Run `assets/icon/make_icon.py`
  (Pillow) to regenerate the committed `icon-256.png`, `ModelViewer.ico` and
  `ModelViewer.icns` (macOS bundle). The exe embeds
  the `.ico` through `crates/mv-viewer/build.rs` (winresource, rc.exe).
- UI code is in `crates/mv-viewer/src/ui/` (`style.rs` spacing, and what each of the theme's colours is used for,
  `widgets.rs` cards/switches/key toggles/chips, `panel.rs`, `viewbar.rs`,
  `timeline.rs`, `gizmo.rs`). The themes and the button that picks one are
  `dg-ui`'s (`egui_theme`, `egui_theme_button`), shared with the other apps.
  Take colours from `style::look(ctx)`, not fixed ones, except for marks
  drawn straight on the 3D view, and check UI changes in a light theme too.
  The native menu bar is `src/menu.rs` (muda).
  On Windows `drop_win.rs` replaces winit's drop target on the window
  (files and links dragged from a browser arrive as `UserEvent::Open`).
  Keyboard shortcuts and menu items both go through `command.rs` and
  `App::run_command`, so add a new command there, not in one of them. On
  Windows the menu only displays shortcuts (the app handles keys); on macOS
  menu shortcuts act by themselves, so the app must not also handle them
  (it leaves Cmd+O to the menu).
  egui's default fonts lack many symbols (→, ▶, ⏸, ⚠, ⌘ render as boxes):
  draw icons with shapes or use plain text, and check new text in a
  `--screenshot`. Overlay areas use `fade_in(false)` so screenshots match
  the window.
- The window redraws every frame, paced by vsync unless the user turns it
  off (`V`, `Settings::vsync`, applied in `State::redraw`), and pauses
  while minimized or hidden so it does not spin (`State::request_next_frame`
  in `app.rs`). Something that changes the view does not need its own
  repaint request.
- macOS (`platform/macos/`, `crates/mv-viewer/src/macos.rs`,
  `crates/mv-quicklook`) is built and smoke-tested by the release workflow
  on a GitHub macOS runner (run it by hand to check a change), and was also
  run on a real Mac; `docs/macos.md` has the checklist. On a Mac, look up the
  Quick Look extension with `pluginkit -m -v -i <bundle id>.thumbnail`
  (`-p com.apple.quicklook.thumbnail` lists nothing on macOS 27).
  From Windows, type-check it with the
  `aarch64-apple-darwin` target and a stand-in C/C++ compiler (cc-rs needs
  one; nothing is linked): build a tiny program that creates every `-o`
  output and `.a` file empty, point `CC_aarch64_apple_darwin`,
  `CXX_aarch64_apple_darwin`, `AR_aarch64_apple_darwin` at it, set `SDKROOT`
  to any directory, then
  `cargo clippy --workspace --all-targets --target aarch64-apple-darwin`.
- Linux (`platform/linux/`: `install.sh`, menu entry, file types,
  `.thumbnailer`; `crates/mv-viewer/src/thumbnail.rs`, `ui/menubar.rs`) is
  built and smoke-tested by the release workflow on `ubuntu-22.04` (the
  glibc baseline). The window needs Vulkan (no OpenGL backend: the shaders
  use storage buffers); thumbnails (`--thumbnail`) are drawn on the CPU and
  must keep working without a GPU or display (a test runs them in a bare
  container). From Windows, build in WSL and test with Docker (see
  `docs/packaging.md`). Mark new shell scripts executable in git
  (`git update-index --chmod=+x`).
- Web version (prototype, not released): `mv-viewer` builds for
  `wasm32-unknown-unknown` with WebGPU; `src/web.rs` replaces `app.rs` (and
  the modules it gates out with `cfg(not(target_arch = "wasm32"))`), and
  shares `input.rs` (mouse and keys) and `Viewer::run_command` with the
  desktop app, so put input and view commands there, not in `app.rs`.
  On wasm32, ufbx and meshoptimizer are compiled by clang without a C
  library (flags in `.cargo/config.toml`, ufbx's libc functions in
  `mv-core/src/ufbx_libc.rs`), and `mv-basisu` uses the pure-Rust `basisu`
  crate. Models get the files they refer to from memory
  (`mv_core::load_slice_with_files`). `cargo xtask web` builds
  `target/web/` (needs clang with llvm-ar, and wasm-bindgen-cli of the
  Cargo.lock version; on Windows without LLVM, build in WSL); CI runs clippy on it, and
  `.github/workflows/web.yml` publishes it on GitHub Pages from every push
  to `main` that touches the viewer.
  Use `web_time::Instant` in shared code (std's panics in the browser).
  See `docs/development.md`.
- Releases: pushing a `v<version>` tag runs `.github/workflows/release.yml`
  (the Windows installer, the macOS disk image and the Linux `.tar.gz`,
  GitHub release; no zips); the tag must match the Cargo.toml version.
  Every release needs release notes: a `## <version> (<date>)` section in
  `CHANGELOG.md` (newest first), written for end users like the README
  (`### New`, `### Changes`, `### Fixes`, `### Upgrading` as needed; what
  a user can see or do, not internals). The release workflow publishes
  that section as the GitHub release's notes, above the downloads, and
  fails the tag without it (dg-app-kit's `check-version` and
  `publish-release` actions). Write the section before tagging, from
  `git log v<previous>..HEAD`; when a published release's notes change,
  update them with
  `gh release edit v<version> --notes-file`. Installers:
  `cargo xtask dist` (see `docs/packaging.md`; the Windows installer needs
  Inno Setup 6, script `platform/windows/installer.iss`, just-me or
  all-users install; `--no-installer` only stages the files). It builds into
  `target/dist/build/`, not `target/release/`. It regenerates
  `THIRD-PARTY-NOTICES.txt` from `Cargo.lock`; after adding a dependency,
  check that its licence appears (`cargo xtask notices`). User-facing
  instructions (installed next to the app, on the disk image) are
  `platform/windows/README.txt`, `platform/macos/README.txt` and
  `platform/linux/README.txt`; keep them in step with the UI and controls.
  The project is MIT OR Apache-2.0 (`LICENSE-MIT`, `LICENSE-APACHE`, the
  workspace `license` field); every crate uses `license.workspace = true`.
  Check that a new dependency's licence is compatible with shipping it.
- Updates (`crates/mv-viewer/src/update/` and the status bar in
  `ui/updates.rs`, with `dg-update` from
  [dg-app-kit](https://github.com/directivegames/dg-app-kit), shared with
  grit, periscope and winnow; its `Updater` says what the bar shows at
  each step, so change the wording there): the app downloads the release installer whose name
  ends in its platform suffix (setup exe, disk image, tarball) and checks
  `SHA256SUMS.txt` (`docs/packaging.md` lists the contract); a restart
  checks it again and installs it. On Windows only copies the installer
  put in place update, by running the new setup silently; on Linux only
  copies `install.sh` put in place, by running the new one. `app-spec.rs`
  holds the release names, bundle and AppId: do not change them, or the
  installer's command line, without keeping the old ones working.
  `cargo xtask dist` and `notices` are `dg-dist`'s. Test against the real latest release with an
  installed copy and `MODELVIEWER_FAKE_VERSION=0.0.1` (and `APPDATA`/`HOME`
  pointed at a scratch folder); never run `--update` on a copy you need.
- Links (`http(s)://`) open like files: `remote.rs` downloads the model
  (and a `.gltf`'s buffers and images, with their URIs rewritten to the
  local copies) into a temporary folder that is deleted after loading; a
  URL travels through the app as a `Path` (`remote::as_url`). `mv-core`
  stays offline.
- Keep the dependency list small; every new crate is compiled into shipped
  binaries. Prefer `default-features = false` and enable only what is used.
- Test models in `tests/models/` keep their upstream licence files. Add new
  ones to `tests/models/README.md`.
- To check thumbnail output, render every test model with
  `cargo run --release -p mv-cli -- <model> <out.png>` and look at the images.
- To check viewer rendering or UI changes without a window, use
  `ModelViewer --screenshot <out.png> [--no-ui] [--theme <name>] [--shading normals] [--wireframe] [--draw-calls] [--materials] [--material <n>] [--textures] [--texture <n>] [--skeleton bones|names] [--click <x>,<y>] [--node <n>] [--channel <c>] [--uv] <model>`
  and look at the images. It needs a GPU (or a software adapter).
- Image-based lighting (`crates/mv-viewer/src/env.rs`): the built-in studio
  environment or a loaded `.hdr` is prepared on the CPU (reflection levels
  blurred with GGX, nine SH coefficients for diffuse light, the split-sum
  BRDF table) and bound with the shadow map in group 3.
- `crates/mv-viewer/src/shader.wgsl` is validated by a unit test with `naga`;
  keep that test passing. Uniform structs in `renderer.rs` must match the WGSL
  layouts field for field.
- Release builds of `ModelViewer` use the Windows GUI subsystem: stdout and
  stderr are only visible when redirected. Never show a blocking dialog in a
  command-line mode.
