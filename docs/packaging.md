# Packaging

```sh
cargo xtask dist               # zip for this platform, in target/dist/
cargo xtask dist --universal   # macOS: Apple silicon + Intel in one app
cargo xtask notices            # only THIRD-PARTY-NOTICES.txt
```

`xtask/` is a small workspace crate that holds the packaging commands. It is
not shipped. `.cargo/config.toml` adds the `cargo xtask` alias, and plain
`cargo build` skips the crate (`default-members`).

## What `dist` makes

| Platform | Zip | Contents of its single top-level folder |
|---|---|---|
| Windows | `ModelViewer-<version>-windows-x64.zip` | `ModelViewer.exe`, `ModelViewerShell.dll`, `README.txt`, `THIRD-PARTY-NOTICES.txt` |
| macOS | `ModelViewer-<version>-macos-<arm64\|x86_64\|universal>.zip` | `ModelViewer.app` (with the Quick Look extension), `README.txt`, `THIRD-PARTY-NOTICES.txt` |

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
   - `LICENSE.txt`, if the repository has a licence file.
3. **Sign** (optional, see below).
4. **Zip.** Deflate. Unix permissions are kept, so the macOS executables stay
   executable.
5. **Verify.** The zip is reopened and checked for the expected files, and
   its contents and sizes are printed.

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

## Before a release

- [ ] **Choose a licence for Model Viewer.** The repository has none. `dist`
      warns and ships without one until a `LICENSE` file exists.
- [ ] Set the version in `Cargo.toml` (`[workspace.package]`).
- [ ] `cargo fmt --all --check`, `cargo clippy --workspace --all-targets`,
      `cargo test --workspace`.
- [ ] `cargo xtask dist` on Windows, and on a Mac (`--universal`).
- [ ] Unzip on a clean machine or account:
  - start the viewer, open a model;
  - Windows: Register and Turn on thumbnails from the unzipped folder;
  - macOS: copy to /Applications, open once, check thumbnails.
- [ ] Sign (below), or say in the release notes that the builds are
      unsigned.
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

- **Windows installer:** MSIX or MSI. An MSIX package could also register
  the thumbnail handler without the administrator step.
- **macOS disk image:** a `.dmg` with an Applications link instead of the
  zip.
- **CI:** a GitHub Actions workflow running `cargo xtask dist` on Windows and
  macOS runners. The repository has no remote yet.
