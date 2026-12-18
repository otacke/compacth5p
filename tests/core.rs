//! Integration tests for the compaction core (`compacth5p::h5p::compact`).

mod common;

use common::*;
use compacth5p::h5p::{compact, Error, Options};
use compacth5p::report::Report;
use std::collections::BTreeSet;
use std::io::Cursor;

const LIBS: Options = Options {
    content: false,
    libraries: true,
    limits: None,
};

fn run(input: &[u8], opts: &Options) -> Result<(Vec<u8>, Report), Error> {
    let mut out = Cursor::new(Vec::new());
    let report = compact(Cursor::new(input), &mut out, opts)?;
    Ok((out.into_inner(), report))
}

fn fixture_bytes() -> Vec<u8> {
    std::fs::read(fixture()).unwrap()
}

fn top_folders(names: &[String]) -> BTreeSet<String> {
    names
        .iter()
        .filter_map(|n| n.split_once('/').map(|(f, _)| f.to_string()))
        .collect()
}

#[test]
fn fixture_libraries_all_removed() {
    let (out, report) = run(&fixture_bytes(), &LIBS).unwrap();
    // 4 in preloadedDependencies + the editor dependency H5PEditor.ShowWhen-1.0.
    assert_eq!(report.libraries_removed, 5);
    assert!(report.warnings.is_empty(), "{:?}", report.warnings);

    let names = names(&out);
    assert_eq!(top_folders(&names), BTreeSet::from(["content".to_string()]));
    assert!(names.contains(&"h5p.json".to_string()));
    assert_eq!(report.output_size, out.len() as u64);
    assert_eq!(report.input_size, fixture_bytes().len() as u64);
    assert!(report.output_size < report.input_size);
}

#[test]
fn fixture_content_and_h5p_json_unchanged() {
    let input = fixture_bytes();
    let (out, _) = run(&input, &LIBS).unwrap();
    let kept: Vec<String> = names(&input)
        .into_iter()
        .filter(|n| n == "h5p.json" || n.starts_with("content/"))
        .filter(|n| !n.ends_with('/'))
        .collect();
    assert!(!kept.is_empty());
    assert_eq!(names(&out), kept, "kept entries in original order");
    for name in &kept {
        assert_eq!(content(&out, name), content(&input, name), "{name}");
    }
}

#[test]
fn output_has_no_extra_fields_and_no_directory_entries() {
    let (out, _) = run(&fixture_bytes(), &LIBS).unwrap();
    assert_eq!(total_extra_field_bytes(&out), 0);
    assert!(names(&out).iter().all(|n| !n.ends_with('/')));
}

#[test]
fn extra_field_check_detects_extra_fields() {
    // Proves the -X assertion above is not a false negative.
    let zip = build_zip_with_extra_fields(&[("a.txt", b"hello")]);
    assert!(total_extra_field_bytes(&zip) > 0);
}

#[test]
fn input_extra_fields_and_directories_are_dropped() {
    let mut entries: Vec<(&str, &[u8])> =
        vec![("h5p.json", b"{}"), ("content/content.json", b"{}")];
    let with_extra = build_zip_with_extra_fields(&entries);
    let (out, _) = run(&with_extra, &LIBS).unwrap();
    assert_eq!(total_extra_field_bytes(&out), 0);

    entries.insert(1, ("content/", b""));
    let with_dirs = build_zip(&entries);
    let (out, _) = run(&with_dirs, &LIBS).unwrap();
    assert_eq!(names(&out), ["h5p.json", "content/content.json"]);
}

#[test]
fn media_stored_text_deflated() {
    let (out, _) = run(&fixture_bytes(), &LIBS).unwrap();
    let png = names(&out)
        .into_iter()
        .find(|n| n.ends_with(".PNG"))
        .unwrap();
    assert_eq!(compression(&out, &png), zip::CompressionMethod::Stored);
    assert_eq!(
        compression(&out, "content/content.json"),
        zip::CompressionMethod::Deflated
    );
}

#[test]
fn unversioned_and_unknown_folders() {
    let zip = build_zip(&[
        ("h5p.json", b"{}"),
        ("content/content.json", b"{}"),
        ("H5P.MultiChoice/library.json", b"{}"),
        ("H5P.MultiChoice/mc.js", b"x"),
        ("Extras/readme.txt", b"x"),
    ]);
    let (out, report) = run(&zip, &LIBS).unwrap();
    assert_eq!(report.libraries_removed, 1);
    assert_eq!(
        names(&out),
        ["h5p.json", "content/content.json", "Extras/readme.txt"]
    );
    assert_eq!(report.warnings.len(), 1);
    assert!(report.warnings[0].contains("Extras"));
}

#[test]
fn backslash_separators_are_normalised() {
    let zip = build_zip(&[
        ("h5p.json", b"{}"),
        ("content\\content.json", b"{}"),
        ("H5P.Image-1.1\\library.json", b"{}"),
        ("H5P.Image-1.1\\image.js", b"x"),
    ]);
    let (out, report) = run(&zip, &LIBS).unwrap();
    assert_eq!(report.libraries_removed, 1);
    assert_eq!(names(&out), ["h5p.json", "content/content.json"]);
}

#[test]
fn not_an_h5p_package() {
    let zip = build_zip(&[("readme.txt", b"x")]);
    assert!(matches!(run(&zip, &LIBS), Err(Error::NotH5p(_))));
    assert!(matches!(
        run(b"not a zip at all", &LIBS),
        Err(Error::Zip(_))
    ));
}

/// Compare with an archive built by Info-ZIP `zip -X -D` from the same files.
/// Skipped when `zip`/`unzip` are not installed.
#[test]
fn matches_zip_x_d_reference() {
    let has = |cmd: &str| std::process::Command::new(cmd).arg("-v").output().is_ok();
    if !has("zip") || !has("unzip") {
        eprintln!("skipped: zip/unzip not installed");
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let status = std::process::Command::new("unzip")
        .args(["-q", "-o"])
        .arg(fixture())
        .arg("-d")
        .arg(dir.path().join("x"))
        .status()
        .unwrap();
    assert!(status.success());
    let reference = dir.path().join("ref.h5p");
    let status = std::process::Command::new("zip")
        .args(["-X", "-D", "-r", "-q"])
        .arg(&reference)
        .args(["h5p.json", "content"])
        .current_dir(dir.path().join("x"))
        .status()
        .unwrap();
    assert!(status.success());
    let reference = std::fs::read(reference).unwrap();
    assert_eq!(
        total_extra_field_bytes(&reference),
        0,
        "parser agrees with zip -X"
    );

    let (out, _) = run(&fixture_bytes(), &LIBS).unwrap();
    let mut ours = names(&out);
    let mut theirs = names(&reference);
    ours.sort();
    theirs.sort();
    assert_eq!(ours, theirs);
    for name in &ours {
        assert_eq!(content(&out, name), content(&reference, name), "{name}");
    }
}
