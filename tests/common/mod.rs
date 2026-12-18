//! Test helpers: raw zip inspection and synthetic package builders.
#![allow(dead_code)]

use std::io::{Cursor, Read, Write};
use std::path::{Path, PathBuf};
use zip::write::{FullFileOptions, SimpleFileOptions};
use zip::{ZipArchive, ZipWriter};

pub fn fixture() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/column-12594.h5p")
}

fn u16_at(b: &[u8], at: usize) -> usize {
    u16::from_le_bytes([b[at], b[at + 1]]) as usize
}

fn u32_at(b: &[u8], at: usize) -> usize {
    u32::from_le_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]]) as usize
}

/// Total extra-field bytes over all central directory entries and their local headers,
/// parsed from the raw archive bytes. The zip crate's reader is not used on purpose: it only
/// surfaces known extra-field types and would silently miss others.
pub fn total_extra_field_bytes(b: &[u8]) -> usize {
    // End of central directory record: signature PK\x05\x06, searched backwards.
    let eocd = (0..=b.len() - 22)
        .rev()
        .find(|&i| b[i..i + 4] == [0x50, 0x4b, 0x05, 0x06])
        .expect("no end of central directory record");
    let entries = u16_at(b, eocd + 10);
    let mut pos = u32_at(b, eocd + 16);
    let mut total = 0;
    for _ in 0..entries {
        assert_eq!(
            b[pos..pos + 4],
            [0x50, 0x4b, 0x01, 0x02],
            "bad central header"
        );
        let name_len = u16_at(b, pos + 28);
        let extra_len = u16_at(b, pos + 30);
        let comment_len = u16_at(b, pos + 32);
        let local = u32_at(b, pos + 42);
        assert_eq!(
            b[local..local + 4],
            [0x50, 0x4b, 0x03, 0x04],
            "bad local header"
        );
        total += extra_len + u16_at(b, local + 28);
        pos += 46 + name_len + extra_len + comment_len;
    }
    total
}

/// Entry names in archive order.
pub fn names(b: &[u8]) -> Vec<String> {
    let mut a = ZipArchive::new(Cursor::new(b)).unwrap();
    (0..a.len())
        .map(|i| a.by_index_raw(i).unwrap().name().to_string())
        .collect()
}

/// Decompressed content of one entry.
pub fn content(b: &[u8], name: &str) -> Vec<u8> {
    let mut a = ZipArchive::new(Cursor::new(b)).unwrap();
    let mut f = a.by_name(name).unwrap();
    let mut out = Vec::new();
    f.read_to_end(&mut out).unwrap();
    out
}

pub fn compression(b: &[u8], name: &str) -> zip::CompressionMethod {
    let mut a = ZipArchive::new(Cursor::new(b)).unwrap();
    let f = a.by_name(name).unwrap();
    f.compression()
}

/// Build a zip from (name, data) pairs. A name ending in '/' becomes a directory entry.
pub fn build_zip(entries: &[(&str, &[u8])]) -> Vec<u8> {
    let mut w = ZipWriter::new(Cursor::new(Vec::new()));
    for (name, data) in entries {
        if name.ends_with('/') {
            w.add_directory(*name, SimpleFileOptions::default())
                .unwrap();
        } else {
            w.start_file(*name, SimpleFileOptions::default()).unwrap();
            w.write_all(data).unwrap();
        }
    }
    w.finish().unwrap().into_inner()
}

/// Build a zip whose entries all carry an extra field (Info-ZIP Unix UID/GID, 0x7875).
pub fn build_zip_with_extra_fields(entries: &[(&str, &[u8])]) -> Vec<u8> {
    let mut w = ZipWriter::new(Cursor::new(Vec::new()));
    for (name, data) in entries {
        let mut opts = FullFileOptions::default();
        opts.add_extra_data(
            0x7875,
            vec![1, 4, 0xe8, 3, 0, 0, 4, 0xe8, 3, 0, 0].into(),
            false,
        )
        .unwrap();
        w.start_file(*name, opts).unwrap();
        w.write_all(data).unwrap();
    }
    w.finish().unwrap().into_inner()
}

/// Return a copy of the archive in which `name` declares `size` as its uncompressed size
/// (patched in the central directory and the local header) — a "lying" entry as found in
/// zip bombs. The actual data is unchanged.
pub fn with_declared_size(b: &[u8], name: &str, size: u32) -> Vec<u8> {
    let mut out = b.to_vec();
    let eocd = (0..=b.len() - 22)
        .rev()
        .find(|&i| b[i..i + 4] == [0x50, 0x4b, 0x05, 0x06])
        .unwrap();
    let mut pos = u32_at(b, eocd + 16);
    for _ in 0..u16_at(b, eocd + 10) {
        let name_len = u16_at(b, pos + 28);
        let entry = &b[pos + 46..pos + 46 + name_len];
        if entry == name.as_bytes() {
            let local = u32_at(b, pos + 42);
            out[pos + 24..pos + 28].copy_from_slice(&size.to_le_bytes());
            out[local + 22..local + 26].copy_from_slice(&size.to_le_bytes());
            return out;
        }
        pos += 46 + name_len + u16_at(b, pos + 30) + u16_at(b, pos + 32);
    }
    panic!("entry {name} not found");
}
