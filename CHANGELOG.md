# Release notes

What changed in each release of Model Viewer, newest first. Each
section is published as the release's notes on GitHub.

## Unreleased

### Changes

- The update offer in the status bar is now drawn by the code the other apps
  share. In a narrow window a long message is cut short, and its buttons stay
  in view.

## 0.11.0 (2026-12-22)

### New

- Themes: the palette button at the right of the status bar (at the top right
  in the web version) picks one of 20 light and dark themes, or matches the
  system, as in grit, periscope and winnow. The title bar follows, and on
  Windows the menu bar too. If you used Model Viewer before, it stays dark
  until you pick another.

### Changes

- The dark look is now GitHub Dark, the same as in the other apps, in place
  of Model Viewer's own.

## 0.10.3 (2026-12-13)

### Changes

- Ctrl (Cmd) with + and − sizes the UI the same way as grit, periscope and
  winnow: in 10% steps from 60% to 200%, and Ctrl+0 for 100%. The size is
  kept between runs, and the status bar shows it when it is not 100%; click
  it to put it back. In the web version the browser zooms the page.

## 0.10.2 (2026-12-12)

### Changes

- The version and the update offer are at the left of the status bar, as
  in grit, periscope and winnow.

## 0.10.1 (2026-12-12)

### Changes

- Updates work as in grit, periscope and winnow: a status bar along the
  bottom of the window shows the version and **Check for updates**, then
  **Update** and **What's new** for a new version, the download's progress,
  **Restart to update**, and **Try again** after a failure. The Updates
  dialog is gone.
- Model Viewer also checks every 6 hours while it is open.
  **Help → Check for updates** shows what it found in the bar.
- The **Skip** button and the **Check automatically** setting are gone.

## 0.10.0 (2026-12-11)

### Changes

- The Mac app is signed by Directive Games and notarized by Apple, so it
  opens without a warning. Its bundle identifier is now
  `io.github.directivegames.modelviewer`, so macOS sees it as a new app
  once: set Model Viewer as the default app for `.glb` and `.gltf` files
  again (in the app's macOS panel or Finder's Get Info), and its settings
  start afresh.
- The macOS version is for Apple silicon only: Intel Macs are no longer
  supported. The disk image is now `ModelViewer-VERSION-macos-arm64.dmg`,
  and Macs with Apple silicon update to it as before.
- Install in the Updates dialog now only downloads the new version and
  checks it; Restart now installs it, on every platform. The download is
  checked again just before it is installed.
- Only builds made by `cargo xtask dist` look for updates by themselves; a
  local `--release` build checks only when asked.
- Updates and packaging come from dg-app-kit, shared with grit and
  periscope. For developers: the Windows signing variable is now
  `MODELVIEWER_SIGN` (was `MV_SIGN`), and notarization uses `APPLE_ID`,
  `APPLE_TEAM_ID` and `APPLE_APP_SPECIFIC_PASSWORD` instead of a notarytool
  profile.

## 0.9.1 (2026-12-04)

### Fixes

- glTF files that contain an empty scene (as Blender exports them when a
  file has an extra scene with nothing in it) now open, in the app, the
  web version and as thumbnails, instead of failing with "missing field
  `nodes`".

## 0.9.0 (2026-12-01)

Gaussian splats, PLY files, fly mode and a new icon.

![Inside a Gaussian splat capture of a library (one of World Labs' example worlds), in fly mode](https://raw.githubusercontent.com/directivegames/model-viewer/a74736a9d2bea84e96cac85828a0bd78826ba06f/docs/images/splats.png)

### New

- **Gaussian splats:** captures from Gaussian splatting tools and scanning
  apps (World Labs Marble, Polycam, Scaniverse, Luma, SuperSplat) open as
  `.ply`, compressed `.ply`, `.splat` and `.spz`, with their
  view-dependent colour, in the app, the web version and as thumbnails in
  Explorer, Finder and Linux file managers. Captures of millions of
  splats load in well under a second and turn smoothly.
- **PLY meshes and point clouds** open too, with their vertex colours.
- **Fly mode** for large scenes: press **F** or click **Fly** in the bar at
  the top, then move with **W A S D**, go down and up with **Q** and **E**,
  and look around with the mouse (hold **Shift** to go faster; the wheel
  sets the speed). **F** or **Esc** goes back to orbiting.

### Changes

- A new app icon:

  <img src="https://raw.githubusercontent.com/directivegames/model-viewer/a74736a9d2bea84e96cac85828a0bd78826ba06f/assets/icon/icon-256.png" width="128" alt="The new Model Viewer icon">

- **F** now turns fly mode on and off instead of framing the model, and
  double-clicking the view no longer frames it. **R** (or Home) still
  brings back the starting view.

## 0.8.0 (2026-12-01)

MagicaVoxel models, and a faster start.

### New

- **MagicaVoxel `.vox` files** open like any other model, with thumbnails
  in Explorer, Finder and Linux file managers, and in the web version.
  The scene is arranged as in MagicaVoxel, with its colours and its metal,
  glass and glowing materials; one voxel is one metre. Animated models
  show their first frame.

### Changes

- **Faster start:** the window shows the model about twice as fast as
  before (around 0.7 s instead of 1.3 s on a Windows laptop).
- The window title shows the version, as in "Model Viewer 0.8.0".

## 0.7.0 (2026-11-30)

Model Viewer in your browser, and dropping models on Linux.

### New

- **Model Viewer on the web** (preview): open
  <https://directivegames.github.io/model-viewer/> in a browser with
  WebGPU (current Chrome, Edge or Safari) to look at a model without
  installing anything. Drop a model or its whole folder on the page, open
  files with Ctrl+O, or a link with Ctrl+L. glTF (with Draco, meshopt and
  KTX2), FBX and USD open as in the app, with their textures. Copy View
  puts the view on the clipboard and Save View downloads it. Add
  `?url=<link>` to the page's address to open a model straight away and
  share it.

### Changes

- The axis gizmo is always shown in the corner; its toggle is gone from
  the view bar.

### Fixes

- **Linux:** models dropped on the window on a Wayland desktop now open
  (the window opens through XWayland when it can).

## 0.6.0 (2026-11-30)

Linux support, click-to-inspect, image-based lighting and a batch of tools
for checking models.

### New

- **Linux.** A `.tar.gz` for x64 Linux (glibc 2.35 or later, Vulkan
  drivers): unpack it and run `./install.sh` for yourself or
  `sudo ./install.sh` for everyone. It adds a menu entry, the file types
  and thumbnails in GNOME Files, Nemo, Caja, Thunar and PCManFM (GNOME
  Files needs the install for everyone). The window works on Wayland and
  X11, with a menu bar inside it; Ctrl+Q quits.
- **Click to inspect.** Click a part of the model to highlight it and see
  its node, mesh, material and triangle count. Esc clears the selection.
- **Node hierarchy.** A Nodes card shows the model's node tree; selecting a
  node highlights everything under it. Up and Down move through the tree,
  Left and Right close and open nodes.
- **Reload on change.** When the file changes on disk (say you export it
  again), the model reloads and keeps your view. F5 reloads by hand.
- **Image-based lighting.** Models are lit by a studio environment, or by
  an `.hdr` image of your own, shown behind the model. Choose it next to
  the background colour on the view bar; an exposure slider in the View
  card makes the image brighter or darker.
- **Lights and cameras from glTF files.** Turn on the file's own lights
  (`KHR_lights_punctual`) in the View card, and look through its cameras
  with C or the Camera list.
- **UV checker** shading (key 4) shows stretched or flipped UVs.
- **Checks.** A Checks card lists problems with the loaded model (invalid
  positions, normals or UVs, triangles with no area, skin weights that do
  not add up, normal maps without tangents, very large textures, unused
  images and more), with a hint on why each matters, and what loading
  warned about.
- **Textures view:** show one channel (R, G, B or A), draw the UV layout
  over the texture, and see each texture's memory. Unnamed textures are
  named after their files.
- **Save View** as a PNG (Ctrl+S, Cmd+S), also with a transparent
  background (Ctrl+Shift+S).
- **Open Recent** in the File menu, also listed on the empty window.
- **Links:** drag a link from your browser onto the window (Windows), or
  drop a `.url` or `.webloc` shortcut. FBX and USD models opened from a
  link now bring their textures from beside them.
- **USD skinning and animation:** skeletons, skinned meshes, skeletal
  animation and moving objects play like glTF and FBX ones.

### Changes

- The view bar wraps onto a second row when the window is narrow.

## 0.5.0 (2026-11-29)

### New

- **Textures view (T).** A list of the images the materials use, with a
  thumbnail, size and slot (base colour, normal, ...). Pick one to see it
  at the lower left of the view and highlight the parts that use it.

### Changes

- The materials, textures and draw call views are one setting: one view
  at a time.

## 0.4.0 (2026-11-29)

### New

- **Open models from links.** File > Open URL (Ctrl+L, Cmd+L) opens a
  `.glb`, `.gltf`, `.fbx` or `.usdz` from the web; a link already on the
  clipboard is filled in, and GitHub file pages work too. A `.gltf` brings
  its buffers and images with it.
- **Materials view (M):** each material with its colour and draw count;
  pick one to highlight where it is used, with hidden parts shown
  see-through.
- **Draw calls view (D):** each draw call in its own colour.
- **Skeleton overlay (B):** off, bones, or bones with joint names, posed
  with the animation. Files that hold only an animation open too, shown as
  their skeleton.
- **Install for all users or just you.** The Windows installer asks;
  installing for all users goes into Program Files and turns on
  thumbnails for everyone.

### Changes

- Releases ship only the installers (Windows setup, macOS disk image); the
  zips are gone, and updates download the installer.
- The uninstaller no longer leaves the install folder behind when Explorer
  still has an old thumbnail handler loaded.

### Upgrading

- Copies of 0.3.0 and earlier look for the zips and cannot update to this
  release by themselves: download and run the installer once.

## 0.3.0 (2026-11-29)

### New

- **FBX and USD.** Opens FBX (binary and ASCII, with skinning, blend shapes
  and animation) and USD (`.usd`, `.usda`, `.usdc`, `.usdz`, with
  UsdPreviewSurface materials), with thumbnails in Explorer (and FBX in
  Finder).
- **A Windows installer and a macOS disk image**, alongside the zips.
- **Copy View** (Ctrl+C, Cmd+C) puts the 3D view on the clipboard as an
  image.

### Changes

- The key light stays fixed in the world, so orbiting moves the camera
  around a still light and shadows stay put.
- Frame, Reset and the gizmo's axis views glide to the new view instead of
  jumping.
- Model Viewer checks for updates at every start, not once a day.

## 0.2.0 (2026-11-29)

### New

- **Updates from GitHub.** Model Viewer offers new releases and installs
  them; check from Help > Check for updates.
- **Shadows** from the key light (S).
- **A menu bar** on Windows and macOS.
- A redesigned details panel, a timeline bar for animations (step frames
  with Left and Right) and an axis gizmo.
- The view settings, window position and size are remembered between
  runs.
- A vsync toggle (V).
- macOS: a Finder section to check and set the default app for models.

## 0.1.0 (2026-11-29)

The first release.

- A glTF 2.0 viewer for Windows and macOS: orbit, pan and zoom, a stats
  overlay, and animation with skinning and morph targets.
- The common glTF extensions: Draco and meshopt compression, KTX2/Basis
  and WebP textures, and most material extensions.
- Thumbnails in Explorer and Quick Look, and opening models from
  Explorer and Finder.
