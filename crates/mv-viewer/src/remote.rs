//! Models on the web: opening an `http(s)://` link downloads the file (and,
//! for a `.gltf`, the buffers and images it refers to) into a temporary
//! folder, which is loaded like any local file and then deleted.
//!
//! A model to open is a `Path` everywhere in the app (command line, window,
//! screenshot mode); a URL is carried as one too, and [`as_url`] tells them
//! apart.

// The web version uses only the names and links here; the browser fetches.
#![cfg_attr(target_arch = "wasm32", allow(dead_code, unused_imports))]

use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// Largest single file downloaded, and largest model in total.
const MAX_FILE: u64 = 1 << 30;
const MAX_TOTAL: u64 = 2 << 30;
/// How often progress is reported while downloading.
const PROGRESS_EVERY: Duration = Duration::from_millis(100);
/// Leftover download folders (from a crash) older than this are removed.
const STALE_AFTER: Duration = Duration::from_secs(24 * 60 * 60);

const MODEL_EXTENSIONS: [&str; 11] = [
    "glb", "gltf", "fbx", "usd", "usda", "usdc", "usdz", "vox", "ply", "splat", "spz",
];

/// The URL in `path`, if it is an `http://` or `https://` link rather than
/// a file.
pub fn as_url(path: &Path) -> Option<&str> {
    let s = path.to_str()?.trim();
    let lower = s.get(..8)?.to_ascii_lowercase();
    (lower.starts_with("http://") || lower.starts_with("https://")).then_some(s)
}

/// Whether `text` (typed or pasted) is a link this can open.
/// The link in an internet shortcut file: `URL=` in a Windows `.url`
/// file, the `URL` string of a macOS `.webloc`. `None` for other files.
pub fn shortcut_link(path: &Path) -> Option<String> {
    let ext = path.extension()?.to_str()?.to_ascii_lowercase();
    if ext != "url" && ext != "webloc" {
        return None;
    }
    let meta = std::fs::metadata(path).ok()?;
    if meta.len() > 64 * 1024 {
        return None;
    }
    shortcut_text_link(&ext, &std::fs::read_to_string(path).ok()?)
}

fn shortcut_text_link(ext: &str, text: &str) -> Option<String> {
    let link = if ext == "url" {
        text.lines()
            .find_map(|l| l.trim().strip_prefix("URL="))?
            .trim()
            .to_string()
    } else {
        let after = text.split_once("<key>URL</key>")?.1;
        let start = after.find("<string>")? + "<string>".len();
        let end = after[start..].find("</string>")? + start;
        after[start..end].trim().replace("&amp;", "&")
    };
    is_url(&link).then_some(link)
}

pub fn is_url(text: &str) -> bool {
    as_url(Path::new(text.trim())).is_some() && !text.trim().contains(char::is_whitespace)
}

/// A short name for the model at `url`: its file name, decoded, or the
/// host when the path has none.
pub fn display_name(url: &str) -> String {
    let path = path_part(url);
    let last = path.rsplit('/').find(|s| !s.is_empty()).unwrap_or("");
    let name = String::from_utf8_lossy(&percent_decode(last)).into_owned();
    if name.is_empty() || !path.contains('/') {
        host(url).to_string()
    } else {
        name
    }
}

/// The name to show for a model: its file name, from the link for a URL.
pub fn model_name(path: &Path) -> String {
    match as_url(path) {
        Some(url) => display_name(url),
        None => path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| path.display().to_string()),
    }
}

/// What a download reports: bytes so far, and the expected total when the
/// server says (the first file only; the files a `.gltf` refers to add to
/// the bytes).
pub type Progress<'a> = &'a mut dyn FnMut(u64, Option<u64>);

/// A downloaded model in its temporary folder, deleted when dropped.
pub struct Download {
    dir: PathBuf,
    /// The model file inside `dir`.
    pub file: PathBuf,
    /// Where the model came from, after redirects (the files it refers to
    /// are fetched relative to it).
    url: String,
}

impl Drop for Download {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// Downloads the model at `url` into a new temporary folder.
#[cfg(not(target_arch = "wasm32"))]
pub fn fetch(url: &str, progress: Progress) -> Result<Download, String> {
    let url = rewrite(url.trim());
    let root = std::env::temp_dir().join("ModelViewer");
    remove_stale(&root);
    let dir = new_dir(&root)?;
    let mut download = Download {
        file: PathBuf::new(),
        dir,
        url: String::new(),
    };
    let agent = agent();
    let mut meter = Meter::new(progress);

    let main = get(&agent, &url, &mut meter, true)?;
    let name = model_file_name(&main)?;
    let file = download.dir.join(&name);
    if name.ends_with(".gltf") {
        let json = fetch_gltf_files(&agent, &main, &download.dir, &mut meter)?;
        write(&file, &json)?;
    } else {
        write(&file, &main.bytes)?;
    }
    download.file = file;
    download.url = main.url;
    Ok(download)
}

/// Fetches files a downloaded FBX or USD model refers to (paths relative to
/// it, as the loader reported them missing) from beside its URL into its
/// folder. Files the server does not have are skipped. Returns how many
/// were fetched.
#[cfg(not(target_arch = "wasm32"))]
pub fn fetch_missing(download: &Download, files: &[String], progress: Progress) -> usize {
    let agent = agent();
    let mut meter = Meter::new(progress);
    let mut fetched = 0;
    for rel in files.iter().take(MAX_EXTRA_FILES) {
        let Some(rel) = safe_relative(rel) else {
            continue;
        };
        let url = join(&download.url, &rel);
        let Ok(f) = get(&agent, &url, &mut meter, false) else {
            continue;
        };
        let path = rel
            .split('/')
            .fold(download.dir.clone(), |p, part| p.join(safe_file_name(part)));
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        if write(&path, &f.bytes).is_ok() {
            fetched += 1;
        }
    }
    fetched
}

/// At most this many extra files are fetched for one model.
pub const MAX_EXTRA_FILES: usize = 256;

/// The link of `rel`, a file a model refers to by a path relative to it,
/// beside the model at `base`; `None` for an absolute path.
#[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
pub fn beside(base: &str, rel: &str) -> Option<String> {
    safe_relative(rel).map(|rel| join(base, &rel))
}

/// A relative path that stays inside the download folder ('/'
/// separators, no `.` or `..`): the path itself if it does, else its file
/// name. `None` for an absolute path or an empty one.
fn safe_relative(path: &str) -> Option<String> {
    let p = path.replace('\\', "/");
    if p.starts_with('/') || p.contains(':') {
        return None;
    }
    let parts: Vec<&str> = p
        .split('/')
        .filter(|s| !s.is_empty() && *s != ".")
        .collect();
    if parts.is_empty() {
        return None;
    }
    if parts.contains(&"..") {
        return parts.last().map(|s| (*s).to_string());
    }
    Some(parts.join("/"))
}

/// A finished request.
struct Fetched {
    /// Where it ended up, after redirects (relative URIs resolve against it).
    url: String,
    bytes: Vec<u8>,
    /// The name from `Content-Disposition`, if the server gave one.
    file_name: Option<String>,
    content_type: Option<String>,
}

#[cfg(not(target_arch = "wasm32"))]
fn agent() -> ureq::Agent {
    // The operating system's certificate store, as for updates.
    let tls = ureq::tls::TlsConfig::builder()
        .root_certs(ureq::tls::RootCerts::PlatformVerifier)
        .build();
    ureq::Agent::config_builder()
        .tls_config(tls)
        .timeout_connect(Some(Duration::from_secs(15)))
        .timeout_recv_response(Some(Duration::from_secs(30)))
        // A stalled transfer fails; a slow one may take as long as it needs.
        .timeout_per_read(Some(Duration::from_secs(60)))
        .user_agent(concat!("ModelViewer/", env!("CARGO_PKG_VERSION")))
        .build()
        .into()
}

#[cfg(not(target_arch = "wasm32"))]
fn get(agent: &ureq::Agent, url: &str, meter: &mut Meter, first: bool) -> Result<Fetched, String> {
    use ureq::ResponseExt as _;
    let mut response = agent.get(url).call().map_err(|e| match e {
        ureq::Error::StatusCode(404) => format!("not found (404): {url}"),
        ureq::Error::StatusCode(401 | 403) => {
            format!("the server refused access ({e}); the link may need a sign-in: {url}")
        }
        e => format!("cannot download {url}: {e}"),
    })?;
    let final_url = response.get_uri().to_string();
    let header = |name: &str| {
        response
            .headers()
            .get(name)
            .and_then(|v| v.to_str().ok())
            .map(str::to_string)
    };
    let file_name = header("content-disposition").and_then(|v| disposition_name(&v));
    let content_type = header("content-type");
    let total = response.body().content_length();
    if total.is_some_and(|t| t > MAX_FILE) {
        return Err(format!(
            "{url} is too large ({} MB)",
            total.unwrap_or(0) >> 20
        ));
    }
    if first {
        meter.total = total;
    }
    let mut reader = response.body_mut().with_config().limit(MAX_FILE).reader();
    let mut bytes = Vec::with_capacity(total.unwrap_or(0).min(MAX_FILE) as usize);
    let mut buf = vec![0u8; 256 * 1024];
    loop {
        let n = reader
            .read(&mut buf)
            .map_err(|e| format!("download of {url} failed: {e}"))?;
        if n == 0 {
            break;
        }
        bytes.extend_from_slice(&buf[..n]);
        meter.add(n as u64)?;
    }
    meter.flush();
    Ok(Fetched {
        url: final_url,
        bytes,
        file_name,
        content_type,
    })
}

/// Counts downloaded bytes and reports them now and then.
struct Meter<'a> {
    progress: Progress<'a>,
    done: u64,
    total: Option<u64>,
    last: Option<Instant>,
}

impl<'a> Meter<'a> {
    fn new(progress: Progress<'a>) -> Self {
        Self {
            progress,
            done: 0,
            total: None,
            last: None,
        }
    }

    fn add(&mut self, n: u64) -> Result<(), String> {
        self.done += n;
        if self.done > MAX_TOTAL {
            return Err(format!("the model is larger than {} MB", MAX_TOTAL >> 20));
        }
        if self.last.is_none_or(|t| t.elapsed() >= PROGRESS_EVERY) {
            self.flush();
        }
        Ok(())
    }

    fn flush(&mut self) {
        self.last = Some(Instant::now());
        (self.progress)(self.done, self.total);
    }
}

/// The file name to save the model as: from the server's name or the URL
/// when it has a model extension, else from what the bytes look like.
fn model_file_name(f: &Fetched) -> Result<String, String> {
    let from_url = display_name(&f.url);
    let candidates = f.file_name.iter().chain(std::iter::once(&from_url));
    for name in candidates {
        if let Some(ext) = extension(name) {
            return Ok(format!("{}.{ext}", safe_stem(name)));
        }
    }
    match sniff(&f.bytes) {
        Some(ext) => Ok(format!("{}.{ext}", safe_stem(&from_url))),
        None if looks_like_html(f) => Err(
            "the link is a web page, not a model file; use a direct link to a .glb, .gltf, \
             .fbx, .usdz, .vox, .ply or .spz file"
                .into(),
        ),
        None => Err("the link is not a glTF, FBX, USD, MagicaVoxel, PLY or splat file".into()),
    }
}

/// The model extension of `name` (lower case), if it has one.
fn extension(name: &str) -> Option<&'static str> {
    let ext = name.rsplit_once('.')?.1.to_ascii_lowercase();
    MODEL_EXTENSIONS.into_iter().find(|e| *e == ext)
}

/// A model type from the file's first bytes.
fn sniff(bytes: &[u8]) -> Option<&'static str> {
    let text = |prefix: &str| bytes.starts_with(prefix.as_bytes());
    if text("glTF") {
        Some("glb")
    } else if text("Kaydara FBX Binary") || text("; FBX") {
        Some("fbx")
    } else if text("PXR-USDC") {
        Some("usdc")
    } else if text("#usda") {
        Some("usda")
    } else if text("PK\x03\x04") {
        Some("usdz")
    } else if text("VOX ") {
        Some("vox")
    } else if text("ply\n") || text("ply\r\n") {
        Some("ply")
    } else if text("NGSP") || bytes.starts_with(&[0x1f, 0x8b]) {
        // .spz (gzip, or version 4); a .splat has no signature.
        Some("spz")
    } else if bytes.iter().find(|b| !b.is_ascii_whitespace()) == Some(&b'{')
        && String::from_utf8_lossy(&bytes[..bytes.len().min(4096)]).contains("\"asset\"")
    {
        Some("gltf")
    } else {
        None
    }
}

fn looks_like_html(f: &Fetched) -> bool {
    let start = String::from_utf8_lossy(&f.bytes[..f.bytes.len().min(512)]).to_ascii_lowercase();
    f.content_type
        .as_deref()
        .is_some_and(|t| t.starts_with("text/html"))
        || start.trim_start().starts_with("<!doctype html")
        || start.trim_start().starts_with("<html")
}

/// Downloads the buffers and images a `.gltf` refers to by URI next to it
/// and returns its JSON with those URIs pointing at the local copies.
/// Embedded (`data:`) URIs stay as they are.
#[cfg(not(target_arch = "wasm32"))]
fn fetch_gltf_files(
    agent: &ureq::Agent,
    gltf: &Fetched,
    dir: &Path,
    meter: &mut Meter,
) -> Result<Vec<u8>, String> {
    let mut json: serde_json::Value =
        serde_json::from_slice(&gltf.bytes).map_err(|e| format!("not a valid .gltf: {e}"))?;
    for list in ["buffers", "images"] {
        let Some(items) = json.get_mut(list).and_then(|v| v.as_array_mut()) else {
            continue;
        };
        for (i, item) in items.iter_mut().enumerate() {
            let Some(uri) = item.get("uri").and_then(|u| u.as_str()) else {
                continue;
            };
            if uri.starts_with("data:") {
                continue;
            }
            let url = join(&gltf.url, uri);
            let fetched = get(agent, &url, meter, false)?;
            // Flat, plain names: nothing to escape and no way out of `dir`.
            let local = format!("{list}-{i}-{}", safe_file_name(&display_name(&url)));
            write(&dir.join(&local), &fetched.bytes)?;
            item["uri"] = serde_json::Value::String(local);
        }
    }
    serde_json::to_vec(&json).map_err(|e| e.to_string())
}

/// `reference` (a URI from a glTF file) resolved against `base`.
fn join(base: &str, reference: &str) -> String {
    let reference = encode_unsafe(reference);
    if as_url(Path::new(&reference)).is_some() {
        return reference;
    }
    let scheme_end = base.find("://").map_or(0, |i| i + 3);
    let scheme = &base[..scheme_end.saturating_sub(3)];
    if let Some(rest) = reference.strip_prefix("//") {
        return format!("{scheme}://{rest}");
    }
    let origin_end = base[scheme_end..]
        .find('/')
        .map_or(base.len(), |i| scheme_end + i);
    let origin = &base[..origin_end];
    let path = path_part(base);
    let dir = match reference.strip_prefix('/') {
        Some(_) => "",
        None => path.rsplit_once('/').map_or("", |(d, _)| d),
    };
    let joined = format!("{dir}/{}", reference.trim_start_matches('/'));
    // Resolve `.` and `..` segments.
    let mut segments: Vec<&str> = Vec::new();
    let (path, query) = match joined.split_once(['?', '#']) {
        Some((p, _)) => (p, &joined[p.len()..]),
        None => (joined.as_str(), ""),
    };
    for s in path.split('/').skip(1) {
        match s {
            "." => {}
            ".." => {
                segments.pop();
            }
            s => segments.push(s),
        }
    }
    format!("{origin}/{}{query}", segments.join("/"))
}

/// The path of `url`, without scheme, host, query or fragment ("/a/b.gltf").
fn path_part(url: &str) -> &str {
    let after_scheme = url.find("://").map_or(url, |i| &url[i + 3..]);
    let path = after_scheme.find('/').map_or("", |i| &after_scheme[i..]);
    path.split(['?', '#']).next().unwrap_or("")
}

fn host(url: &str) -> &str {
    let after_scheme = url.find("://").map_or(url, |i| &url[i + 3..]);
    after_scheme.split(['/', '?', '#']).next().unwrap_or("")
}

/// Links people copy from a browser that are pages rather than files, made
/// into links to the file: GitHub's file view gives the raw file.
pub fn rewrite(url: &str) -> String {
    for prefix in ["https://github.com/", "http://github.com/"] {
        if let Some(rest) = url.strip_prefix(prefix) {
            let parts: Vec<&str> = rest.splitn(4, '/').collect();
            if let [owner, repo, "blob", tail] = parts.as_slice() {
                let tail = tail.split(['?', '#']).next().unwrap_or(tail);
                return format!("https://raw.githubusercontent.com/{owner}/{repo}/{tail}");
            }
        }
    }
    url.to_string()
}

/// Escapes characters that may not appear in a URL as they are (spaces and
/// the like, which glTF files sometimes contain); existing `%XX` escapes
/// are kept.
fn encode_unsafe(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if b <= b' ' || b >= 0x7f || b"\"<>\\^`{|}".contains(&b) {
            out.push_str(&format!("%{b:02X}"));
        } else {
            out.push(b as char);
        }
    }
    out
}

fn percent_decode(s: &str) -> Vec<u8> {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let hex = |b: u8| (b as char).to_digit(16);
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let (Some(h), Some(l)) = (hex(bytes[i + 1]), hex(bytes[i + 2]))
        {
            out.push((h * 16 + l) as u8);
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    out
}

/// The `filename` in a `Content-Disposition` header.
fn disposition_name(value: &str) -> Option<String> {
    value.split(';').find_map(|part| {
        let (key, v) = part.trim().split_once('=')?;
        match key.trim().to_ascii_lowercase().as_str() {
            "filename" => Some(v.trim().trim_matches('"').to_string()),
            "filename*" => {
                let encoded = v.trim().rsplit("''").next()?;
                Some(String::from_utf8_lossy(&percent_decode(encoded)).into_owned())
            }
            _ => None,
        }
        .filter(|n| !n.is_empty())
    })
}

/// `name` with only letters, digits, `.`, `-` and `_` (others become `_`),
/// at most 80 characters.
fn safe_file_name(name: &str) -> String {
    let safe: String = name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_') {
                c
            } else {
                '_'
            }
        })
        .take(80)
        .collect();
    let safe = safe.trim_start_matches('.').to_string();
    if safe.is_empty() { "file".into() } else { safe }
}

/// [`safe_file_name`] without a model extension.
fn safe_stem(name: &str) -> String {
    let stem = match extension(name) {
        Some(_) => name.rsplit_once('.').map_or(name, |(s, _)| s),
        None => name,
    };
    let stem = safe_file_name(stem);
    if stem == "file" { "model".into() } else { stem }
}

fn write(path: &Path, bytes: &[u8]) -> Result<(), String> {
    std::fs::write(path, bytes).map_err(|e| format!("cannot save {}: {e}", path.display()))
}

/// A new, empty folder under `root` for one download.
fn new_dir(root: &Path) -> Result<PathBuf, String> {
    use std::sync::atomic::{AtomicU32, Ordering};
    static NEXT: AtomicU32 = AtomicU32::new(0);
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    let dir = root.join(format!("download-{}-{n}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).map_err(|e| format!("cannot create {}: {e}", dir.display()))?;
    Ok(dir)
}

/// Removes download folders left behind (by a crash) more than a day ago.
fn remove_stale(root: &Path) {
    let Ok(entries) = std::fs::read_dir(root) else {
        return;
    };
    for e in entries.flatten() {
        let stale = e
            .metadata()
            .and_then(|m| m.modified())
            .is_ok_and(|t| t.elapsed().is_ok_and(|age| age > STALE_AFTER));
        if stale && e.file_name().to_string_lossy().starts_with("download-") {
            let _ = std::fs::remove_dir_all(e.path());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn links_in_shortcut_files() {
        let url = "[InternetShortcut]
URL=https://example.com/a.glb
";
        assert_eq!(
            shortcut_text_link("url", url).as_deref(),
            Some("https://example.com/a.glb")
        );
        let webloc = "<plist><dict><key>URL</key><string>https://x.org/b.glb?a=1&amp;b=2</string></dict></plist>";
        assert_eq!(
            shortcut_text_link("webloc", webloc).as_deref(),
            Some("https://x.org/b.glb?a=1&b=2")
        );
        assert_eq!(shortcut_text_link("url", "URL=file:///c:/x.glb"), None);
    }

    #[test]
    fn tells_urls_from_paths() {
        assert_eq!(
            as_url(Path::new("https://a.com/m.glb")),
            Some("https://a.com/m.glb")
        );
        assert!(as_url(Path::new("HTTP://a.com/m.glb")).is_some());
        assert_eq!(as_url(Path::new("C:\\models\\m.glb")), None);
        assert_eq!(as_url(Path::new("http")), None);
        assert!(is_url("  https://a.com/m.glb \n"));
        assert!(!is_url("https://a.com/my model.glb"));
        assert!(!is_url("ftp://a.com/m.glb"));
    }

    #[test]
    fn names() {
        assert_eq!(
            display_name("https://a.com/x/Duck%20Toy.glb?v=2"),
            "Duck Toy.glb"
        );
        assert_eq!(display_name("https://a.com/x/"), "x");
        assert_eq!(display_name("https://a.com"), "a.com");
        assert_eq!(model_name(Path::new("https://a.com/d/x.glb?t=1")), "x.glb");
        assert_eq!(model_name(Path::new("models/Duck.glb")), "Duck.glb");
        assert_eq!(safe_file_name("../a b?.glb"), "_a_b_.glb");
        assert_eq!(safe_stem("Duck Toy.GLB"), "Duck_Toy");
        assert_eq!(safe_stem(""), "model");
    }

    #[test]
    fn keeps_relative_paths_inside() {
        assert_eq!(
            safe_relative("tex/wood.png").as_deref(),
            Some("tex/wood.png")
        );
        assert_eq!(safe_relative("./a\\b.png").as_deref(), Some("a/b.png"));
        assert_eq!(safe_relative("../shared/c.png").as_deref(), Some("c.png"));
        assert_eq!(safe_relative("/etc/passwd"), None);
        assert_eq!(safe_relative("C:/Users/x/d.png"), None);
        assert_eq!(safe_relative(""), None);
    }

    #[test]
    fn joins_relative_uris() {
        let base = "https://a.com/models/duck/Duck.gltf?token=1";
        assert_eq!(
            join(base, "Duck0.bin"),
            "https://a.com/models/duck/Duck0.bin"
        );
        assert_eq!(
            join(base, "../tex/a b.png"),
            "https://a.com/models/tex/a%20b.png"
        );
        assert_eq!(join(base, "./x/y.png"), "https://a.com/models/duck/x/y.png");
        assert_eq!(join(base, "/root.bin"), "https://a.com/root.bin");
        assert_eq!(join(base, "//cdn.com/b.bin"), "https://cdn.com/b.bin");
        assert_eq!(join(base, "http://o.com/c.bin"), "http://o.com/c.bin");
        assert_eq!(join("https://a.com", "b.bin"), "https://a.com/b.bin");
    }

    #[test]
    fn github_file_pages_become_raw_links() {
        assert_eq!(
            rewrite("https://github.com/o/r/blob/main/m/Duck.glb?raw=true"),
            "https://raw.githubusercontent.com/o/r/main/m/Duck.glb"
        );
        let raw = "https://raw.githubusercontent.com/o/r/main/Duck.glb";
        assert_eq!(rewrite(raw), raw);
        assert_eq!(rewrite("https://github.com/o/r"), "https://github.com/o/r");
    }

    #[test]
    fn sniffs_formats() {
        assert_eq!(sniff(b"glTF\x02\0\0\0"), Some("glb"));
        assert_eq!(sniff(b"Kaydara FBX Binary  \0"), Some("fbx"));
        assert_eq!(sniff(b"PXR-USDC"), Some("usdc"));
        assert_eq!(sniff(b"#usda 1.0"), Some("usda"));
        assert_eq!(sniff(b"PK\x03\x04...."), Some("usdz"));
        assert_eq!(sniff(b"VOX \x96\0\0\0MAIN"), Some("vox"));
        assert_eq!(sniff(b"ply\nformat ascii 1.0"), Some("ply"));
        assert_eq!(sniff(b"\x1f\x8b\x08\0"), Some("spz"));
        assert_eq!(sniff(b"NGSP\x04\0\0\0"), Some("spz"));
        assert_eq!(
            sniff(b"  {\"asset\": {\"version\": \"2.0\"}}"),
            Some("gltf")
        );
        assert_eq!(sniff(b"<!doctype html>"), None);
    }

    #[test]
    fn picks_the_file_name() {
        let fetched = |url: &str, name: Option<&str>, bytes: &[u8]| Fetched {
            url: url.into(),
            bytes: bytes.to_vec(),
            file_name: name.map(str::to_string),
            content_type: None,
        };
        let f = fetched("https://a.com/dl?id=3", Some("Robot Arm.fbx"), b"");
        assert_eq!(model_file_name(&f).unwrap(), "Robot_Arm.fbx");
        let f = fetched("https://a.com/m/Duck.glb", None, b"");
        assert_eq!(model_file_name(&f).unwrap(), "Duck.glb");
        let f = fetched("https://a.com/get/42", None, b"glTF\x02");
        assert_eq!(model_file_name(&f).unwrap(), "42.glb");
        let f = fetched("https://a.com/page", None, b"<!DOCTYPE html><html>");
        assert!(model_file_name(&f).unwrap_err().contains("web page"));
    }

    #[test]
    fn content_disposition() {
        assert_eq!(
            disposition_name("attachment; filename=\"a.glb\""),
            Some("a.glb".into())
        );
        assert_eq!(
            disposition_name("attachment; filename*=UTF-8''Duck%20Toy.glb"),
            Some("Duck Toy.glb".into())
        );
        assert_eq!(disposition_name("inline"), None);
    }
}
