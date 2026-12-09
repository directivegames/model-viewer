# macOS

> **Tested in CI and on a real Mac, not yet used interactively.** The
> release workflow (`.github/workflows/release.yml`) builds the app for Apple
> silicon on a GitHub macOS runner and smoke-tests it: a Metal render, a Finder-style
> open of a `.glb` (LaunchServices launches the app and sends the file), and
> a Quick Look thumbnail through `qlmanage`. The render (in more modes), the
> open event and the thumbnail also passed on a real Mac (macOS 27, Apple
> silicon). Interactive use
> (input, Finder's own thumbnail views) has not been tried; see the checklist
> at the end.

## What it adds

- **`ModelViewer.app`**: the viewer (Metal backend) with its icon and the
  `.glb` / `.gltf` document types, so Finder's **Open With** lists it and a
  double-click opens a model in it.
- **Default app**: the Details panel's **Finder** section shows which app
  opens `.glb` and `.gltf` files (NSWorkspace, macOS 12 and later) and, when
  it is not Model Viewer, a **Make Model Viewer the default** button. Unlike
  Windows, macOS lets an app set itself as the default; the system may ask
  the user to confirm first, so the answer arrives in a completion handler.
  It works only when the viewer runs from its `.app` bundle, because
  LaunchServices records bundles, not bare binaries.
- **Finder open events**: Finder sends documents to an app as an "open
  documents" event, not as command-line arguments. `winit` does not pass that
  event on, so `crates/mv-viewer/src/macos.rs` adds
  `application:openURLs:` to winit's application delegate. A model opened
  while the viewer is running replaces the one shown.
- **Quick Look thumbnails**: `PlugIns/ModelViewerThumbnail.appex`, a
  Quick Look thumbnail extension. A small Swift `QLThumbnailProvider`
  (`platform/macos/quicklook/ThumbnailProvider.swift`) calls the Rust CPU
  renderer through `libmv_quicklook.a` (`crates/mv-quicklook`). It is the same
  renderer as the Windows thumbnails and `mv-thumb`.
- **Type declarations**: macOS declares no glTF or FBX types of its own (the
  files get `dyn.…` identifiers). `Info.plist` imports `org.khronos.glb`,
  `org.khronos.gltf` and `com.autodesk.fbx`, the identifiers other tools use,
  and re-declares macOS's own USD types
  (`com.pixar.universal-scene-description` for `.usd`/`.usda`/`.usdc`,
  `com.pixar.universal-scene-description-mobile` for `.usdz`). Model Viewer
  is an `Alternate` handler for USD, so it never takes over Apple's apps for
  those files unless the user makes it the default. Quick Look covers glTF
  and FBX only: macOS draws USD thumbnails itself.
- **Not checked on a Mac yet**: the FBX and USD types (Finder open, Quick
  Look for `.fbx`, Make default).
- **Trackpad**: pinch zooms; Shift or Alt (Option) + drag pans, as does a
  two-finger click-drag (right button). These work on Windows too.

## Build

Needs Rust and the Xcode command line tools (`xcode-select --install`).

```sh
platform/macos/bundle.sh
```

It builds for Apple silicon only: Model Viewer does not support Intel Macs.
On an Intel Mac, add the target first: `rustup target add aarch64-apple-darwin`.

The script runs `cargo build --release` for `mv-viewer` and `mv-quicklook`,
then compiles the extension with `swiftc`. It writes the bundle, signs it ad
hoc and writes `target/macos/ModelViewer.app`. There is no Xcode project.

- `BUNDLE_ID` sets the bundle identifier (default
  `io.github.directivegames.modelviewer`).
- `SIGN_IDENTITY` signs with a certificate instead of ad hoc, for example
  `SIGN_IDENTITY="Developer ID Application: Directive Games Limited (63VNMJ4FJ2)"`,
  as releases are (see [packaging.md](packaging.md#signing)).

`cargo build --release` alone also works on macOS. It builds the bare
`ModelViewer` binary, which can be run from a terminal without the bundle.

## Install and test

```sh
cp -R target/macos/ModelViewer.app /Applications/
open /Applications/ModelViewer.app       # once, so macOS registers it
```

Opening the app once registers its document types and the Quick Look
extension. Then check each part:

```sh
# Is the extension registered? (+ means enabled; the id is $BUNDLE_ID.thumbnail)
pluginkit -m -v -i io.github.directivegames.modelviewer.thumbnail

# Which type does macOS give the files? Expect org.khronos.glb / .gltf.
mdls -name kMDItemContentType -name kMDItemContentTypeTree model.glb

# Thumbnail through Quick Look, written to /tmp/model.glb.png
qlmanage -r && qlmanage -r cache
qlmanage -t -x -s 512 -o /tmp model.glb
```

Query `pluginkit` by the extension's identifier as above. On macOS 27,
`pluginkit -m -p com.apple.quicklook.thumbnail` lists nothing, not even other
apps' Quick Look extensions. The app does not have to be in /Applications to
test it: registering it where it is (`lsregister -f
target/macos/ModelViewer.app`, which opening it also does) registers the
extension too. Before deleting a build you tested in place, run
`pluginkit -r` on its `.appex` so no stale entry is left.

If thumbnails do not appear in Finder, the extension may be disabled. Check
System Settings → General → Login Items & Extensions → Quick Look (on older
systems: Privacy & Security → Extensions → Quick Look). Then run
`qlmanage -r` and reopen the folder.

## Limits

- **Ad-hoc signing** works only on the Mac that built the app. A copy
  downloaded on another Mac is quarantined and Gatekeeper refuses it. Use
  right-click → Open, or `xattr -dr com.apple.quarantine ModelViewer.app`.
  Releases are signed with a Developer ID and notarized, so they open.
- **`.gltf` with external files**: the extension runs in the App Sandbox, and
  Quick Look gives it access only to the file itself. A `.gltf` whose buffers
  or images are separate files probably gets no thumbnail. `.glb` and
  `.gltf` with embedded data are not affected. (Same limit as on Windows.)
- **The Explorer section** of the Details panel and `--register` are
  Windows-only. On macOS, LaunchServices registers the app when it is opened
  or copied to /Applications; the panel shows a **Finder** section instead.
- **Another app's declaration** of `org.khronos.glb` (or a future system
  type with a different identifier) may take precedence. If `mdls` shows a
  different type, add it to `LSItemContentTypes` in `Info.plist` and to
  `QLSupportedContentTypes` in `quicklook/Info.plist`.

## Checklist

Verified by the release workflow on a GitHub macOS runner (Apple silicon,
macOS 26), every run:

- [x] `bundle.sh` completes: Rust build with the C++ parts,
      `swiftc` link of the extension, `plutil`, ad-hoc `codesign --verify
      --strict --deep`; both binaries contain arm64 and x86_64.
- [x] `ModelViewer --screenshot` renders the Duck on Metal, matching Windows.
- [x] `open -a ModelViewer.app Duck.glb` (the "open documents" event, not an
      argument) launches the app and loads the model; a screen capture shows
      the window with its title, the Dock icon and a Retina-scaled panel.
- [x] With the app in /Applications, `qlmanage -t -x` produces the thumbnail
      through the ad-hoc signed extension (identical to Explorer's).

Verified on a real Mac (macOS 27.0.1, Apple silicon, Apple clang 21, Swift
6.4.2, Rust 1.100.1) on 2026-11-29, without a person checking the screen:

- [x] `bundle.sh` (arm64 only) completes with no changes.
- [x] `ModelViewer --screenshot` on the Apple GPU: shaded DamagedHelmet
      matches the Windows image in `docs/images/viewer.png`; wireframe
      (`POLYGON_MODE_LINE`), normals shading, and alpha mask and blend
      (AlphaBlendModeTest) are correct.
- [x] `open -a ModelViewer.app DamagedHelmet.glb` launches the app from
      `target/macos/` and loads the model.
- [x] `mdls` reports `org.khronos.glb` for `.glb` files (type tree
      `public.3d-content`); the CI runner reports no type.
- [x] With the app left in `target/macos/`, `lsregister -f` registers the
      extension (`pluginkit -m -v -i` lists it) and `qlmanage -t -x` writes
      thumbnails of Duck and DamagedHelmet; Duck's matches `mv-thumb` output.
- [x] The Finder section's **Make Model Viewer the default** button (app in
      `target/macos/`, clicked by hand): `.glb` and `.gltf` went from Preview
      to Model Viewer, as `URLForApplicationToOpenContentType:` reports
      afterwards.

Not yet verified (needs a person at a Mac):

- [ ] Cmd+Q; double-clicking a `.glb` while the app is already running.
- [ ] Drag and drop onto the window, Open… (Cmd+O, `rfd` dialog), pinch zoom,
      Shift-drag pan, trackpad scrolling speed.
- [ ] Finder shows the thumbnails (icon view, column view, Get Info), and
      on a Mac where the disk image was downloaded (quarantine).
- [ ] Thumbnails of skinned models (rest pose), KTX2 and Draco models, and a
      large file (time and memory inside the extension).
- [ ] MSAA and Retina scaling in a window on a real Apple GPU.
