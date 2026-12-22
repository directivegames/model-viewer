Model Viewer @VERSION@ for Linux

A viewer for 3D models with thumbnails in file managers: glTF (.glb,
.gltf), FBX (.fbx), USD (.usd, .usda, .usdc, .usdz), MagicaVoxel
(.vox), PLY (.ply) and Gaussian splats (.ply, .splat, .spz).
Needs a 64-bit Linux with glibc 2.35 or later (Ubuntu 22.04, Debian 12,
Fedora 36 or newer) and a graphics driver with Vulkan (on Ubuntu and
Debian: the mesa-vulkan-drivers package).

Getting started
---------------
1. Unpack the archive and run its installer:
     sudo ./install.sh    for everyone, in /usr/local (thumbnails work in
                          every file manager)
     ./install.sh         just for you, in ~/.local
   Model Viewer is then in the applications menu, opens .glb, .gltf, .fbx,
   .usd, .vox, .ply, .splat and .spz files from the file manager (Open
   With > Model Viewer), and
   runs as ModelViewer from a terminal.
2. To make it the default for a file type: right-click a model,
   Properties (or Open With), choose Model Viewer and set it as default.

Thumbnails come from the installed .thumbnailer file, which GNOME Files,
Nemo, Caja, Thunar and PCManFM use (KDE's Dolphin does not). GNOME runs
thumbnailers in a sandbox that cannot see your home folder, so there they
need the install for everyone. Thumbnails already cached as failed are
not retried: delete ~/.cache/thumbnails/fail to try again. They are drawn
on the CPU and need no GPU or display (ModelViewer --thumbnail 256 model.glb
out.png).

To remove Model Viewer, run uninstall.sh in the folder it was installed in
(/usr/local/lib/model-viewer or ~/.local/lib/model-viewer; with sudo for
the first). Help > Check for updates installs new releases of a copy
installed just for you; for a copy installed for everyone, download the
new release and run its install.sh with sudo.

Drop a model on the window to open it. On a Wayland desktop the window
runs through XWayland so that dropping works; to run it on Wayland
itself (sharper with fractional scaling, but without dropping), start it
with MODELVIEWER_WAYLAND=1.

Controls
--------
  Drag                           orbit
  Shift/Alt+drag, right drag     pan
  Scroll, pinch                  zoom towards the cursor
  Click                          select a part: it is highlighted and a card
                                 says what it is (node, mesh, material);
                                 with the materials or textures list shown,
                                 its material or texture is picked there
  Esc                            clear the selection
  (Nodes card)                   click a node to highlight everything under
                                 it; then Up / Down move through the tree and
                                 Left / Right close and open the selected node
  R, Home                        reset the view
  1 / 2 / 3 / 4                  shaded / base colour / normals / UV checker
  C                              view from the file's next camera
  F                              fly mode, to move through large scenes:
                                 W A S D move, Q / E down and up, Shift
                                 faster, the mouse looks around (its pointer
                                 is hidden), the wheel sets the speed; F or
                                 Esc to orbit again
  (bar at the top)               Environment: the studio, an .hdr image of
                                 your own, or a plain background colour
  (View panel)                   Exposure: brighter or darker
  (button at the bottom right)   the theme: light, dark, or as the system is
  W, G, L                        wireframe, grid, lighting
  S                              shadows
  M                              materials list (click one, or move with
                                 Up / Down, to highlight where it is used)
  T                              textures list, the same way; buttons under
                                 the picked texture show one channel (R, G,
                                 B, A) and its UV layout
  D                              draw calls, each in its own colour
  B                              skeleton: off, bones, bones and names
  V                              vsync (limit to the display's refresh rate)
  Space                          play / pause the animation
  Left, Right                    step the paused animation one frame
  Ctrl+C                         copy the 3D view to the clipboard (as an image)
  Ctrl+S, Ctrl+Shift+S             save the 3D view as a PNG (with Shift: with a
                                 transparent background)
  Ctrl+O                         open a file
  Ctrl+L                         open a model from a link (.glb, .gltf,
                                 .fbx, .usdz, .vox, .ply or .spz)
  Ctrl+Q                         quit
  F5                             reload the model (it also reloads by itself
                                 when the file changes; switch that off with
                                 Reload on change in the Model panel)

Model Viewer is licensed under the MIT licence or the Apache License 2.0,
at your option (LICENSE-MIT.txt, LICENSE-APACHE.txt). Third-party
software and its licences: THIRD-PARTY-NOTICES.txt.
