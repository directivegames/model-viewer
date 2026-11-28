//! Embeds the app icon and version information in ModelViewer.exe (Windows).
//! Uses the Windows SDK's resource compiler (rc.exe), which comes with the
//! Visual Studio C++ build tools; if it is missing the build still succeeds,
//! without the icon.

fn main() {
    let icon = "../../assets/icon/ModelViewer.ico";
    println!("cargo:rerun-if-changed={icon}");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let mut res = winresource::WindowsResource::new();
    res.set_icon(icon)
        .set("FileDescription", "Model Viewer")
        .set("ProductName", "Model Viewer")
        .set("OriginalFilename", "ModelViewer.exe");
    if let Err(e) = res.compile() {
        println!("cargo:warning=could not embed the app icon: {e}");
    }
}
