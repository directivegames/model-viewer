//! Loads every model file under the given folders (every extension in
//! `mv_core::FILE_EXTENSIONS`: glTF, FBX, USD) and reports which fail and
//! which load with warnings, and what `mv_core::check` finds. For checking
//! loader coverage:
//!
//! ```text
//! cargo run --release -p mv-core --example survey -- <folder>...
//! ```

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for e in entries.flatten() {
        let p = e.path();
        if p.is_dir() {
            if p.file_name()
                .is_some_and(|n| n == "node_modules" || n == ".git")
            {
                continue;
            }
            walk(&p, out);
        } else if p.extension().and_then(|x| x.to_str()).is_some_and(|x| {
            mv_core::FILE_EXTENSIONS
                .iter()
                .any(|e| x.eq_ignore_ascii_case(e))
        }) {
            out.push(p);
        }
    }
}

/// Groups messages that differ only in numbers.
fn kind(message: &str) -> String {
    message
        .chars()
        .map(|c| if c.is_ascii_digit() { '#' } else { c })
        .collect::<String>()
        .chars()
        .take(90)
        .collect()
}

fn main() {
    let mut files = Vec::new();
    for dir in std::env::args().skip(1) {
        walk(Path::new(&dir), &mut files);
    }
    let options = mv_core::LoadOptions::default();
    let (mut ok, mut failed) = (0, 0);
    let mut errors: BTreeMap<String, Vec<PathBuf>> = BTreeMap::new();
    let mut warnings: BTreeMap<String, Vec<PathBuf>> = BTreeMap::new();
    let mut checks: BTreeMap<String, Vec<PathBuf>> = BTreeMap::new();
    let start = std::time::Instant::now();
    for f in &files {
        match mv_core::load_path(f, &options) {
            Ok(scene) => {
                ok += 1;
                for w in &scene.warnings {
                    warnings.entry(kind(&w.0)).or_default().push(f.clone());
                }
                for issue in mv_core::check::check(&scene) {
                    // Without the names after "in", so findings group.
                    let what = issue.message.split(" in ").next().unwrap_or_default();
                    checks
                        .entry(format!("{:?}: {}", issue.severity, kind(what)))
                        .or_default()
                        .push(f.clone());
                }
            }
            Err(e) => {
                failed += 1;
                errors
                    .entry(kind(&e.to_string()))
                    .or_default()
                    .push(f.clone());
            }
        }
    }
    println!(
        "{} files: {ok} loaded, {failed} failed ({:.1} s)",
        files.len(),
        start.elapsed().as_secs_f64()
    );
    for (title, map) in [
        ("ERRORS", &errors),
        ("WARNINGS", &warnings),
        ("CHECKS", &checks),
    ] {
        println!("\n{title}");
        for (k, v) in map {
            let mut unique = v.clone();
            unique.dedup();
            println!(
                "  {:>5}x {k}\n         e.g. {}",
                unique.len(),
                unique[0].display()
            );
        }
    }
}
