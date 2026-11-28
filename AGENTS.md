# model-viewer

Rust cargo workspace for a glTF model viewer with Explorer/Finder thumbnails.
Design and roadmap: `docs/PLAN.md`. Build and usage: `README.md`.

- Default branch: `main`.
- Run `cargo fmt --all`, `cargo clippy --workspace --all-targets` and
  `cargo test --workspace` before committing.
- `mv-core` and `mv-thumb` must stay platform-independent: no windowing, GPU or
  OS APIs. Platform code goes in `mv-viewer`, `mv-shell-win` and
  `platform/macos/`.
- Code that runs inside Explorer or Quick Look (the thumbnail paths) must never
  panic across an FFI boundary: catch errors and return a failure code.
  Release builds use `panic = "abort"`.
- Keep the dependency list small; every new crate is compiled into shipped
  binaries. Prefer `default-features = false` and enable only what is used.
- Test models in `tests/models/` keep their upstream licence files. Add new
  ones to `tests/models/README.md`.
- To check thumbnail output, render every test model with
  `cargo run --release -p mv-cli -- <model> <out.png>` and look at the images.
- To check viewer rendering or UI changes without a window, use
  `ModelViewer --screenshot <out.png> [--no-ui] [--shading normals] [--wireframe] <model>`
  and look at the images. It needs a GPU (or a software adapter).
- `crates/mv-viewer/src/shader.wgsl` is validated by a unit test with `naga`;
  keep that test passing. Uniform structs in `renderer.rs` must match the WGSL
  layouts field for field.
- Release builds of `ModelViewer` use the Windows GUI subsystem: stdout and
  stderr are only visible when redirected. Never show a blocking dialog in a
  command-line mode.
