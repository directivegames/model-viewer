//! Resolving glTF buffer and image URIs.

use std::path::Path;

use base64::Engine as _;
use base64::engine::{DecodePaddingMode, GeneralPurpose, GeneralPurposeConfig};

const BASE64: GeneralPurpose = GeneralPurpose::new(
    &base64::alphabet::STANDARD,
    GeneralPurposeConfig::new().with_decode_padding_mode(DecodePaddingMode::Indifferent),
);

/// Where the files a model refers to (glTF buffers and images, FBX and USD
/// textures) are read from.
#[derive(Clone, Copy)]
pub enum Folder<'a> {
    /// Nowhere: only what is inside the model file.
    None,
    /// The model's folder on disk.
    Disk(&'a Path),
    /// Files held in memory (the web version), by path relative to the
    /// model's folder, '/' separators. A path not among them is looked up
    /// by its file name alone, for files given without their folders.
    Memory(&'a [(String, Vec<u8>)]),
}

impl<'a> Folder<'a> {
    pub fn from_dir(dir: Option<&'a Path>) -> Folder<'a> {
        dir.map_or(Folder::None, Folder::Disk)
    }

    pub fn is_none(&self) -> bool {
        matches!(self, Folder::None)
    }

    /// Reads `rel`, a path relative to the model's folder.
    pub fn read(&self, rel: &str) -> Result<Vec<u8>, String> {
        match self {
            Folder::None => Err(format!("external file `{rel}` but no base folder")),
            Folder::Disk(dir) => {
                let path = dir.join(rel);
                std::fs::read(&path).map_err(|e| format!("cannot read `{}`: {e}", path.display()))
            }
            Folder::Memory(files) => {
                let rel = clean(rel);
                let name = |p: &str| p.rsplit('/').next().unwrap_or(p).to_lowercase();
                files
                    .iter()
                    .find(|(p, _)| clean(p) == rel)
                    .or_else(|| files.iter().find(|(p, _)| name(p) == name(&rel)))
                    .map(|(_, bytes)| bytes.clone())
                    .ok_or_else(|| format!("`{rel}` was not found"))
            }
        }
    }
}

/// A relative path with '/' separators and no `.` or empty parts.
fn clean(path: &str) -> String {
    path.replace('\\', "/")
        .split('/')
        .filter(|s| !s.is_empty() && *s != ".")
        .collect::<Vec<_>>()
        .join("/")
}

/// The relative path an external (not `data:`, not remote) URI names,
/// percent-decoded: what to fetch when it is missing.
pub fn relative_path(uri: &str) -> Option<String> {
    if uri.starts_with("data:") || uri.contains("://") {
        return None;
    }
    String::from_utf8(percent_decode(uri)).ok()
}

/// Reads the bytes a URI points to: a `data:` URI, or a path relative to
/// the model's folder. Returns a human-readable reason on failure.
pub fn read(uri: &str, folder: Folder) -> Result<Vec<u8>, String> {
    if let Some(rest) = uri.strip_prefix("data:") {
        let (header, payload) = rest
            .split_once(',')
            .ok_or_else(|| "malformed data URI".to_string())?;
        return if header.ends_with(";base64") {
            BASE64
                .decode(payload.trim())
                .map_err(|e| format!("bad base64 in data URI: {e}"))
        } else {
            Ok(percent_decode(payload))
        };
    }
    if uri.contains("://") {
        return Err(format!("remote URI not supported: {uri}"));
    }
    if folder.is_none() {
        return Err(format!("external file `{uri}` but no base folder"));
    }
    let rel = percent_decode(uri);
    let rel = String::from_utf8(rel).map_err(|_| format!("URI is not UTF-8: {uri}"))?;
    folder.read(&rel)
}

/// The file name a URI points to ("textures/wood%20base.png" →
/// "wood base.png"); `None` for a `data:` URI.
pub fn file_name(uri: &str) -> Option<String> {
    if uri.starts_with("data:") {
        return None;
    }
    let path = uri.split(['?', '#']).next().unwrap_or(uri);
    let decoded = String::from_utf8_lossy(&percent_decode(path)).into_owned();
    let name = decoded
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or(&decoded)
        .trim();
    (!name.is_empty()).then(|| name.to_string())
}

/// Decodes `%XX` escapes. Invalid escapes are kept as they are.
fn percent_decode(s: &str) -> Vec<u8> {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            let hex = |b: u8| (b as char).to_digit(16);
            if let (Some(h), Some(l)) = (hex(bytes[i + 1]), hex(bytes[i + 2])) {
                out.push((h * 16 + l) as u8);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_base64_data_uri() {
        assert_eq!(
            read("data:application/octet-stream;base64,AQID", Folder::None).unwrap(),
            vec![1, 2, 3]
        );
    }

    #[test]
    fn decodes_unpadded_base64() {
        assert_eq!(read("data:;base64,AQI", Folder::None).unwrap(), vec![1, 2]);
    }

    #[test]
    fn file_names() {
        assert_eq!(
            file_name("tex/wood%20base.png").as_deref(),
            Some("wood base.png")
        );
        assert_eq!(file_name("a.jpg?x=1").as_deref(), Some("a.jpg"));
        assert_eq!(file_name("data:image/png;base64,AAAA"), None);
        assert_eq!(file_name("dir/"), None);
    }

    #[test]
    fn percent_decodes() {
        assert_eq!(percent_decode("a%20b%2"), b"a b%2".to_vec());
        assert_eq!(percent_decode("%41"), b"A".to_vec());
    }

    #[test]
    fn rejects_external_without_base() {
        assert!(read("model.bin", Folder::None).is_err());
        assert!(read("https://example.com/a.bin", Folder::None).is_err());
    }

    #[test]
    fn reads_files_in_memory() {
        let files = [
            ("scene.bin".to_string(), vec![1]),
            ("textures/Wood Base.png".to_string(), vec![2]),
        ];
        let folder = Folder::Memory(&files);
        assert_eq!(read("./scene.bin", folder).unwrap(), vec![1]);
        assert_eq!(read("textures/Wood%20Base.png", folder).unwrap(), vec![2]);
        // By file name: given without its folder, or under another.
        assert_eq!(read("maps/wood%20base.png", folder).unwrap(), vec![2]);
        assert!(read("other.png", folder).is_err());
        assert_eq!(relative_path("a%20b.png").as_deref(), Some("a b.png"));
        assert_eq!(relative_path("data:,x"), None);
    }
}
