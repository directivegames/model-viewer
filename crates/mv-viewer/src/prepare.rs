//! CPU-side work done on a background thread before upload: loading the model
//! and building texture mip chains.

use std::path::{Path, PathBuf};

use mv_core::{Image, LoadOptions, Scene};

/// A loaded model plus mip chains for its images, ready for GPU upload.
pub struct Prepared {
    pub path: PathBuf,
    pub scene: Scene,
    /// One entry per `scene.images` entry.
    pub mips: Vec<Option<MipChain>>,
    pub load_ms: f64,
    /// What the checks found (`mv_core::check`).
    pub issues: Vec<mv_core::check::Issue>,
}

pub struct MipChain {
    pub width: u32,
    pub height: u32,
    /// RGBA8 data per level, largest first.
    pub levels: Vec<Vec<u8>>,
}

/// Loads a model file, or downloads and loads the model at a URL (see
/// [`remote`](crate::remote)), and prepares its textures. `downloading`
/// reports the download: bytes so far and the total if known, then `None`
/// once it is done and loading starts.
#[cfg(not(target_arch = "wasm32"))]
pub fn load(
    path: &Path,
    downloading: &mut dyn FnMut(Option<(u64, Option<u64>)>),
) -> Result<Prepared, String> {
    let Some(url) = crate::remote::as_url(path) else {
        return prepare(path).map_err(|e| e.to_string());
    };
    let download = crate::remote::fetch(url, &mut |done, total| {
        downloading(Some((done, total)));
    })?;
    let mut prepared = prepare(&download.file).map_err(|e| e.to_string())?;
    // An FBX or USD file's textures are separate files: fetch the ones it
    // refers to from beside it and load it again.
    let missing = std::mem::take(&mut prepared.scene.missing_files);
    if !missing.is_empty()
        && crate::remote::fetch_missing(&download, &missing, &mut |done, total| {
            downloading(Some((done, total)));
        }) > 0
    {
        prepared = prepare(&download.file).map_err(|e| e.to_string())?;
    }
    downloading(None);
    prepared.path = path.to_path_buf();
    Ok(prepared)
}

/// An animation clip without a mesh opens too: the view shows its skeleton.
fn options() -> LoadOptions {
    LoadOptions {
        animation_only: true,
        ..Default::default()
    }
}

/// Loads a model file and prepares its textures.
#[cfg_attr(target_arch = "wasm32", allow(dead_code))]
pub fn prepare(path: &Path) -> mv_core::Result<Prepared> {
    let start = web_time::Instant::now();
    let scene = mv_core::load_path(path, &options())?;
    Ok(finish(path, scene, start))
}

/// Loads a model from memory (the web version: a dropped or picked file,
/// or a download) with the files it refers to (paths relative to it, see
/// [`mv_core::load_slice_with_files`]), and prepares its textures. `name`
/// is shown as its file name.
#[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
pub fn prepare_bytes(
    name: &str,
    bytes: &[u8],
    files: &[(String, Vec<u8>)],
) -> mv_core::Result<Prepared> {
    let start = web_time::Instant::now();
    let scene = mv_core::load_slice_with_files(bytes, files, &options())?;
    Ok(finish(Path::new(name), scene, start))
}

fn finish(path: &Path, scene: Scene, start: web_time::Instant) -> Prepared {
    let srgb = srgb_images(&scene);
    let mips = scene
        .images
        .iter()
        .zip(&srgb)
        .map(|(img, &srgb)| img.as_ref().map(|img| build_mips(img, srgb)))
        .collect();
    let issues = mv_core::check::check(&scene);
    Prepared {
        path: path.to_path_buf(),
        scene,
        mips,
        issues,
        load_ms: start.elapsed().as_secs_f64() * 1000.0,
    }
}

/// Which images hold sRGB colour (used as base colour or emissive textures).
/// Their mips are averaged in linear space.
fn srgb_images(scene: &Scene) -> Vec<bool> {
    let mut srgb = vec![false; scene.images.len()];
    for m in &scene.materials {
        for r in [m.base_color_texture, m.emissive_texture]
            .into_iter()
            .flatten()
        {
            if let Some(i) = scene.textures.get(r.texture).and_then(|t| t.image)
                && let Some(s) = srgb.get_mut(i)
            {
                *s = true;
            }
        }
    }
    srgb
}

fn srgb_to_linear(v: u8) -> f32 {
    let c = v as f32 / 255.0;
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

fn linear_to_srgb(c: f32) -> u8 {
    let c = c.clamp(0.0, 1.0);
    let s = if c <= 0.003_130_8 {
        c * 12.92
    } else {
        1.055 * c.powf(1.0 / 2.4) - 0.055
    };
    (s * 255.0 + 0.5) as u8
}

/// Builds a full mip chain with a 2×2 box filter.
pub fn build_mips(img: &Image, srgb: bool) -> MipChain {
    let lut: [f32; 256] = std::array::from_fn(|i| {
        if srgb {
            srgb_to_linear(i as u8)
        } else {
            i as f32 / 255.0
        }
    });
    let mut levels = vec![img.rgba.clone()];
    let (mut w, mut h) = (img.width, img.height);
    while w > 1 || h > 1 {
        let (nw, nh) = ((w / 2).max(1), (h / 2).max(1));
        let src = levels.last().unwrap();
        let mut dst = Vec::with_capacity((nw * nh * 4) as usize);
        for y in 0..nh {
            for x in 0..nw {
                let mut sum = [0.0f32; 4];
                let xs = [(2 * x).min(w - 1), (2 * x + 1).min(w - 1)];
                let ys = [(2 * y).min(h - 1), (2 * y + 1).min(h - 1)];
                for sy in ys {
                    for sx in xs {
                        let i = ((sy * w + sx) * 4) as usize;
                        for c in 0..3 {
                            sum[c] += lut[src[i + c] as usize];
                        }
                        sum[3] += src[i + 3] as f32;
                    }
                }
                for s in &sum[..3] {
                    let v = s / 4.0;
                    dst.push(if srgb {
                        linear_to_srgb(v)
                    } else {
                        (v * 255.0 + 0.5) as u8
                    });
                }
                dst.push((sum[3] / 4.0 + 0.5) as u8);
            }
        }
        levels.push(dst);
        (w, h) = (nw, nh);
    }
    MipChain {
        width: img.width,
        height: img.height,
        levels,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mip_chain_sizes() {
        let img = Image {
            name: None,
            width: 5,
            height: 2,
            rgba: vec![200; 5 * 2 * 4],
        };
        let chain = build_mips(&img, true);
        let sizes: Vec<usize> = chain.levels.iter().map(Vec::len).collect();
        assert_eq!(sizes, vec![40, 8, 4]);
        // A flat colour stays the same at every level.
        assert!(chain.levels.iter().all(|l| l.iter().all(|&v| v == 200)));
    }
}
