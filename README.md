# Model Viewer

[![CI](https://github.com/directivegames/model-viewer/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/directivegames/model-viewer/actions/workflows/ci.yml?query=branch%3Amain)
[![Release](https://github.com/directivegames/model-viewer/actions/workflows/release.yml/badge.svg?event=push)](https://github.com/directivegames/model-viewer/actions/workflows/release.yml?query=event%3Apush)
[![Web version](https://github.com/directivegames/model-viewer/actions/workflows/web.yml/badge.svg?branch=main)](https://github.com/directivegames/model-viewer/actions/workflows/web.yml?query=branch%3Amain)

A fast, free 3D model viewer for Windows, macOS and Linux, with model
thumbnails in Explorer, Finder and Linux file managers. Opens **glTF** (`.glb`, `.gltf`), **FBX**, **USD**
(`.usd`, `.usda`, `.usdc`, `.usdz`), **MagicaVoxel** (`.vox`), **PLY** and
**Gaussian splats** (`.ply`, `.splat`, `.spz`).

**Try it in your browser:** <https://directivegames.github.io/model-viewer/>
(a preview; needs a browser with WebGPU, such as current Chrome, Edge or
Safari). Drop a model or its folder on the page, or add `?url=<link>` to
the address.

![Model Viewer showing the DamagedHelmet model](docs/images/viewer.png)

## Download

Get the latest version from the
[releases page](https://github.com/directivegames/model-viewer/releases).

| | |
|---|---|
| **Windows** | Run `ModelViewer-<version>-windows-x64-setup.exe`. Install just for you, or for all users. |
| **macOS** (Apple silicon; Intel Macs are not supported) | Open `ModelViewer-<version>-macos-arm64.dmg` and drag Model Viewer to Applications. |
| **Linux** | Unpack `ModelViewer-<version>-linux-x64.tar.gz` and run `./install.sh` (just for you) or `sudo ./install.sh` (for everyone). Needs Vulkan graphics drivers and glibc 2.35 or later (Ubuntu 22.04, Debian 12, Fedora 36 or newer). |

The Mac app is signed by Directive Games and notarized by Apple. The Windows
app isn't code-signed yet, so the first time you open it SmartScreen may warn
you: choose **More info → Run anyway**.

## Open a model

Drop a file on the window, use **File → Open** (Ctrl+O, or Cmd+O on a Mac), or
double-click a model in Explorer, Finder or your Linux file manager.

To open a model from the web, choose **File → Open URL** (Ctrl+L, or Cmd+L)
and paste a link to a `.glb`, `.gltf`, `.fbx`, `.usd(z)`, `.vox`, `.ply`,
`.splat` or `.spz` file. A link
already on the clipboard is filled in for you, and links to a file page
on GitHub work too. Textures kept in separate files next to the model are
downloaded with it.

**File → Open Recent** lists the files and links you opened last; with
nothing open, they're also listed in the middle of the window. On Windows
you can drag a link straight from your browser onto the window, and on any
system you can drop a `.url` or `.webloc` shortcut.

Drag to orbit, right-drag to pan, scroll to zoom. Press **R** to reset the
view, and **F** to fly through large scenes with W A S D and the mouse.

**Ctrl** (**Cmd** on a Mac) with **+** or **−** makes the panels and text
larger or smaller, and **Ctrl+0** puts them back to 100%, as in the other DG
apps. The size is kept, and the status bar shows it when it is not 100%.

The palette button at the right of the status bar picks the colours: light or
dark as your system is, or one of 20 themes, the same as in the other DG apps.
The arrow keys show each theme as you reach it, **Enter** keeps it, and
**Esc** goes back. In the web version the button is at the top right.

Click a part of the model to see what it is: it's highlighted, and a card
at the top right shows its node, mesh, material and triangle count. Press
**Esc**, or click empty space, to clear it.

The **Nodes** card in the side panel shows the model's node hierarchy.
Click a node to highlight everything under it; clicking a part in the view
selects its node there. **Up** and **Down** then move through the tree, and
**Left** and **Right** close and open the selected node.

![A clicked part with its details](docs/images/inspect.png)

When the file changes on disk, say you export it again from Blender or
Maya, Model Viewer loads the new version and keeps your view. Press **F5**
to reload by hand; turn automatic reloading off with *Reload on change* in
the Model panel.

If double-clicking a model opens a different app, make Model Viewer the
default from the app's Details panel, or with **Open with** in Explorer or
Finder.

## Thumbnails in Explorer, Finder and Linux

![Model thumbnails](docs/images/thumbnails.png)

- **Windows:** tick *Show model thumbnails in Explorer* in the installer, or
  click **Turn on thumbnails…** in the app's Details panel. Windows asks for
  administrator rights.
- **macOS:** thumbnails turn on the first time you open the app.
- **Linux:** `install.sh` adds a thumbnailer that GNOME Files, Nemo, Caja,
  Thunar and PCManFM use. GNOME Files only runs it when Model Viewer is
  installed for everyone (`sudo ./install.sh`). Thumbnails are drawn without
  a GPU, so they work on servers and in containers too.

A `.gltf` that keeps its data in separate files gets no thumbnail; `.glb`
and `.usdz` always work.

## Gaussian splats

![Inside a Gaussian splat capture of a library, in fly mode](docs/images/splats.png)

*An elegant library with a fireplace, one of [World Labs](https://www.worldlabs.ai/)'
example worlds (2 million splats), seen from inside in fly mode. Open
[the same file](https://wlt-ai-cdn.art/example_exports/elegant_library_with_fireplace/elegant_library_with_fireplace_2m.spz)
with Ctrl+L (Cmd+L on a Mac) to try it.*

Gaussian splatting captures, the photoreal 3D scans made from photos or
video, open like any other model: in the app, in the browser and as
thumbnails. Export them as `.ply` (also SuperSplat's compressed `.ply`),
`.splat` or `.spz` from tools such as World Labs Marble, Polycam,
Scaniverse, Luma or SuperSplat, or train them yourself with Gaussian
splatting. Captures of millions of splats turn smoothly in the app, with
their view-dependent colour. Splats are drawn as captured, so lighting,
shadows, wireframe and the shading modes don't apply to them. Captures
often have stray splats far out; the view frames the scene without them.
To look around inside a captured room or street, use fly mode (**F**).

## Lighting

The model is lit by a key light (with its shadow) and a studio environment,
which also shows in reflections and behind the model. The environment
menu at the end of the bar at the top switches to an `.hdr` image of your
own (any equirectangular Radiance HDR, such as those from Poly Haven) or
to a plain background colour, and can keep the plain colour behind an
environment (*Show as background*). *Exposure* in the View panel makes
everything brighter or darker (double-click it for 0).

## Lights and cameras from the file

If a glTF file has its own lights, turn on *Lights from the file* in the
View panel to light the model with them instead of the viewer's light. If
it has cameras, pick one under *Camera* (or press **C**) to see the model
through it; orbiting afterwards starts from there.

## Checks

The **Checks** card in the side panel lists problems found in the model:
invalid or broken geometry (NaN positions, indices out of range,
zero-area triangles, normals that are not unit length, skin weights that
don't add up to 1), materials that use a UV set the mesh doesn't have,
very large or non-power-of-two textures, and unused materials and images,
along with anything that went wrong while loading. These are the
viewer's own checks, not the Khronos glTF Validator.

## Debug views

The bar at the top of the view switches things on and off. Each one has a
key.

### Skeleton: `B`

Shows the bones of animated characters. Press **B** again to add the joint
names. Files that only hold an animation open as their skeleton.

![The skeleton view with joint names](docs/images/skeleton.png)

### Materials: `M`

Lists the model's materials. Click one, or step through them with **Up** and
**Down**, to see where it's used: its parts turn orange and the rest turns
grey. Clicking a part of the model picks its material in the list.

![The materials list with one material highlighted](docs/images/materials.png)

### Textures: `T`

Lists the model's textures with their size and what they're used for (base
colour, normal, …). Click one, or step through them with **Up** and **Down**,
to see it at the lower left of the view and which parts use it. Clicking a
part of the model picks one of its textures.

Under the picture, **R**, **G**, **B** and **A** show one channel at a time
(handy for packed maps such as metallic-roughness), **RGB** hides
transparency, and **UV** draws the model's UV layout over it. The stats box
shows how much memory the textures take.

![The textures list with one texture highlighted](docs/images/textures.png)

### UV checker: `4`

Covers the model with a checkerboard from its UV coordinates, tinted red
across U and green across V, so stretching, seams and flipped islands
stand out.

![The UV checker on the DamagedHelmet model](docs/images/uv-checker.png)

### Draw calls: `D`

Gives each draw call its own colour. Only one of Materials, Textures and Draw
calls can be on at a time.

![Each draw call in its own colour](docs/images/draw-calls.png)

## Save the view

**Edit → Copy View** (Ctrl+C) puts the 3D view on the clipboard. **File →
Save View As** (Ctrl+S) saves it as a PNG, and **Save View with Transparent
Background** (Ctrl+Shift+S) leaves out the background and grid, keeping the
shadow, for use in documents and slides.

## Keyboard shortcuts

| Key | Action |
|---|---|
| Click | Inspect a part |
| Esc | Clear the selection |
| `R`, Home | Reset the view |
| `1` `2` `3` `4` | Shaded, base colour, normals, UV checker |
| `C` | View from the file's next camera |
| `F` | Fly mode on or off (Esc also stops) |
| `W` `A` `S` `D`, `Q` `E` | Flying: move; down, up (hold Shift to go faster) |
| `L` `S` `W` `G` | Lighting, shadows, wireframe, grid |
| `B` | Skeleton: off, bones, bones and names |
| `M`, `T` | Materials list, textures list |
| Up, Down | Previous or next entry in the list or node tree (the one used last) |
| `D` | Draw call colours |
| `V` | Vsync |
| Space | Play or pause the animation |
| Left, Right | Close or open the selected node; else step one frame (while paused) |
| Ctrl+O (Cmd+O) | Open a file |
| Ctrl+L (Cmd+L) | Open a link |
| F5 | Reload the model |
| Ctrl+C (Cmd+C) | Copy the view as an image |
| Ctrl+S (Cmd+S) | Save the view as a PNG |
| Ctrl+Shift+S (Cmd+Shift+S) | Save the view with a transparent background |

Click an end of the axis gizmo (bottom right) to look along that axis.

### Fly mode: `F`

To move through a large scene (a building, a level, a splat capture) rather
than orbit it, press **F** or click **Fly** in the bar at the top. **W A S D**
move, **Q** and **E** go down and up, **Shift** goes four times as fast;
the mouse pointer is hidden and moving the mouse looks around, and the
wheel changes the speed. Press **F** or **Esc** to orbit again and get the
pointer back. While flying, W, S and D move instead of switching
the wireframe, shadows and draw calls.

## Updates

Model Viewer checks for a new version when it starts and every 6 hours.
When there is one, it shows in the status bar at the bottom of the window: **Update**
downloads it, and **Restart to update** installs it and opens the same model
again. You can also check from **Help → Check for updates**. On Linux, a copy installed for everyone is
updated by running the new version's `sudo ./install.sh`.

If you have version 0.3.0 or earlier, download and run the new installer once
yourself; updates work automatically after that.

## Supported files

- **glTF 2.0**, including Draco and meshopt compression, KTX2/Basis and WebP
  textures, and most material extensions.
- **FBX**, binary and ASCII, with skinning and node animation.
- **USD**, including `.usdz`, with `UsdPreviewSurface` materials, skinning
  and animation.
- **MagicaVoxel** `.vox` voxel models, with their scene, colours and metal,
  glass and emissive materials.
- **Gaussian splats**: captures from Gaussian splatting tools and phone
  scanning apps, as `.ply` (also SuperSplat's compressed `.ply`), `.splat`
  and `.spz`, with their view-dependent colour.
- **PLY** meshes (with vertex colours) and point clouds.

The full list is in [docs/formats.md](docs/formats.md).

## More

- What's new in each version: [CHANGELOG.md](CHANGELOG.md).
- Your view settings are remembered between runs.
- Building from source and developer tools:
  [docs/development.md](docs/development.md).
- Model Viewer is free and open source, under either the
  [MIT](LICENSE-MIT) or [Apache 2.0](LICENSE-APACHE) licence.
