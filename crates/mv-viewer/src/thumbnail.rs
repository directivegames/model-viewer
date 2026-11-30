//! `--thumbnail`: a file manager's thumbnailer (Linux: GNOME Files, KDE
//! Dolphin and others run the command in the installed `.thumbnailer`
//! file). Drawn on the CPU by `mv-thumb`, as Explorer and Finder
//! thumbnails are, so it needs no GPU or display.

use std::path::Path;

/// Renders `model`'s thumbnail, `size` pixels square, to the PNG `out`.
pub fn run(size: u32, model: &Path, out: &Path) -> Result<(), String> {
    let options = mv_thumb::ThumbOptions {
        size: size.clamp(16, 1024),
        ..Default::default()
    };
    let img =
        mv_thumb::render_file(model, &options).map_err(|e| format!("{}: {e}", model.display()))?;
    image::save_buffer_with_format(
        out,
        &img.pixels,
        img.width,
        img.height,
        image::ExtendedColorType::Rgba8,
        image::ImageFormat::Png,
    )
    .map_err(|e| format!("{}: {e}", out.display()))
}
