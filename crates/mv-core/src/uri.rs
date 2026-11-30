//! Resolving glTF buffer and image URIs.

use std::path::Path;

use base64::Engine as _;
use base64::engine::{DecodePaddingMode, GeneralPurpose, GeneralPurposeConfig};

const BASE64: GeneralPurpose = GeneralPurpose::new(
    &base64::alphabet::STANDARD,
    GeneralPurposeConfig::new().with_decode_padding_mode(DecodePaddingMode::Indifferent),
);

/// Reads the bytes a URI points to: a `data:` URI, or a path relative to
/// `base_dir`. Returns a human-readable reason on failure.
pub fn read(uri: &str, base_dir: Option<&Path>) -> Result<Vec<u8>, String> {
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
    let base = base_dir.ok_or_else(|| format!("external file `{uri}` but no base folder"))?;
    let rel = percent_decode(uri);
    let rel = String::from_utf8(rel).map_err(|_| format!("URI is not UTF-8: {uri}"))?;
    let path = base.join(rel);
    std::fs::read(&path).map_err(|e| format!("cannot read `{}`: {e}", path.display()))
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
            read("data:application/octet-stream;base64,AQID", None).unwrap(),
            vec![1, 2, 3]
        );
    }

    #[test]
    fn decodes_unpadded_base64() {
        assert_eq!(read("data:;base64,AQI", None).unwrap(), vec![1, 2]);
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
        assert!(read("model.bin", None).is_err());
        assert!(read("https://example.com/a.bin", None).is_err());
    }
}
