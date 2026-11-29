//! `cargo xtask check-image <png> [--min-coverage <percent>]`: fails unless
//! the image shows something, for smoke tests that render a model in CI.
//!
//! The background is taken from the image's corners (they must agree); the
//! coverage is the share of pixels that differ clearly from it. A blank,
//! black or flat image, or one whose corners disagree (no uniform
//! background), fails.

use std::path::Path;

/// A pixel counts as covered when its RGBA differs from the background by
/// more than this (sum of absolute channel differences).
const THRESHOLD: u32 = 40;

pub struct Report {
    pub width: u32,
    pub height: u32,
    pub coverage: f64,
    pub colours: usize,
}

/// `colour`: if given, at least 10% of the covered pixels must be close to
/// it (sum of channel differences up to 120), so that a generic file icon
/// does not pass for a model's thumbnail.
pub fn check(path: &Path, min_coverage: f64, colour: Option<[u8; 3]>) -> Result<Report, String> {
    let img = image::open(path)
        .map_err(|e| format!("{}: {e}", path.display()))?
        .into_rgba8();
    let (w, h) = img.dimensions();
    if w < 16 || h < 16 {
        return Err(format!("{}: {w}x{h} is too small", path.display()));
    }
    let corners = [
        img.get_pixel(0, 0).0,
        img.get_pixel(w - 1, 0).0,
        img.get_pixel(0, h - 1).0,
        img.get_pixel(w - 1, h - 1).0,
    ];
    let bg = corners[0];
    let diff = |a: [u8; 4], b: [u8; 4]| -> u32 {
        a.iter()
            .zip(b)
            .map(|(&x, y)| u32::from(x.abs_diff(y)))
            .sum()
    };
    if corners.iter().any(|&c| diff(c, bg) > THRESHOLD) {
        return Err(format!(
            "{}: the corners differ ({corners:?}); expected a uniform background",
            path.display()
        ));
    }
    let mut covered = 0u64;
    let mut matching = 0u64;
    let mut colours = std::collections::HashSet::new();
    for p in img.pixels() {
        if diff(p.0, bg) > THRESHOLD {
            covered += 1;
            if let Some([r, g, b]) = colour
                && diff([p.0[0], p.0[1], p.0[2], 0], [r, g, b, 0]) <= 120
            {
                matching += 1;
            }
            // Coarse colour buckets: is there shading, or one flat colour?
            colours.insert([p.0[0] >> 3, p.0[1] >> 3, p.0[2] >> 3]);
        }
    }
    let coverage = covered as f64 * 100.0 / f64::from(w * h);
    let report = Report {
        width: w,
        height: h,
        coverage,
        colours: colours.len(),
    };
    if coverage < min_coverage {
        return Err(format!(
            "{}: only {coverage:.1}% of the pixels differ from the background \
             (need {min_coverage}%)",
            path.display()
        ));
    }
    if let Some(c) = colour {
        let share = matching as f64 * 100.0 / covered.max(1) as f64;
        if share < 10.0 {
            return Err(format!(
                "{}: only {share:.1}% of the covered pixels are close to {c:?}",
                path.display()
            ));
        }
    }
    if report.colours < 16 {
        return Err(format!(
            "{}: only {} colours outside the background; expected shading",
            path.display(),
            report.colours
        ));
    }
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn save(name: &str, img: &image::RgbaImage) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("xtask-check-image-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(name);
        img.save(&path).unwrap();
        path
    }

    #[test]
    fn blank_image_fails() {
        let img = image::RgbaImage::from_pixel(64, 64, image::Rgba([0, 0, 0, 0]));
        assert!(check(&save("blank.png", &img), 5.0, None).is_err());
    }

    #[test]
    fn shaded_disc_passes() {
        let img = image::RgbaImage::from_fn(64, 64, |x, y| {
            let (dx, dy) = (x as f32 - 32.0, y as f32 - 32.0);
            if dx * dx + dy * dy < 400.0 {
                image::Rgba([(x * 4) as u8, (y * 4) as u8, 200, 255])
            } else {
                image::Rgba([30, 30, 30, 255])
            }
        });
        let r = check(&save("disc.png", &img), 5.0, None).unwrap();
        assert!(r.coverage > 25.0 && r.coverage < 35.0, "{}", r.coverage);
        let path = save("disc2.png", &img);
        assert!(check(&path, 5.0, Some([128, 128, 200])).is_ok());
        assert!(check(&path, 5.0, Some([250, 250, 0])).is_err());
    }

    #[test]
    fn flat_colour_fails() {
        let img = image::RgbaImage::from_fn(64, 64, |x, _| {
            if x < 32 {
                image::Rgba([255, 0, 0, 255])
            } else {
                image::Rgba([0, 0, 0, 255])
            }
        });
        // Corners disagree.
        assert!(check(&save("halves.png", &img), 5.0, None).is_err());
    }
}
