Model Viewer @VERSION@ for Windows

A viewer for 3D models with thumbnails in Explorer: glTF (.glb, .gltf),
FBX (.fbx), USD (.usd, .usda, .usdc, .usdz), MagicaVoxel (.vox), PLY
(.ply) and Gaussian splats (.ply, .splat, .spz).
Needs Windows 10 or 11 (64-bit) and a graphics card with Direct3D 12 or
Vulkan.

Getting started
---------------
1. Run ModelViewer-@VERSION@-windows-x64-setup.exe. It asks whether to
   install for you only (into %LOCALAPPDATA%\Programs\Model Viewer, no
   administrator rights) or for all users (into Program Files; Windows
   asks for administrator rights). Its options:
   - Open model files with Model Viewer: double-click opens them here.
   - Show model thumbnails in Explorer: for all users, so installing for
     you only asks for administrator rights for this one step.
2. Start Model Viewer from the Start menu. Open a model with Open...
   (Ctrl+O), by dropping a file on the window, or with:
   ModelViewer.exe model.glb
   To open a model from the web, use Open URL... (Ctrl+L) and paste a
   link to a .glb, .gltf, .fbx, .usdz, .vox, .ply, .splat or .spz file.
3. If another program was already chosen for these files, pick Model
   Viewer once in Default apps (the "Default apps..." button in the
   Details panel under Explorer). The same section turns thumbnails on or
   off later.

Model Viewer checks for new versions when it starts (Help > Check for
updates). Installing one runs the new setup; an all-users install asks
for administrator rights.

Controls
--------
  Left drag                      orbit
  Right/middle drag, Shift+drag  pan
  Wheel                          zoom towards the cursor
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
  Ctrl+S, Ctrl+Shift+S           save the 3D view as a PNG (with Shift: with a
                                 transparent background)
  Ctrl+L                         open a model from a link
  F5                             reload the model (it also reloads by itself
                                 when the file changes; switch that off with
                                 Reload on change in the Model panel)

Removing it
-----------
Settings > Apps > Installed apps > Model Viewer > Uninstall. This also
undoes the file types and the thumbnails.

"Windows protected your PC"
---------------------------
Builds that are not code-signed show this SmartScreen warning the first
time (the installer and the program). Choose "More info", then "Run
anyway", if you trust where the download came from.

Model Viewer is licensed under the MIT licence or the Apache License 2.0,
at your option (LICENSE-MIT.txt, LICENSE-APACHE.txt). Third-party
software and its licences: THIRD-PARTY-NOTICES.txt.
