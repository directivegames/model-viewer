# Packaging

```sh
cargo xtask dist               # zip and installer for this platform, in target/dist/
cargo xtask dist --universal   # macOS: Apple silicon + Intel in one app
cargo xtask dist --zip-only    # no installer
cargo xtask notices            # only THIRD-PARTY-NOTICES.txt
```

The Windows installer needs [Inno Setup 6](https://jrsoftware.org/isinfo.php)
(`winget install JRSoftware.InnoSetup`; `dist` finds `ISCC.exe` in its
usual folders, on `PATH`, or at `$ISCC`). The macOS disk image needs only
`hdiutil`.

`xtask/` is a small workspace crate that holds the packaging commands. It is
not shipped. `.cargo/config.toml` adds the `cargo xtask` alias, and plain
`cargo build` skips the crate (`default-members`).

## What `dist` makes

| Platform | Zip | Contents of its single top-level folder |
|---|---|---|
| Windows | `ModelViewer-<version>-windows-x64.zip` | `ModelViewer.exe`, `ModelViewerShell.dll`, `README.txt`, `THIRD-PARTY-NOTICES.txt`, `LICENSE-MIT.txt`, `LICENSE-APACHE.txt` |
| macOS | `ModelViewer-<version>-macos-<arm64\|x86_64\|universal>.zip` | `ModelViewer.app` (with the Quick Look extension), `README.txt`, `THIRD-PARTY-NOTICES.txt`, `LICENSE-MIT.txt`, `LICENSE-APACHE.txt` |

And the installers, from the same staged files:

| Platform | File | What it does |
|---|---|---|
| Windows | `ModelViewer-<version>-windows-x64-setup.exe` | Inno Setup installer (`platform/windows/installer.iss`), see below |
| macOS | `ModelViewer-<version>-macos-<arch>.dmg` | Disk image with the zip's files and an `Applications` link to drag the app onto |

The version comes from `[workspace.package]` in `Cargo.toml`. Each step:

1. **Build.**
   - Windows: `cargo build --release --locked` of `mv-viewer` and
     `mv-shell-win`, into `target/dist/build/`. A separate target folder
     means a running `target/release/ModelViewer.exe`, or the DLL loaded by
     Explorer, does not block the build. Release packaging also never mixes
     with development builds.
   - macOS: `platform/macos/bundle.sh`, which writes `target/macos/` (see
     [macos.md](macos.md)).
2. **Stage.** Everything goes into `target/dist/<name>/`:
   - The binaries.
   - The user README from `platform/<os>/README.txt`, with the version filled
     in and CRLF line endings on Windows.
   - The third-party notices.
   - Model Viewer's licence texts, `LICENSE-MIT.txt` and
     `LICENSE-APACHE.txt` (MIT OR Apache-2.0).
3. **Sign** (optional, see below).
4. **Zip.** Deflate. Unix permissions are kept, so the macOS executables stay
   executable.
5. **Verify.** The zip is reopened and checked for the expected files, and
   its contents and sizes are printed.
6. **Installer** (unless `--zip-only`): Windows compiles
   `platform/windows/installer.iss` with `ISCC` and signs the setup exe
   with `$MV_SIGN`; macOS makes the disk image with `hdiutil` (signed with
   `$SIGN_IDENTITY` and notarized with `$MV_NOTARY_PROFILE` when set) and
   verifies it.

### Windows installer

- **Per user, no administrator rights:** it installs into
  `%LOCALAPPDATA%\Programs\Model Viewer`, adds a Start menu entry (and,
  optionally, a desktop shortcut) and an uninstaller in Settings → Apps.
  An install in `Program Files` could not update itself, so there is no
  all-users mode.
- **Tasks:** "Open model files" runs `ModelViewer.exe --register`;
  "Show model thumbnails in Explorer" runs `--register --all-users`
  elevated (a UAC prompt; refusing it only skips thumbnails, which the
  Details panel offers again). Silent installs take
  `/VERYSILENT /TASKS=associate,thumbnails`.
- **Upgrades** (running a newer setup over an installed copy): it closes a
  running Model Viewer, and renames a thumbnail DLL that Explorer has
  loaded instead of failing (`*.old`, deleted by the app on its next
  start).
- **Uninstall:** `--unregister --all-users` elevated when the machine-wide
  thumbnail handler is this copy's DLL, then `--unregister`, then the
  files (a DLL still loaded by Explorer moves to `%TEMP%`).
- **Self-updates** of an installed copy use the zip like any other copy;
  the app then updates the version shown in Settings → Apps (the uninstall
  entry `{AppId}_is1`, `register::INSTALLER_KEY`). Keep the installer's
  `AppId`.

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

`.github/workflows/release.yml` builds the zips and installers on
GitHub's runners and publishes them:

```sh
# Version in Cargo.toml must be 0.2.0.
git tag v0.2.0
git push origin v0.2.0
```

- **windows** (`windows-latest`): installs Inno Setup (Chocolatey) if the
  image lacks it, then `cargo xtask dist`.
- **macos** (`macos-latest`, Apple silicon): `cargo xtask dist --universal`,
  then checks the bundle (architectures, `codesign --verify`, the extension's
  Rust symbols, `ModelViewer --help`).
- **Smoke tests**, in both build jobs before the upload (a failure stops
  the release):
  - Windows: a silent install with both tasks (checks the machine-wide
    thumbnail handler points at the installed DLL); a `--screenshot`
    render of the Duck from the installed exe; its thumbnail through the
    real shell (the `shell_thumbnail` example: thumbnail cache and isolated
    `dllhost`); then a silent uninstall (the folder and the handler must
    be gone).
  - macOS: a Metal render; the app copied to /Applications from the
    mounted disk image (checks its `Applications` link and README); a
    Finder-style open (`open -a`, checked through the viewer's
    `opened <path>` log line, plus a screen capture); and the Quick Look
    thumbnail (`qlmanage -t -x`).
  - `cargo xtask check-image --colour 230,190,40` checks that each image
    shows the yellow Duck on a uniform background, so a blank frame or a
    generic file icon fails. The images are kept as `smoke-windows` /
    `smoke-macos` artifacts.
- **release** (tags only): creates the GitHub release with the zips, the
  setup exe, the disk image and `SHA256SUMS.txt` (listing all of them), short download notes and GitHub's generated change
  list. A tag with a hyphen (`v0.2.0-beta.1`) makes a pre-release.

Pull requests that change packaging or platform code (the `paths` list in
the workflow) run the two build jobs and their smoke tests too, without a
release. Formatting, clippy and the tests run for every pull request in
`.github/workflows/ci.yml`.

The tag must match `version` in `Cargo.toml`, or the build fails. Running the
workflow by hand (Actions → Release → Run workflow) builds the zips as
workflow artifacts without making a release, for checking a build. The
builds are unsigned (macOS ad hoc); the release notes say so.

## What the updater relies on

Installed copies update themselves from the latest GitHub release
(`crates/mv-viewer/src/update/`). They find their download by name, so keep:

- the tag `v<version>` (semver; pre-releases are never offered),
- the zip names `ModelViewer-<version>-windows-x64.zip` and
  `ModelViewer-<version>-macos-universal.zip` (or `-macos-arm64` /
  `-macos-x86_64`), each with one top-level folder holding the files as
  `cargo xtask dist` lays them out,
- `SHA256SUMS.txt` listing both zips (`sha256sum` format).

The installers are extra assets; the updater ignores them.

To try an update against the latest release without publishing one, run a
packaged copy with `MODELVIEWER_FAKE_VERSION=0.0.1` (it then believes it is
older); set `APPDATA` (Windows) or `HOME` (macOS) to a scratch folder to keep
the settings file out of your profile.

## Before a release

- [ ] Set the version in `Cargo.toml` (`[workspace.package]`).
- [ ] `cargo fmt --all --check`, `cargo clippy --workspace --all-targets`,
      `cargo test --workspace`.
- [ ] Run the Release workflow by hand and download its zips (or
      `cargo xtask dist` locally on each platform).
- [ ] On a clean machine or account:
  - Windows: run the setup exe (both tasks), start from the Start menu,
    open a model, check thumbnails, uninstall from Settings → Apps; and
    from the zip, Register and Turn on thumbnails;
  - macOS: open the disk image, drag the app to Applications, open it
    once, check thumbnails.
- [ ] Tag and push (`git tag v<version>`, `git push origin v<version>`).
- [ ] Sign (below), or keep the release notes' unsigned-build warning.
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
DLL, and some security tools check DLLs separately. `dist` runs `$MV_SIGN`
on each file after staging, with the file path appended. Arguments are split
on spaces, so pass a thumbprint rather than a subject name with spaces:

```powershell
$env:MV_SIGN = "signtool sign /fd SHA256 /sha1 <cert thumbprint> /tr http://timestamp.digicert.com /td SHA256"
cargo xtask dist
```

- **Certificate:**
  - An OV or EV code-signing certificate from a certificate authority.
  - Or Azure Trusted Signing, through its `signtool` dlib or the
    `Invoke-TrustedSigning` PowerShell module, wrapped in a small script set
    as `MV_SIGN`.
  - Since 2023, certificate keys live on hardware tokens or in cloud HSMs.
- **Timestamp** (`/tr`): keeps signatures valid after the certificate
  expires.
- **SmartScreen:** an OV certificate still shows the warning until the
  publisher builds up reputation. EV certificates used to skip that and no
  longer do reliably.
- **`signtool`:** comes with the Windows SDK (it is in the same kit as
  `rc.exe`, which the build already uses).

Not tested: no certificate was available. The `MV_SIGN` hook was checked
with a stand-in command.

### macOS (Developer ID + notarization)

Needs an Apple Developer Program membership and a **Developer ID
Application** certificate in the keychain.

```sh
# Once: store notarization credentials (app-specific password or API key).
xcrun notarytool store-credentials modelviewer --apple-id <id> --team-id <team>

SIGN_IDENTITY="Developer ID Application: <Name> (<TEAM>)" \
MV_NOTARY_PROFILE=modelviewer \
cargo xtask dist --universal
```

- **Signing:** with a real identity, `bundle.sh` signs with the hardened
  runtime (`--options runtime`) and a secure timestamp, which notarization
  requires. The extension is signed first, with its sandbox entitlements,
  then the app.
- **Notarization:** with `MV_NOTARY_PROFILE` set, `dist` submits the zip
  (`notarytool submit --wait`), staples the ticket to the app
  (`stapler staple`) and zips again, so the shipped zip carries a stapled
  app.
- **Bundle identifier:** set `BUNDLE_ID` to a reverse-DNS name you own. The
  default `local.modelviewer.ModelViewer` is a placeholder.

Not tested: the macOS build has not run yet (see [macos.md](macos.md)), and
no Apple certificate was available.

## Later

- **MSIX:** a packaged app could register the thumbnail handler without
  the administrator step, but needs a trusted signature to install.
- **Disk image layout:** a background picture and icon positions.
- **Signing in CI:** pass certificates to the release workflow as secrets
  (Windows `MV_SIGN` with Trusted Signing, macOS `SIGN_IDENTITY` +
  `MV_NOTARY_PROFILE` with an imported keychain).
