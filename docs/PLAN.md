# Model Viewer — plan

## Goal

A desktop viewer for 3D models: glTF 2.0 (`.glb`, `.gltf`), then FBX, USD
(`.usd`, `.usda`, `.usdc`, `.usdz`), MagicaVoxel (`.vox`), PLY and Gaussian
splats (`.ply`, `.splat`, `.spz`), converted on load to the same scene.

- Runs on Windows, macOS and Linux.
- Nothing for users to install: libraries are compiled into the binaries.
- Double-clicking a model in Explorer or Finder opens it in the viewer.
- Explorer and Finder show a rendered thumbnail of each model.
- The viewer supports the usual inspection: orbit, pan, zoom, frame, reset.

## Stack

| Part | Choice |
|---|---|
| Language | Rust (cargo workspace) |
| glTF parsing | `gltf` crate |
| Image decoding | `image` crate (PNG, JPEG, WebP); KTX2 via the Basis Universal transcoder (`mv-basisu`) |
| Mesh compression | `draco-core` (Draco), `meshopt` (meshoptimizer) |
| Maths | `glam` |
| Window | `winit` |
| GPU | `wgpu` (D3D12/Vulkan on Windows, Metal on macOS; no OpenGL backend), shaders in WGSL |
| UI overlay | `egui` |
| File dialog | `rfd` |
| Windows thumbnails | `cdylib` implementing `IThumbnailProvider` with the `windows` crate |
| macOS thumbnails | Quick Look thumbnail extension: small Swift shim calling a Rust static library through a C function |
| Thumbnail rendering | Own CPU rasteriser (`mv-thumb`), shared by every thumbnail path |

Why a CPU rasteriser for thumbnails: thumbnail handlers run inside Explorer's
isolated helper process or Quick Look's sandbox, where a GPU device is not
reliably available. A small z-buffer rasteriser with base colour textures,
simple lighting and supersampling renders a 256 px thumbnail well under a
second and behaves identically on every platform.

## Layout

```
crates/mv-core/       glTF → scene (meshes, materials, textures, transforms, bounds)
crates/mv-thumb/      CPU thumbnail renderer (+ size rules shared by both shells)
crates/mv-quicklook/  C interface to mv-thumb for the Quick Look extension
crates/mv-cli/        mv-thumb CLI: model → PNG, for testing and scripts
crates/mv-viewer/     viewer app: window, renderer, UI, screenshot mode
crates/mv-shell-win/  Explorer thumbnail DLL + registration (phase 4)
platform/macos/       Info.plist, Quick Look extension (Swift), bundle.sh (phase 5)
xtask/                packaging: cargo xtask dist | notices (phase 6)
tests/models/         Khronos sample models with their licences
```

## Viewer controls

- Left drag: orbit. Right or middle drag: pan. Wheel / pinch: zoom towards the cursor.
- `R`: reset the view. `F`: fly mode (WASD and the mouse) for large scenes.
- Toggles: wireframe, grid, normals view, background colour, lighting.
- Debug views: draw calls in stable colours, a materials list that
  highlights where each material is used, the skeleton.
- Info panel: file name, triangle/vertex/mesh/material/texture counts, bounds,
  glTF extensions used.
- Rendering: metallic-roughness PBR (base colour, normal, metallic-roughness,
  occlusion, emissive), one directional light plus ambient, alpha blend and
  mask, double-sided materials.

## Phases

1. **Scaffold** — repo, workspace, docs, sample models.
2. **Core + thumbnails** — loader, CPU renderer, `mv-thumb` CLI; check PNGs of
   every sample model.
3. **Viewer (Windows)** — wgpu renderer, camera, egui panel; open via argument,
   drag-and-drop and file dialog. A headless `--screenshot` mode renders the
   same frame to a PNG for checks.
4. **Windows shell integration** — thumbnail DLL; `ModelViewer.exe --register`
   / `--unregister` writes per-user (HKCU) keys for the file association;
   `--all-users` (administrator) writes them machine-wide (HKLM) together with
   the thumbnail handler, then notifies Explorer.
5. **macOS** — Metal build, `.app` bundle with `.glb`/`.gltf` document types,
   Finder open-file event, Quick Look thumbnail extension, ad-hoc signing.
6. **Packaging** — `cargo xtask dist`: Windows installer (Inno Setup, just
   me or all users), macOS disk image, each with a user README and
   generated third-party notices; optional Authenticode signing and macOS
   notarization; notes in `docs/packaging.md`.

Later: AVIF textures; image-based lighting; clearcoat and sheen; more formats
(OBJ, …); in-app gallery.

## Risks and limits

- **Windows ships an exe and a DLL.** Explorer loads thumbnail handlers only
  from a DLL.
- **Explorer thumbnails need one administrator step.** Explorer runs
  thumbnail handlers in an isolated `dllhost.exe` that does not find COM
  classes registered under HKCU (`REGDB_E_CLASSNOTREG`), and Explorer ignores
  a per-user `DisableProcessIsolation`. Observed on Windows 11 23H2: the same
  per-user registration works through the shell API in other processes but
  never in Explorer. So the file association is per user, and thumbnails are
  registered for all users (HKLM). An MSIX package could avoid this later.
- **`.gltf` with external files.** Explorer's isolated thumbnail process passes
  only a stream, and Quick Look's sandbox may block sibling files. `.glb` always
  works; `.gltf` with external buffers or images falls back to whatever it can
  load (untextured, or a placeholder).
- **macOS is built and tested in CI** (GitHub macOS runner), not on a
  developer's Mac; interactive checks are still open (`docs/macos.md`). The
  ad-hoc signed Quick Look extension loads there.
- **Finder open-file event.** `winit` does not expose `application:openURLs:`;
  it is added with `objc2` to winit's app delegate class at run time
  (`class_addMethod`), which depends on winit creating the delegate in
  `EventLoop::build` (true for 0.30). Recheck when upgrading winit.
- **Signing.** The Windows build is unsigned, so SmartScreen warns on other
  machines; that needs a certificate. The macOS build is signed and notarized.
