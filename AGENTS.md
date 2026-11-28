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
