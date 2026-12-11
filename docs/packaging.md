# Packaging

```sh
cargo xtask dist                 # installer for this platform, in target/dist/
cargo xtask dist --no-installer  # stop after staging the files
cargo xtask notices            # only THIRD-PARTY-NOTICES.txt
```

The Windows installer needs [Inno Setup 6](https://jrsoftware.org/isinfo.php)
(`winget install JRSoftware.InnoSetup`; `dist` finds `ISCC.exe` in its
usual folders, on `PATH`, or at `$ISCC`). The macOS disk image needs only
`hdiutil`, the Linux package only `tar`.

`xtask/` is a small workspace crate that holds the packaging commands. It is
not shipped. `.cargo/config.toml` adds the `cargo xtask` alias, and plain
`cargo build` skips the crate (`default-members`).

## What `dist` makes

| Platform | Installer | What it installs |
|---|---|---|
| Windows | `ModelViewer-<version>-windows-x64-setup.exe` (Inno Setup, `platform/windows/installer.iss`, see below) | `ModelViewer.exe`, `ModelViewerShell.dll`, `README.txt`, `THIRD-PARTY-NOTICES.txt`, `LICENSE-MIT.txt`, `LICENSE-APACHE.txt` |
| macOS | `ModelViewer-<version>-macos-arm64.dmg` (Apple silicon only) (disk image with an `Applications` link to drag the app onto) | `ModelViewer.app` (with the Quick Look extension), and next to it `README.txt`, `THIRD-PARTY-NOTICES.txt`, `LICENSE-MIT.txt`, `LICENSE-APACHE.txt` |
| Linux | `ModelViewer-<version>-linux-x64.tar.gz` (one folder of that name; its `install.sh` installs it, see below) | `ModelViewer`, `README.txt`, the notices and licences in `<prefix>/lib/model-viewer/` with an `uninstall.sh`; `<prefix>/bin/ModelViewer`; from `platform/linux/`, the menu entry, the icon, the file types (shared-mime-info XML) and the `.thumbnailer` file in `<prefix>/share/` |

Releases ship only these; there are no zips.

The version comes from `[workspace.package]` in `Cargo.toml`. Each step:

1. **Build.**
   - Windows: `cargo build --release --locked` of `mv-viewer` and
     `mv-shell-win`, into `target/dist/build/`. A separate target folder
     means a running `target/release/ModelViewer.exe`, or the DLL loaded by
     Explorer, does not block the build. Release packaging also never mixes
     with development builds.
   - macOS: `platform/macos/bundle.sh`, which writes `target/macos/` (see
     [macos.md](macos.md)).
   - Linux: `cargo build --release --locked` of `mv-viewer`, into
     `target/dist/build/`. Build on the oldest glibc to support (the
     release uses Ubuntu 22.04, glibc 2.35); the program links only libc,
     libm, libgcc and libstdc++, and loads X11, Wayland and Vulkan
     libraries at run time.
2. **Stage.** Everything goes into `target/dist/<name>/`:
   - The binaries.
   - The user README from `platform/<os>/README.txt`, with the version filled
     in and CRLF line endings on Windows.
   - The third-party notices.
   - Model Viewer's licence texts, `LICENSE-MIT.txt` and
     `LICENSE-APACHE.txt` (MIT OR Apache-2.0).
3. **Sign** (optional, see below): the exe and DLL, or notarize the app.
4. **Verify.** The staged folder is checked for the expected files, and its
   contents and sizes are printed. `--no-installer` stops here.
5. **Installer:** Windows compiles `platform/windows/installer.iss` with
   `ISCC` and signs the setup exe with `$MODELVIEWER_SIGN`; macOS makes the
   disk image with `hdiutil` (signed with a Developer ID `$SIGN_IDENTITY`
   and notarized with `APPLE_ID`, `APPLE_TEAM_ID` and
   `APPLE_APP_SPECIFIC_PASSWORD` when set) and verifies it; Linux packs the
   staged folder with `tar`. The work is done by `dg-dist` from
   [dg-app-kit](https://github.com/directivegames/dg-app-kit), shared with
   grit and periscope; it fails if the installer's name is not the one the
   updater looks for.

### Linux package

- **`install.sh`** (POSIX sh): `~/.local` by default, `/usr/local` as root,
  or `--prefix DIR`. It copies each file beside its target and renames it
  over, so it can update a running copy, points the menu entry and the
  thumbnailer at the installed program, writes `uninstall.sh`, and runs
  `update-mime-database`, `update-desktop-database` and
  `gtk-update-icon-cache` where they exist.
- **Thumbnails:** `--thumbnail <size> <model> <out.png>` draws with
  `mv-thumb` on the CPU (no GPU or display). GNOME runs thumbnailers in a
  bubblewrap sandbox that sees `/usr` but not the home folder, so GNOME
  Files shows them only for an install under `/usr/local`. KDE's Dolphin
  does not use `.thumbnailer` files.
- **The window** needs Vulkan (wgpu's Vulkan backend only; the shaders
  use storage buffers, which OpenGL drivers such as WSL's 4.1 lack). Without
  it the app says to install the driver's Vulkan support. On Linux the menu
  bar is drawn with egui (`ui/menubar.rs`); muda would need GTK.
- **Dropping files:** winit 0.30 receives dropped files only through X11,
  so on a Wayland desktop that also runs XWayland the window opens through
  X11 (`prefer_x11` in `app.rs`), when the X11 client libraries are
  installed. `MODELVIEWER_WAYLAND=1` keeps it on Wayland, without drops.
- To check from Windows: build in WSL (keep the target folder in the
  Linux file system, `CARGO_TARGET_DIR=$HOME/...`, as builds on `/mnt` are
  slow), test thumbnails in a bare `ubuntu:22.04` container, renders in one
  with `mesa-vulkan-drivers` (lavapipe), and the window through WSLg by
  mounting `/run/desktop/mnt/host/wslg` (Docker Desktop) and setting
  `WAYLAND_DISPLAY` or `DISPLAY`.

### Windows installer

- **Just me or all users:** the first page asks (Inno Setup's
  `PrivilegesRequiredOverridesAllowed=dialog`); just me is the default.
  - Just me: `%LOCALAPPDATA%\Programs\Model Viewer`, no administrator
    rights, uninstall entry under HKCU.
  - All users: `Program Files\Model Viewer`, elevated, uninstall entry
    under HKLM.
  - Both add a Start menu entry (optionally a desktop shortcut) and an
    uninstaller in Settings → Apps. `/CURRENTUSER` or `/ALLUSERS` picks the
    mode on the command line; an upgrade keeps the previous one.
- **Tasks:**
  - Just me: "Open model files" (`associate`) runs
    `ModelViewer.exe --register`; "Show model thumbnails in Explorer"
    (`thumbnails`) runs `--register --all-users` elevated (a UAC prompt;
    refusing it only skips thumbnails, which the Details panel offers
    again).
  - All users: one task (`allusers`) runs `--register --all-users`: file
    types and thumbnails for everyone.
  - Silent installs: `/VERYSILENT /CURRENTUSER /TASKS=associate,thumbnails`
    or `/VERYSILENT /ALLUSERS /TASKS=allusers`.
- **Upgrades** (running a newer setup over an installed copy): it closes a
  running Model Viewer, and renames a thumbnail DLL that Explorer has
  loaded instead of failing (`*.old`, deleted by the next upgrade, the
  uninstaller, or the app when it may write there).
- **Uninstall:** all users: `--unregister --all-users`. Just me:
  `--unregister --all-users` elevated when the machine-wide thumbnail
  handler is this copy's DLL, then `--unregister`. Then the files (a DLL
  still loaded by Explorer moves to `%TEMP%`).
- **Self-updates:** the app finds its install by the uninstall entry's
  `InstallLocation` (`register::installer_scope`; keep the installer's
  `AppId`), downloads the new setup and, at **Restart**, runs it with
  `/SILENT /ALLUSERS|/CURRENTUSER /RELAUNCH=yes [/OPEN=<model>]` and
  quits. The setup keeps the folder and tasks, asks for administrator
  rights for an all-users install, and starts the app again (`[Run]`,
  `runasoriginaluser`).

### Third-party notices

`THIRD-PARTY-NOTICES.txt` lists everything compiled into the shipped
binaries.
- **Which crates:** the normal (not build or dev) dependencies of
  `mv-viewer`, `mv-shell-win` and `mv-quicklook`, from `cargo metadata`
  for the platform's targets. It leaves out proc-macro crates (none of their
  code is in the binaries) and the workspace's own crates.
- **Licence texts:** the licence files each package ships, each identical
  text printed once.
- **Vendored code:** meshoptimizer (MIT, from its header), the Basis
  Universal transcoder (Apache-2.0) and zstd (BSD).
- **Crates without a licence file** in their published package (egui,
  objc2, …) are listed with their SPDX licence. The standard MIT and
  Apache-2.0 texts appear in the file.

The file is generated from `Cargo.lock` on every `dist`. After changing
dependencies, check the `Components` list.

## GitHub releases

`.github/workflows/release.yml` builds the installers on GitHub's runners
and publishes them. Compiled dependencies come from a cache that runs on
main save (on a push that changes packaging or `Cargo.lock`, and every
Monday so it does not expire); a tag can only read caches made on main. If
a release seems slow, check that the last main run of the Release workflow
saved one, or start it from Actions on main.

```sh
# Version in Cargo.toml must be 0.2.0.
git tag v0.2.0
git push origin v0.2.0
```

- **windows** (`windows-latest`): installs Inno Setup (Chocolatey) if the
  image lacks it, then `cargo xtask dist`.
- **macos** (`macos-latest`, Apple silicon): `cargo xtask dist`,
  then checks the bundle (architectures, `codesign --verify`, the extension's
  Rust symbols, `ModelViewer --help`).
- **linux** (`ubuntu-22.04`): `cargo xtask dist`.
- **Smoke tests**, in both build jobs before the upload (a failure stops
  the release):
  - Windows:
    - a silent just-me install with both tasks (checks the machine-wide
      thumbnail handler points at the installed DLL);
    - a `--screenshot` render of the Duck from the installed exe;
    - its thumbnail through the real shell (the `shell_thumbnail` example:
      thumbnail cache and isolated `dllhost`);
    - a self-update: `--update` with `MODELVIEWER_FAKE_VERSION=0.0.1`
      downloads the latest release's setup and must replace the exe
      (skipped with a warning if GitHub's API rate limit refuses);
    - a silent uninstall (the folder, the handler and the uninstall entry
      must be gone);
    - then the same for an all-users install into Program Files.
  - macOS: a Metal render; the app copied to /Applications from the
    mounted disk image (checks its `Applications` link and README); a
    Finder-style open (`open -a`, checked through the viewer's
    `opened <path>` log line, plus a screen capture); and the Quick Look
    thumbnail (`qlmanage -t -x`).
  - Linux: `install.sh` into `~/.local`; a render through lavapipe
    (software Vulkan); the thumbnail through the installed `.thumbnailer`
    command and again in a bare `ubuntu:22.04` container (no GPU); the
    file type and default app (`xdg-mime`); a self-update (skipped while
    the latest release has no Linux package); `uninstall.sh`; then an
    install into `/usr/local` with sudo and its uninstall.
  - `cargo xtask check-image --colour 230,190,40` checks that each image
    shows the yellow Duck on a uniform background, so a blank frame or a
    generic file icon fails. The images are kept as `smoke-windows`,
    `smoke-macos` and `smoke-linux` artifacts.
- **release** (tags only): creates the GitHub release with the setup exe,
  the disk image, the Linux package and `SHA256SUMS.txt`. Its notes are
  the version's section of `CHANGELOG.md`
  (dg-app-kit's `publish-release` action; every job checks it exists before
  building a tag), then the downloads and GitHub's compare link. A tag with a hyphen (`v0.2.0-beta.1`) makes a pre-release.

Pull requests that change packaging or platform code (the `paths` list in
the workflow) run the two build jobs and their smoke tests too, without a
release. Formatting, clippy and the tests run for every pull request in
`.github/workflows/ci.yml`.

The tag must match `version` in `Cargo.toml`, or the build fails. Running the
workflow by hand (Actions → Release → Run workflow) builds the installers
as workflow artifacts without making a release, for checking a build. The
macOS build is signed and notarized (see Signing below); the Windows build is
unsigned, and the release notes say so.

## What the updater relies on

Installed copies update themselves from the latest GitHub release
(`crates/mv-viewer/src/update/` with `dg-update`; `app-spec.rs` holds the
names). They find their download by name, so keep:

- the tag `v<version>` (semver; pre-releases are never offered),
- the names `ModelViewer-<version>-windows-x64-setup.exe` (an Inno Setup
  installer that takes the command line above) and
  `ModelViewer-<version>-macos-arm64.dmg` (up to 0.9.1,
  `-macos-universal.dmg`), with `ModelViewer.app` at the top of the image, and
  `ModelViewer-<version>-linux-x64.tar.gz` (one top folder holding
  `install.sh`, which takes `--prefix`),
- `SHA256SUMS.txt` listing them (`sha256sum` format).

On Linux only a copy installed by `install.sh` updates itself (it finds
`uninstall.sh` beside the program), and only when it can write to its
folder: it unpacks the download and runs its `install.sh --prefix` for the
same prefix. A copy installed for everyone says to run the new
`install.sh` with sudo.

Copies of 0.3.0 and earlier look for the zips, which releases no longer
have: they report that the release has no download for their platform,
and their users need to install the new version by hand once.

To try an update against the latest release without publishing one, run a
packaged copy with `MODELVIEWER_FAKE_VERSION=0.0.1` (it then believes it is
older); set `APPDATA` (Windows) or `HOME` (macOS, Linux) to a scratch folder to keep
the settings file out of your profile.

## Before a release

- [ ] Set the version in `Cargo.toml` (`[workspace.package]`).
- [ ] Write the release notes: a `## <version> (<date>)` section at the
      top of `CHANGELOG.md`, for users (what is new, what changed, what
      to do when upgrading). The release workflow publishes it and fails
      without it.
- [ ] `cargo fmt --all --check`, `cargo clippy --workspace --all-targets`,
      `cargo test --workspace`.
- [ ] Run the Release workflow by hand and download its installers (or
      `cargo xtask dist` locally on each platform).
- [ ] On a clean machine or account:
  - Windows: run the setup exe for just me and for all users (all tasks),
    start from the Start menu, open a model, check thumbnails, uninstall
    from Settings → Apps;
  - macOS: open the disk image, drag the app to Applications, open it
    once, check thumbnails;
  - Linux: `./install.sh` and `sudo ./install.sh`, start from the
    applications menu, open a model from the file manager, check
    thumbnails, `uninstall.sh`.
- [ ] Tag and push (`git tag v<version>`, `git push origin v<version>`).
- [ ] Windows: sign (below), or keep the release notes' unsigned-build warning.
- [ ] Ship no test models. `tests/models/DamagedHelmet` is non-commercial.

## Signing

Unsigned builds work, but on other machines:
- **Windows:** SmartScreen shows "Windows protected your PC" (More info → Run
  anyway).
- **macOS:** Gatekeeper refuses a downloaded app that is not notarized
  (right-click → Open, or System Settings → Privacy & Security → Open
  Anyway).

Both user READMEs explain these warnings.

### Windows (Authenticode)

Sign both `ModelViewer.exe` and `ModelViewerShell.dll`. Explorer loads the
DLL, and some security tools check DLLs separately. `dist` runs `$MODELVIEWER_SIGN`
on each file after staging, with the file path appended. Arguments are split
on spaces, so pass a thumbprint rather than a subject name with spaces:

```powershell
$env:MODELVIEWER_SIGN = "signtool sign /fd SHA256 /sha1 <cert thumbprint> /tr http://timestamp.digicert.com /td SHA256"
cargo xtask dist
```

- **Certificate:**
  - An OV or EV code-signing certificate from a certificate authority.
  - Or Azure Trusted Signing, through its `signtool` dlib or the
    `Invoke-TrustedSigning` PowerShell module, wrapped in a small script set
    as `MODELVIEWER_SIGN`.
  - Since 2023, certificate keys live on hardware tokens or in cloud HSMs.
- **Timestamp** (`/tr`): keeps signatures valid after the certificate
  expires.
- **SmartScreen:** an OV certificate still shows the warning until the
  publisher builds up reputation. EV certificates used to skip that and no
  longer do reliably.
- **`signtool`:** comes with the Windows SDK (it is in the same kit as
  `rc.exe`, which the build already uses).

Not tested: no certificate was available. The signing hook (`MV_SIGN`
before dg-app-kit, now `MODELVIEWER_SIGN`) was checked with a stand-in
command.

### macOS (Developer ID + notarization)

Needs an Apple Developer Program membership and a **Developer ID
Application** certificate in the keychain.

```sh
SIGN_IDENTITY="Developer ID Application: <Name> (<TEAM>)" \
APPLE_ID=<id> APPLE_TEAM_ID=<team> APPLE_APP_SPECIFIC_PASSWORD=<password> \
cargo xtask dist
```

- **Signing:** with a real identity, `bundle.sh` signs with the hardened
  runtime (`--options runtime`) and a secure timestamp, which notarization
  requires. The extension is signed first, with its sandbox entitlements,
  then the app.
- **Notarization:** with a Developer ID and the three `APPLE_` variables
  set, `dist` submits the app
  (zipped by `ditto`; `notarytool submit --wait`) and staples the ticket to
  it (`stapler staple`), then does the same for the disk image.
- **Bundle identifier:** `io.github.directivegames.modelviewer` (`BUNDLE_ID`
  in `bundle.sh`); the extension's is that with `.thumbnail`. Releases up to
  0.9.1 used the placeholder `local.modelviewer.ModelViewer`, so macOS saw the
  signed app as a new one: it forgot the default app for `.glb` and `.gltf`
  and started the app's settings afresh.
- **In the release workflow:** Directive Games Limited's Developer ID, from
  organization secrets shared with this repository: `APPLE_CERTIFICATE` (the
  `.p12`, base64), `APPLE_CERTIFICATE_PASSWORD`, `APPLE_TEAM_ID`, `APPLE_ID`
  and `APPLE_APP_SPECIFIC_PASSWORD`. The certificate goes into a temporary
  keychain; the build step alone gets the notary account, as the `APPLE_`
  variables `dist` reads. A tag fails without the certificate, and every signed
  build is checked for the team's signature and the hardened runtime on the
  app and the extension, the extension's sandbox, and the stapled tickets.

## Later

- **MSIX:** a packaged app could register the thumbnail handler without
  the administrator step, but needs a trusted signature to install.
- **Disk image layout:** a background picture and icon positions.
- **Signing in CI on Windows:** pass a certificate to the release workflow as
  a secret (`MODELVIEWER_SIGN` with Trusted Signing).
