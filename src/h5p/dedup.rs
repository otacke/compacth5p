//! Find identical files. Files are grouped by folder and size first; only files that share
//! both are hashed (SHA-256).

use std::collections::{BTreeMap, HashMap};
use std::io;

/// A candidate file: its path (relative to `content/`, e.g. `images/a.png`), the folder it is
/// grouped by (e.g. `images`) and its uncompressed size.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Candidate {
    pub path: String,
    pub folder: String,
    pub size: u64,
}

/// Map every duplicate path to the path that is kept instead. Duplicates are only searched
/// within the same folder. The kept file is the first path of a group in sorted order.
///
/// `hash` computes the hash of a path; it is only called for files that share folder and size
/// with at least one other file.
pub fn duplicate_map<F>(
    candidates: &[Candidate],
    mut hash: F,
) -> io::Result<BTreeMap<String, String>>
where
    F: FnMut(&str) -> io::Result<[u8; 32]>,
{
    let mut by_folder_and_size: BTreeMap<(&str, u64), Vec<&str>> = BTreeMap::new();
    for c in candidates {
        by_folder_and_size
            .entry((c.folder.as_str(), c.size))
            .or_default()
            .push(c.path.as_str());
    }

    let mut map = BTreeMap::new();
    for paths in by_folder_and_size.values().filter(|p| p.len() > 1) {
        let mut by_hash: HashMap<[u8; 32], Vec<&str>> = HashMap::new();
        for path in paths {
            by_hash.entry(hash(path)?).or_default().push(path);
        }
        for mut group in by_hash.into_values().filter(|g| g.len() > 1) {
            group.sort_unstable();
            let keeper = group[0];
            for duplicate in &group[1..] {
                map.insert(duplicate.to_string(), keeper.to_string());
            }
        }
    }
    Ok(map)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn c(path: &str, size: u64) -> Candidate {
        Candidate {
            path: path.into(),
            folder: path.split_once('/').map(|(f, _)| f).unwrap_or("").into(),
            size,
        }
    }

    /// Fake hash: the content is encoded in the file name after '#'.
    fn fake_hash(path: &str) -> io::Result<[u8; 32]> {
        let mut h = [0u8; 32];
        let tag = path.split('#').nth(1).unwrap_or("").as_bytes();
        h[..tag.len()].copy_from_slice(tag);
        Ok(h)
    }

    #[test]
    fn identical_files_map_to_sorted_first() {
        let files = [c("images/c#A", 5), c("images/a#A", 5), c("images/b#A", 5)];
        let map = duplicate_map(&files, fake_hash).unwrap();
        assert_eq!(map.len(), 2);
        assert_eq!(map["images/b#A"], "images/a#A");
        assert_eq!(map["images/c#A"], "images/a#A");
    }

    #[test]
    fn same_size_different_content_is_kept() {
        let files = [c("images/a#A", 5), c("images/b#B", 5)];
        assert!(duplicate_map(&files, fake_hash).unwrap().is_empty());
    }

    #[test]
    fn different_folders_are_not_compared() {
        let files = [c("images/a#A", 5), c("files/a#A", 5)];
        assert!(duplicate_map(&files, fake_hash).unwrap().is_empty());
    }

    #[test]
    fn unique_sizes_are_never_hashed() {
        let files = [c("images/a", 1), c("images/b", 2)];
        let map = duplicate_map(&files, |_| panic!("must not hash")).unwrap();
        assert!(map.is_empty());
    }
}
