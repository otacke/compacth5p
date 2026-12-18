//! `-l` / `--libraries`: detect library folders.
//!
//! A library folder is any top-level folder (other than `content/`) that contains
//! `<folder>/library.json`. Folder names are not parsed, so this also covers folders without
//! a version suffix and libraries not listed in `preloadedDependencies`.

use std::collections::BTreeSet;

/// First path segment of an entry name, or `None` for files at the archive root.
pub fn top_folder(name: &str) -> Option<&str> {
    name.split_once('/').map(|(first, _)| first)
}

/// Determine the library folders from the (normalised) entry names of an archive.
pub fn library_folders<'a>(names: impl IntoIterator<Item = &'a str>) -> BTreeSet<String> {
    names
        .into_iter()
        .filter_map(|name| match name.split_once('/') {
            Some((folder, "library.json")) if folder != "content" => Some(folder.to_string()),
            _ => None,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_folders_with_library_json() {
        let names = [
            "h5p.json",
            "content/content.json",
            "H5P.Image-1.1/library.json",
            "H5P.Image-1.1/image.js",
            "H5P.MultiChoice/library.json", // no version suffix
            "Unknown/readme.txt",           // no library.json
            "Nested/sub/library.json",      // library.json not directly inside
        ];
        let folders = library_folders(names);
        assert_eq!(
            folders.into_iter().collect::<Vec<_>>(),
            ["H5P.Image-1.1", "H5P.MultiChoice"]
        );
    }

    #[test]
    fn content_is_never_a_library() {
        assert!(library_folders(["content/library.json"]).is_empty());
    }

    #[test]
    fn top_folder_extraction() {
        assert_eq!(top_folder("FontAwesome-4.5/x.css"), Some("FontAwesome-4.5"));
        assert_eq!(top_folder("a/b/c"), Some("a"));
        assert_eq!(top_folder("h5p.json"), None);
    }
}
