# macOS

> **Tested in CI, not yet by hand.** The release workflow
> (`.github/workflows/release.yml`) builds the universal app on a GitHub
> macOS runner and smoke-tests it: a Metal render, a Finder-style open of a
> `.glb` (LaunchServices launches the app and sends the file), and a Quick
> Look thumbnail through `qlmanage`. Interactive use on a real Mac (input,
> Finder's own thumbnail views) has not been tried; see the checklist at the
> end.

## What it adds

- **`ModelViewer.app`**: the viewer (Metal backend) with its icon and the
  `.glb` / `.gltf` document types, so Finder's **Open With** lists it and a
  double-click opens a model in it.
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
- **Type declarations**: macOS declares no glTF types of its own (the files
  get `dyn.…` identifiers). `Info.plist` imports `org.khronos.glb` and
  `org.khronos.gltf`, the identifiers other glTF tools use.
- **Trackpad**: pinch zooms; Shift or Alt (Option) + drag pans, as does a
  two-finger click-drag (right button). These work on Windows too.

## Build

Needs Rust and the Xcode command line tools (`xcode-select --install`).

```sh
platform/macos/bundle.sh              # this Mac's architecture
platform/macos/bundle.sh --universal  # Apple silicon + Intel
```

`--universal` needs both Rust targets:
`rustup target add aarch64-apple-darwin x86_64-apple-darwin`.

The script runs `cargo build --release` for `mv-viewer` and `mv-quicklook`,
then compiles the extension with `swiftc`. It writes the bundle, signs it ad
hoc and writes `target/macos/ModelViewer.app`. There is no Xcode project.

- `BUNDLE_ID` sets the bundle identifier (default
  `local.modelviewer.ModelViewer`). Change it before distributing.
- `SIGN_IDENTITY` signs with a certificate instead of ad hoc, for example
  `SIGN_IDENTITY="Apple Development: …"`.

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
# Is the extension registered? (+ means enabled)
pluginkit -m -v -p com.apple.quicklook.thumbnail | grep -i model

# Which type does macOS give the files? Expect org.khronos.glb / .gltf.
mdls -name kMDItemContentType -name kMDItemContentTypeTree model.glb

# Thumbnail through Quick Look, written to /tmp/model.glb.png
qlmanage -r && qlmanage -r cache
qlmanage -t -x -s 512 -o /tmp model.glb
```

If thumbnails do not appear in Finder, the extension may be disabled. Check
System Settings → General → Login Items & Extensions → Quick Look (on older
systems: Privacy & Security → Extensions → Quick Look). Then run
`qlmanage -r` and reopen the folder.

## Limits

- **Ad-hoc signing** works only on the Mac that built the app. A copy
  downloaded on another Mac is quarantined and Gatekeeper refuses it. Use
  right-click → Open, or `xattr -dr com.apple.quarantine ModelViewer.app`.
  Real distribution needs a Developer ID certificate and notarization.
- **`.gltf` with external files**: the extension runs in the App Sandbox, and
  Quick Look gives it access only to the file itself. A `.gltf` whose buffers
  or images are separate files probably gets no thumbnail. `.glb` and
  `.gltf` with embedded data are not affected. (Same limit as on Windows.)
- **The Explorer section** of the Details panel and `--register` are
  Windows-only. On macOS, LaunchServices registers the app when it is opened
  or copied to /Applications.
- **Another app's declaration** of `org.khronos.glb` (or a future system
  type with a different identifier) may take precedence. If `mdls` shows a
  different type, add it to `LSItemContentTypes` in `Info.plist` and to
  `QLSupportedContentTypes` in `quicklook/Info.plist`.

## Checklist

Verified by the release workflow on a GitHub macOS runner (Apple silicon,
macOS 26), every run:

- [x] `bundle.sh --universal` completes: Rust build with the C++ parts,
      `swiftc` link of the extension, `plutil`, ad-hoc `codesign --verify
      --strict --deep`; both binaries contain arm64 and x86_64.
- [x] `ModelViewer --screenshot` renders the Duck on Metal, matching Windows.
- [x] `open -a ModelViewer.app Duck.glb` (the "open documents" event, not an
      argument) launches the app and loads the model; a screen capture shows
      the window with its title, the Dock icon and a Retina-scaled panel.
- [x] With the app in /Applications, `qlmanage -t -x` produces the thumbnail
      through the ad-hoc signed extension (identical to Explorer's).

Not yet verified (needs a person at a Mac):

- [ ] Cmd+Q; double-clicking a `.glb` while the app is already running.
- [ ] Drag and drop onto the window, Open… (Cmd+O, `rfd` dialog), pinch zoom,
      Shift-drag pan, trackpad scrolling speed.
- [ ] Finder shows the thumbnails (icon view, column view, Get Info), and
      on a Mac where the zip was downloaded (quarantine).
- [ ] Thumbnails of skinned models (rest pose), KTX2 and Draco models, and a
      large file (time and memory inside the extension).
- [ ] MSAA and wireframe on real Apple GPUs; Intel Macs.
