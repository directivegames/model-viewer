Model Viewer @VERSION@ for macOS

A viewer for 3D models with thumbnails in Finder: glTF (.glb, .gltf),
FBX (.fbx), USD (.usd, .usda, .usdc, .usdz), MagicaVoxel (.vox), PLY
(.ply) and Gaussian splats (.ply, .splat, .spz).
Needs macOS 11 or later.

Getting started
---------------
1. Drag ModelViewer.app to Applications (on the disk image, onto the
   Applications folder next to it).
2. Open it once. This registers it for model files and turns on its
   Quick Look thumbnails (glTF, FBX, .vox, PLY and splats; macOS draws
   USD thumbnails itself).
3. Double-click a model in Finder, or use Open With > Model Viewer. To make
   it the default, click "Make Model Viewer the default" under Finder in
   the viewer's Details panel (macOS 12 or later), or: Get Info on a
   model, Open with: Model Viewer, Change All.

If Finder shows no thumbnails, check that "Model Viewer" is turned on in
System Settings > General > Login Items & Extensions > Quick Look, then
reopen the folder.

Controls
--------
  Drag                           orbit
  Shift/Option+drag, right drag  pan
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
  Cmd+C                          copy the 3D view to the clipboard (as an image)
  Cmd+S, Cmd+Shift+S             save the 3D view as a PNG (with Shift: with a
                                 transparent background)
  Cmd+O                          open a file
  Cmd+L                          open a model from a link (.glb, .gltf,
                                 .fbx, .usdz, .vox, .ply or .spz)
  F5                             reload the model (it also reloads by itself
                                 when the file changes; switch that off with
                                 Reload on change in the Model panel)

"ModelViewer.app cannot be opened"
----------------------------------
Releases are signed by Directive Games Limited and notarized by Apple, so
they open without a warning. A copy built elsewhere, without a Developer
ID, is blocked by Gatekeeper when downloaded: right-click the app and
choose Open, or in System Settings > Privacy & Security choose "Open
Anyway", if you trust where it came from.

Model Viewer is licensed under the MIT licence or the Apache License 2.0,
at your option (LICENSE-MIT.txt, LICENSE-APACHE.txt). Third-party
software and its licences: THIRD-PARTY-NOTICES.txt.
