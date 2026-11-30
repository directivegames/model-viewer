//! Compiles the vendored Basis Universal transcoder (C++), its single-file
//! zstd decompressor (C) and our C shim. Needs a C/C++ compiler (MSVC on
//! Windows, Xcode command line tools on macOS); no libclang/bindgen.

fn main() {
    // The web version decodes with the pure-Rust `basisu` crate instead
    // (there is no C++ library for wasm32).
    if std::env::var("CARGO_CFG_TARGET_ARCH").as_deref() == Ok("wasm32") {
        return;
    }
    let vendor = "vendor/basis_universal";
    println!("cargo:rerun-if-changed=src/shim.cpp");
    println!("cargo:rerun-if-changed={vendor}");

    // Only RGBA32 output is used; drop the GPU block formats nobody here
    // decodes to, which also keeps the binaries smaller.
    let defines = [
        ("BASISD_SUPPORT_KTX2", "1"),
        ("BASISD_SUPPORT_KTX2_ZSTD", "1"),
        ("BASISD_SUPPORT_PVRTC1", "0"),
        ("BASISD_SUPPORT_PVRTC2", "0"),
        ("BASISD_SUPPORT_ATC", "0"),
        ("BASISD_SUPPORT_FXT1", "0"),
    ];

    let mut cpp = cc::Build::new();
    cpp.cpp(true)
        .std("c++17")
        .file(format!("{vendor}/transcoder/basisu_transcoder.cpp"))
        .file("src/shim.cpp")
        .include(vendor)
        .warnings(false);
    let mut c = cc::Build::new();
    c.file(format!("{vendor}/zstd/zstddeclib.c"))
        .warnings(false);
    for (k, v) in defines {
        cpp.define(k, v);
        c.define(k, v);
    }
    if cpp.get_compiler().is_like_msvc() {
        cpp.flag("/EHsc").flag("/bigobj");
    } else {
        cpp.flag("-fno-strict-aliasing");
    }
    c.compile("mv_zstd");
    cpp.compile("mv_basisu");
}
