Model Viewer @VERSION@ for Windows

A viewer for 3D models with thumbnails in Explorer: glTF (.glb, .gltf),
FBX (.fbx) and USD (.usd, .usda, .usdc, .usdz).
Needs Windows 10 or 11 (64-bit) and a graphics card with Direct3D 12 or
Vulkan.

If you used the installer (ModelViewer-@VERSION@-windows-x64-setup.exe),
it has done steps 1 and 3 below: start Model Viewer from the Start menu.
It installed into %LOCALAPPDATA%\Programs\Model Viewer for your account;
remove it in Settings > Apps > Installed apps, which also undoes the
registration.

Getting started (zip)
---------------------
1. Move this folder to where it will stay, for example
   C:\Users\<you>\Apps\ModelViewer. Windows remembers where the program is,
   so moving it later breaks double-click and thumbnails until you repeat
   step 3.
2. Start ModelViewer.exe. Open a model with Open... (Ctrl+O), by dropping a
   file on the window, or with: ModelViewer.exe model.glb
3. Optional, in the Details panel under Explorer:
   - "Register": double-click opens model files here, for your
     account. If another program was already chosen for these files, pick
     Model Viewer once in Default apps (the "Default apps..." button).
   - "Turn on thumbnails...": shows model thumbnails in Explorer, for all
     users. Windows asks for administrator rights.
   ModelViewerShell.dll draws the thumbnails; keep it next to the exe.

Controls
--------
  Left drag                      orbit
  Right/middle drag, Shift+drag  pan
  Wheel                          zoom towards the cursor
  Double-click, F                frame the model
  R, Home                        reset the view
  1 / 2 / 3                      shaded / base colour / normals
  W, G, L                        wireframe, grid, lighting
  S                              shadows
  A                              axis gizmo
  V                              vsync (limit to the display's refresh rate)
  Space                          play / pause the animation
  Left, Right                    step the paused animation one frame
  Ctrl+C                         copy the 3D view to the clipboard (as an image)

Removing it
-----------
Installed with the installer: Settings > Apps > Installed apps > Model
Viewer > Uninstall. From the zip: in the Details panel under Explorer, "Turn off thumbnails..." (if you
turned them on) and "Unregister", then delete the folder. From a terminal:
  ModelViewer.exe --unregister --all-users   (as administrator)
  ModelViewer.exe --unregister

"Windows protected your PC"
---------------------------
Builds that are not code-signed show this SmartScreen warning the first
time (the installer and the program). Choose "More info", then "Run
anyway", if you trust where the download came from.

Model Viewer is licensed under the MIT licence or the Apache License 2.0,
at your option (LICENSE-MIT.txt, LICENSE-APACHE.txt). Third-party
software and its licences: THIRD-PARTY-NOTICES.txt.
