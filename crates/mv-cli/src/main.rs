//! `mv-thumb`: render a model file's thumbnail to a PNG.

use std::path::PathBuf;
use std::process::ExitCode;
use std::time::Instant;

use mv_thumb::ThumbOptions;

const USAGE: &str = "\
Usage: mv-thumb <model> <out.png> [options]

Models: glTF (.glb, .gltf), FBX (.fbx), USD (.usd, .usda, .usdc, .usdz),
MagicaVoxel (.vox), PLY (.ply), Gaussian splats (.ply, .splat, .spz).

Options:
  --size <px>          Output width and height (default 256)
  --background <hex>   RRGGBB or RRGGBBAA (default transparent)
  --yaw <degrees>      Camera angle around the model (default 35)
  --pitch <degrees>    Camera angle above the horizon (default 20)
  --supersample <n>    Samples per pixel along each axis, 1-4 (default 3)
  -h, --help           Show this help";

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("mv-thumb: {e}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> Result<(), String> {
    let mut args = std::env::args().skip(1);
    let mut positional: Vec<PathBuf> = Vec::new();
    let mut opts = ThumbOptions::default();

    while let Some(arg) = args.next() {
        let mut value = |name: &str| {
            args.next()
                .ok_or_else(|| format!("{name} needs a value\n\n{USAGE}"))
        };
        match arg.as_str() {
            "-h" | "--help" => {
                println!("{USAGE}");
                return Ok(());
            }
            "--size" => opts.size = parse(&value("--size")?, "--size")?,
            "--yaw" => opts.yaw_degrees = parse(&value("--yaw")?, "--yaw")?,
            "--pitch" => opts.pitch_degrees = parse(&value("--pitch")?, "--pitch")?,
            "--supersample" => opts.supersample = parse(&value("--supersample")?, "--supersample")?,
            "--background" => opts.background = parse_color(&value("--background")?)?,
            s if s.starts_with('-') => return Err(format!("unknown option {s}\n\n{USAGE}")),
            _ => positional.push(PathBuf::from(arg)),
        }
    }
    let [input, output] = positional.as_slice() else {
        return Err(USAGE.to_string());
    };

    let start = Instant::now();
    let mut scene = mv_core::load_path(input, &mv_thumb::load_options())
        .map_err(|e| format!("{}: {e}", input.display()))?;
    // Skinned and morphed models in their rest pose.
    mv_core::anim::bake_rest_pose(&mut scene);
    let loaded = start.elapsed();
    for w in &scene.warnings {
        eprintln!("warning: {w}");
    }
    let img = mv_thumb::render(&scene, &opts);
    let total = start.elapsed();

    image::save_buffer(
        output,
        &img.pixels,
        img.width,
        img.height,
        image::ExtendedColorType::Rgba8,
    )
    .map_err(|e| format!("{}: {e}", output.display()))?;

    eprintln!(
        "{} -> {} ({}x{}, {} triangles, load {:.0} ms, render {:.0} ms)",
        input.display(),
        output.display(),
        img.width,
        img.height,
        scene.info.triangles,
        loaded.as_secs_f64() * 1000.0,
        (total - loaded).as_secs_f64() * 1000.0,
    );
    Ok(())
}

fn parse<T: std::str::FromStr>(s: &str, name: &str) -> Result<T, String> {
    s.parse()
        .map_err(|_| format!("{name}: invalid value `{s}`"))
}

fn parse_color(s: &str) -> Result<[u8; 4], String> {
    let hex = s.trim_start_matches('#');
    if !hex.is_ascii() {
        return Err(format!("--background: invalid colour `{s}`"));
    }
    let byte = |i: usize| {
        u8::from_str_radix(&hex[i..i + 2], 16)
            .map_err(|_| format!("--background: invalid colour `{s}`"))
    };
    match hex.len() {
        6 => Ok([byte(0)?, byte(2)?, byte(4)?, 255]),
        8 => Ok([byte(0)?, byte(2)?, byte(4)?, byte(6)?]),
        _ => Err(format!(
            "--background: expected RRGGBB or RRGGBBAA, got `{s}`"
        )),
    }
}
