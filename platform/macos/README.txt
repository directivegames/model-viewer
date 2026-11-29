Model Viewer @VERSION@ for macOS

A viewer for glTF 2.0 models (.glb, .gltf) with thumbnails in Finder.
Needs macOS 11 or later.

Getting started
---------------
1. Drag ModelViewer.app to Applications.
2. Open it once. This registers it for .glb and .gltf files and turns on
   its Quick Look thumbnails.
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
  Double-click, F                frame the model
  R, Home                        reset the view
  1 / 2 / 3                      shaded / base colour / normals
  W, G, L                        wireframe, grid, lighting
  H                              shadows
  S                              stats overlay
  A                              axis gizmo
  V                              vsync (limit to the display's refresh rate)
  Space                          play / pause the animation
  Left, Right                    step the paused animation one frame
  Cmd+O                          open a file

"ModelViewer.app cannot be opened"
----------------------------------
Copies that are not signed with a Developer ID and notarized are blocked
by Gatekeeper when downloaded. Right-click the app and choose Open, or in
System Settings > Privacy & Security choose "Open Anyway", if you trust
where the zip came from.

Model Viewer is licensed under the MIT licence or the Apache License 2.0,
at your option (LICENSE-MIT.txt, LICENSE-APACHE.txt). Third-party
software and its licences: THIRD-PARTY-NOTICES.txt.
