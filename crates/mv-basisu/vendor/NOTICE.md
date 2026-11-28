# Vendored third-party code

## Basis Universal transcoder

- Files: `basis_universal/transcoder/*`
- Upstream: https://github.com/BinomialLLC/basis_universal, transcoder
  version 2.50 (`BASISD_LIB_VERSION 250` in `basisu_transcoder_internal.h`).
- Copied unmodified from the `vendored/basis_universal` folder of the
  `basisu_c_sys` 0.9.1 crate on crates.io.
- Licence: Apache License 2.0 (header of every file;
  http://www.apache.org/licenses/LICENSE-2.0). Copyright Binomial LLC.

## Zstandard decompressor

- Files: `basis_universal/zstd/zstddeclib.c`, `zstd.h`, `zstd_errors.h`
  (the single-file decompressor shipped with Basis Universal), plus its
  `LICENSE`.
- Licence: BSD (see `basis_universal/zstd/LICENSE`) or GPLv2, at our choice;
  we use BSD. Copyright Meta Platforms, Inc. and affiliates.
