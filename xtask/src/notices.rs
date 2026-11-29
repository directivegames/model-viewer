//! THIRD-PARTY-NOTICES.txt: the licences of everything compiled into the
//! shipped binaries.
//!
//! The crate list comes from `cargo metadata`: the normal (not build or dev)
//! dependencies of the shipped crates, for each target platform, without
//! proc-macro crates (they run at compile time; none of their code is in the
//! binaries) and without this workspace's own crates. Licence texts are the
//! files each package ships (LICENSE*, COPYING*, NOTICE*, font licences);
//! identical texts are printed once. Code vendored inside a crate whose
//! licence file is missing from the package (meshoptimizer, Basis Universal,
//! zstd) is added from the source headers.

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::Value;

/// The workspace crates whose code ships, and so whose dependencies count.
pub const SHIPPED: &[&str] = &["mv-viewer", "mv-shell-win", "mv-quicklook"];

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Package {
    pub name: String,
    pub version: String,
    pub license: String,
    pub repository: String,
    dir: PathBuf,
}

/// The third-party packages linked into the shipped crates for `targets`
/// (Rust target triples), sorted by name and version.
pub fn packages(root: &Path, targets: &[String]) -> Result<Vec<Package>, String> {
    let mut all = BTreeSet::new();
    for target in targets {
        let out = Command::new(crate::cargo())
            .current_dir(root)
            .args(["metadata", "--format-version", "1", "--locked"])
            .args(["--filter-platform", target])
            .output()
            .map_err(|e| format!("cargo metadata: {e}"))?;
        if !out.status.success() {
            return Err(format!(
                "cargo metadata failed: {}",
                String::from_utf8_lossy(&out.stderr)
            ));
        }
        let meta: Value =
            serde_json::from_slice(&out.stdout).map_err(|e| format!("cargo metadata: {e}"))?;
        all.extend(shipped_packages(&meta)?);
    }
    Ok(all.into_iter().collect())
}

fn shipped_packages(meta: &Value) -> Result<Vec<Package>, String> {
    let bad = || "unexpected cargo metadata output".to_string();
    let packages: BTreeMap<&str, &Value> = meta["packages"]
        .as_array()
        .ok_or_else(bad)?
        .iter()
        .filter_map(|p| Some((p["id"].as_str()?, p)))
        .collect();
    let nodes: BTreeMap<&str, &Value> = meta["resolve"]["nodes"]
        .as_array()
        .ok_or_else(bad)?
        .iter()
        .filter_map(|n| Some((n["id"].as_str()?, n)))
        .collect();
    let members: HashSet<&str> = meta["workspace_members"]
        .as_array()
        .ok_or_else(bad)?
        .iter()
        .filter_map(Value::as_str)
        .collect();

    let mut stack: Vec<&str> = members
        .iter()
        .copied()
        .filter(|id| {
            packages
                .get(id)
                .and_then(|p| p["name"].as_str())
                .is_some_and(|n| SHIPPED.contains(&n))
        })
        .collect();
    let mut seen = HashSet::new();
    while let Some(id) = stack.pop() {
        if !seen.insert(id) {
            continue;
        }
        let Some(node) = nodes.get(id) else { continue };
        for dep in node["deps"].as_array().into_iter().flatten() {
            let normal = dep["dep_kinds"]
                .as_array()
                .into_iter()
                .flatten()
                .any(|k| k["kind"].is_null());
            if let (true, Some(pkg)) = (normal, dep["pkg"].as_str()) {
                stack.push(pkg);
            }
        }
    }

    let mut out = Vec::new();
    for id in seen {
        if members.contains(id) {
            continue;
        }
        let p = packages.get(id).ok_or_else(bad)?;
        let proc_macro = p["targets"].as_array().into_iter().flatten().any(|t| {
            t["kind"]
                .as_array()
                .into_iter()
                .flatten()
                .any(|k| k == "proc-macro")
        });
        if proc_macro {
            continue;
        }
        let text = |key: &str| p[key].as_str().unwrap_or("").to_string();
        let manifest = p["manifest_path"].as_str().ok_or_else(bad)?;
        out.push(Package {
            name: text("name"),
            version: text("version"),
            license: text("license"),
            repository: text("repository"),
            dir: Path::new(manifest).parent().ok_or_else(bad)?.to_path_buf(),
        });
    }
    Ok(out)
}

/// Licence files a package ships: in its root, and in a `fonts/`,
/// `license/` or `licenses/` folder (egui's default fonts keep theirs in
/// `fonts/`).
fn license_files(dir: &Path) -> Vec<PathBuf> {
    let is_license = |name: &str| {
        let n = name.to_ascii_lowercase();
        [
            "license",
            "licence",
            "copying",
            "notice",
            "copyright",
            "ofl",
            "ufl",
            "unlicense",
        ]
        .iter()
        .any(|p| n.starts_with(p))
    };
    let mut files = Vec::new();
    let list = |d: &Path| -> Vec<PathBuf> {
        let mut v: Vec<PathBuf> = std::fs::read_dir(d)
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.is_file())
            .collect();
        v.sort();
        v
    };
    for f in list(dir) {
        if f.file_name()
            .and_then(|n| n.to_str())
            .is_some_and(is_license)
        {
            files.push(f);
        }
    }
    for sub in ["fonts", "license", "licenses", "LICENSES"] {
        for f in list(&dir.join(sub)) {
            let name = f.file_name().and_then(|n| n.to_str()).unwrap_or("");
            let txt = f.extension().is_some_and(|e| e.eq_ignore_ascii_case("txt"));
            if is_license(name) || (sub == "fonts" && txt) {
                files.push(f);
            }
        }
    }
    files
}

/// A licence text of vendored code, with who it belongs to.
struct Extra {
    title: String,
    license: String,
    text: String,
}

/// Licences of C/C++ code vendored in crates, taken from the sources.
fn extras(root: &Path, packages: &[Package]) -> Result<Vec<Extra>, String> {
    let mut extras = Vec::new();

    // meshoptimizer, inside the `meshopt` crate: MIT, the licence is the
    // comment block at the end of meshoptimizer.h.
    if let Some(p) = packages.iter().find(|p| p.name == "meshopt") {
        let header = p.dir.join("vendor/src/meshoptimizer.h");
        let src =
            std::fs::read_to_string(&header).map_err(|e| format!("{}: {e}", header.display()))?;
        let text = trailing_license_comment(&src)
            .ok_or_else(|| format!("{}: licence comment not found", header.display()))?;
        extras.push(Extra {
            title: format!("meshoptimizer (vendored in meshopt {})", p.version),
            license: "MIT".into(),
            text,
        });
    }

    // Basis Universal transcoder and zstd, vendored in mv-basisu.
    let vendor = root.join("crates/mv-basisu/vendor/basis_universal");
    let basis = vendor.join("transcoder/basisu_transcoder.cpp");
    let src = std::fs::read_to_string(&basis).map_err(|e| format!("{}: {e}", basis.display()))?;
    let copyright = src
        .lines()
        .take(10)
        .find(|l| l.contains("Copyright"))
        .map(|l| l.trim_start_matches('/').trim().to_string())
        .ok_or_else(|| format!("{}: no copyright line", basis.display()))?;
    extras.push(Extra {
        title: "Basis Universal transcoder (vendored in mv-basisu)".into(),
        license: "Apache-2.0".into(),
        text: format!(
            "{copyright}\n\nLicensed under the Apache License, Version 2.0; the full text is \
             printed in this file (see the Apache-2.0 licence of the crates listed above) \
             and at http://www.apache.org/licenses/LICENSE-2.0\n"
        ),
    });
    let zstd = vendor.join("zstd/LICENSE");
    extras.push(Extra {
        title: "Zstandard decompressor (vendored in mv-basisu)".into(),
        license: "BSD-3-Clause".into(),
        text: std::fs::read_to_string(&zstd).map_err(|e| format!("{}: {e}", zstd.display()))?,
    });
    Ok(extras)
}

/// The last `/* ... Copyright (c) ... */` block of a C source, without the
/// comment markers.
fn trailing_license_comment(src: &str) -> Option<String> {
    let at = src.rfind("Copyright (c)")?;
    let start = src[..at].rfind("/*")? + 2;
    let end = at + src[at..].find("*/")?;
    let text: Vec<&str> = src[start..end]
        .lines()
        .map(|l| {
            let l = l.trim();
            let l = l.strip_prefix('*').unwrap_or(l);
            l.strip_prefix(' ').unwrap_or(l)
        })
        .collect();
    Some(text.join("\n").trim().to_string() + "\n")
}

/// Normalises a licence text for comparison: line endings and trailing
/// whitespace.
fn normalise(text: &str) -> String {
    let lines: Vec<&str> = text.lines().map(str::trim_end).collect();
    lines.join("\n").trim().to_string()
}

/// Writes the notices text for `packages`.
pub fn render(root: &Path, product: &str, packages: &[Package]) -> Result<String, String> {
    // Licence text → the packages that ship it (in order of first use).
    let mut texts: Vec<(String, Vec<String>)> = Vec::new();
    let mut missing = Vec::new();
    for p in packages {
        let label = format!("{} {}", p.name, p.version);
        let files = license_files(&p.dir);
        if files.is_empty() {
            missing.push(p);
        }
        for f in files {
            let raw = std::fs::read(&f).map_err(|e| format!("{}: {e}", f.display()))?;
            let text = normalise(&String::from_utf8_lossy(&raw));
            if text.is_empty() {
                continue;
            }
            match texts.iter_mut().find(|(t, _)| *t == text) {
                Some((_, users)) => {
                    if !users.contains(&label) {
                        users.push(label.clone());
                    }
                }
                None => texts.push((text, vec![label.clone()])),
            }
        }
    }
    let extras = extras(root, packages)?;

    let mut s = String::new();
    let rule = "=".repeat(78);
    let _ = writeln!(s, "{product}: third-party notices\n");
    let _ = writeln!(
        s,
        "{product} contains the following third-party software. Each is used under\n\
         the licence named (for \"A OR B\", at our choice among the options).\n\
         Generated by `cargo xtask notices` from Cargo.lock.\n"
    );
    let _ = writeln!(s, "{rule}\nComponents\n{rule}\n");
    let width = packages
        .iter()
        .map(|p| p.name.len() + p.version.len() + 1)
        .max()
        .unwrap_or(0);
    for p in packages {
        let label = format!("{} {}", p.name, p.version);
        let _ = writeln!(s, "{label:width$}  {}", p.license);
    }
    for e in &extras {
        let _ = writeln!(s, "{}  {}", e.title, e.license);
    }

    let _ = writeln!(s, "\n{rule}\nLicence texts\n{rule}");
    for (text, users) in &texts {
        let _ = writeln!(s, "\n----- Used by: {} -----\n", wrap_list(users));
        let _ = writeln!(s, "{text}");
    }
    for e in &extras {
        let _ = writeln!(s, "\n----- {} -----\n", e.title);
        let _ = writeln!(s, "{}", normalise(&e.text));
    }
    if !missing.is_empty() {
        let _ = writeln!(
            s,
            "\n----- Packages without a licence file in their published package -----\n\n\
             These are used under the licence named in their package metadata; the\n\
             standard texts of MIT and Apache-2.0 appear above.\n"
        );
        for p in &missing {
            let _ = writeln!(
                s,
                "{} {}: {} ({})",
                p.name, p.version, p.license, p.repository
            );
        }
    }
    Ok(s)
}

fn wrap_list(items: &[String]) -> String {
    let mut out = String::new();
    let mut line = 0;
    for (i, item) in items.iter().enumerate() {
        let piece = if i == 0 {
            item.clone()
        } else {
            format!(", {item}")
        };
        if line + piece.len() > 70 && i > 0 {
            out.push_str(",\n  ");
            out.push_str(item);
            line = item.len() + 2;
        } else {
            out.push_str(&piece);
            line += piece.len();
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_trailing_comment() {
        let src =
            "int x;\n/**\n * Copyright (c) 2020 Someone\n *\n * Permission is granted.\n */\n";
        assert_eq!(
            trailing_license_comment(src).unwrap(),
            "Copyright (c) 2020 Someone\n\nPermission is granted.\n"
        );
    }

    #[test]
    fn normalises_line_endings() {
        assert_eq!(normalise("a  \r\nb\r\n\r\n"), "a\nb");
    }
}
