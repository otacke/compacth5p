//! Zip details for the output archive.
//!
//! H5P packages must be zipped like `zip -X -D`:
//!   * `-X`: no extra fields. `SimpleFileOptions` writes none (verified by tests that parse
//!     the raw bytes).
//!   * `-D`: no directory entries. The core skips them.

use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, DateTime};

/// File extensions whose content is already compressed. Deflating them again costs time and
/// saves (almost) nothing, so they are stored.
const STORED_EXTENSIONS: &[&str] = &[
    "png", "jpg", "jpeg", "gif", "webp", "avif", "mp3", "m4a", "aac", "ogg", "oga", "opus", "mp4",
    "m4v", "webm", "mov", "woff", "woff2", "zip", "gz",
];

/// Some Windows zip tools write `\` as path separator. Normalise to `/` before any matching.
pub fn normalize_name(name: &str) -> String {
    name.replace('\\', "/")
}

/// Compression method for an entry, chosen by file extension.
pub fn compression_for(name: &str) -> CompressionMethod {
    let ext = name
        .rsplit_once('.')
        .map(|(_, ext)| ext.to_ascii_lowercase())
        .unwrap_or_default();
    if STORED_EXTENSIONS.contains(&ext.as_str()) {
        CompressionMethod::Stored
    } else {
        CompressionMethod::Deflated
    }
}

/// Write options for one entry: no extra fields, per-extension compression (Deflate at the
/// maximum level), original modification time kept.
pub fn options_for(name: &str, modified: Option<DateTime>, size: u64) -> SimpleFileOptions {
    let method = compression_for(name);
    let level = match method {
        CompressionMethod::Deflated => Some(9),
        _ => None,
    };
    SimpleFileOptions::default()
        .compression_method(method)
        .compression_level(level)
        .last_modified_time(modified.unwrap_or_default())
        // Entries of 4 GiB or more need ZIP64 (which is an extra field); unavoidable there.
        .large_file(size >= u32::MAX as u64)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn backslashes_become_slashes() {
        assert_eq!(
            normalize_name(r"H5P.Image-1.1\library.json"),
            "H5P.Image-1.1/library.json"
        );
        assert_eq!(
            normalize_name("content/content.json"),
            "content/content.json"
        );
    }

    #[test]
    fn media_is_stored_everything_else_deflated() {
        assert_eq!(
            compression_for("content/images/a.PNG"),
            CompressionMethod::Stored
        );
        assert_eq!(
            compression_for("content/audios/a.mp3"),
            CompressionMethod::Stored
        );
        assert_eq!(
            compression_for("FontAwesome-4.5/f.woff2"),
            CompressionMethod::Stored
        );
        assert_eq!(
            compression_for("content/content.json"),
            CompressionMethod::Deflated
        );
        assert_eq!(
            compression_for("H5P.Image-1.1/image.js"),
            CompressionMethod::Deflated
        );
        assert_eq!(compression_for("LICENSE"), CompressionMethod::Deflated);
    }
}
