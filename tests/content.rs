//! Integration tests for `-c` (duplicate content files).

mod common;

use common::*;
use compacth5p::h5p::{compact, Error, Options};
use compacth5p::report::Report;
use serde_json::Value;
use std::io::Cursor;

const CONTENT: Options = Options {
    content: true,
    libraries: false,
    limits: None,
};

fn run(input: &[u8], opts: &Options) -> Result<(Vec<u8>, Report), Error> {
    let mut out = Cursor::new(Vec::new());
    let report = compact(Cursor::new(input), &mut out, opts)?;
    Ok((out.into_inner(), report))
}

fn json(zip: &[u8]) -> Value {
    serde_json::from_slice(&content(zip, "content/content.json")).unwrap()
}

/// Every "path" value in a JSON document, in document order.
fn paths(v: &Value) -> Vec<String> {
    let mut out = Vec::new();
    fn walk(v: &Value, out: &mut Vec<String>) {
        match v {
            Value::Object(m) => {
                for (k, v) in m {
                    if let (true, Value::String(s)) = (k == "path", v) {
                        out.push(s.clone());
                    } else {
                        walk(v, out);
                    }
                }
            }
            Value::Array(a) => a.iter().for_each(|v| walk(v, out)),
            _ => {}
        }
    }
    walk(v, &mut out);
    out
}

#[test]
fn fixture_duplicates_removed_and_references_repointed() {
    let input = std::fs::read(fixture()).unwrap();
    let (out, report) = run(&input, &CONTENT).unwrap();
    assert_eq!(report.duplicates_removed, 2);
    assert_eq!(report.libraries_removed, 0);
    assert!(report.warnings.is_empty(), "{:?}", report.warnings);

    let keeper = "images/file-6b252c1b08705.PNG";
    let names = names(&out);
    let pngs: Vec<&String> = names.iter().filter(|n| n.ends_with(".PNG")).collect();
    assert_eq!(pngs, [&format!("content/{keeper}")]);
    assert!(names.contains(&"content/audios/files-6b252c3da2671.mp3".to_string()));

    assert_eq!(
        paths(&json(&out)),
        [keeper, keeper, keeper, "audios/files-6b252c3da2671.mp3"]
    );

    // Everything else is untouched: libraries, h5p.json.
    assert!(names.iter().any(|n| n.starts_with("H5P.Column-1.18/")));
    assert_eq!(content(&out, "h5p.json"), content(&input, "h5p.json"));
    assert_eq!(total_extra_field_bytes(&out), 0);
}

#[test]
fn rewritten_json_is_otherwise_identical() {
    let input = std::fs::read(fixture()).unwrap();
    let (out, _) = run(&input, &CONTENT).unwrap();
    let mut original = json(&input);
    let rewritten = json(&out);
    // Repoint the original by hand and compare whole documents.
    let text = serde_json::to_string(&original)
        .unwrap()
        .replace(
            "images/file-6b252c24a0bd1.PNG",
            "images/file-6b252c1b08705.PNG",
        )
        .replace(
            "images/file-6b252c3045c90.PNG",
            "images/file-6b252c1b08705.PNG",
        );
    original = serde_json::from_str(&text).unwrap();
    assert_eq!(original, rewritten);
}

#[test]
fn without_duplicates_content_json_is_copied_verbatim() {
    let json_bytes = br#"{"a":{"path":"images\/a.png"},"n":1.50,"t":"\u00f6"}"#;
    let zip = build_zip(&[
        ("h5p.json", b"{}"),
        ("content/content.json", json_bytes),
        ("content/images/a.png", b"AAAA"),
        ("content/images/b.png", b"BBBB"), // same size, different content
    ]);
    let (out, report) = run(&zip, &CONTENT).unwrap();
    assert_eq!(report.duplicates_removed, 0);
    assert_eq!(content(&out, "content/content.json"), json_bytes);
    assert_eq!(names(&out).len(), 4);
}

#[test]
fn numbers_keep_their_exact_form_when_rewritten() {
    let json_bytes =
        br#"{"x":{"path":"images/b.png"},"f":1.50,"e":1e2,"big":12345678901234567890123}"#;
    let zip = build_zip(&[
        ("h5p.json", b"{}"),
        ("content/content.json", json_bytes),
        ("content/images/a.png", b"SAME"),
        ("content/images/b.png", b"SAME"),
    ]);
    let (out, report) = run(&zip, &CONTENT).unwrap();
    assert_eq!(report.duplicates_removed, 1);
    let text = String::from_utf8(content(&out, "content/content.json")).unwrap();
    // Decimals and big integers keep their exact digits. Exponents gain an explicit sign
    // (`1e2` -> `1e+2`): same number, still valid JSON — a serde_json normalisation.
    assert_eq!(
        text,
        r#"{"x":{"path":"images/a.png"},"f":1.50,"e":1e+2,"big":12345678901234567890123}"#
    );
}

#[test]
fn duplicates_only_within_the_same_folder() {
    let zip = build_zip(&[
        ("h5p.json", b"{}"),
        (
            "content/content.json",
            br#"{"a":{"path":"images/x.png"},"b":{"path":"files/x.png"}}"#,
        ),
        ("content/images/x.png", b"SAME"),
        ("content/files/x.png", b"SAME"),
    ]);
    let (_, report) = run(&zip, &CONTENT).unwrap();
    assert_eq!(report.duplicates_removed, 0);
}

#[test]
fn any_subfolder_and_unreferenced_duplicates() {
    let zip = build_zip(&[
        ("h5p.json", b"{}"),
        ("content/content.json", br#"{"v":{"path":"videos/2.mp4"}}"#),
        ("content/videos/2.mp4", b"VIDEO"),
        ("content/videos/1.mp4", b"VIDEO"),
        ("content/custom/a.bin", b"X"), // unreferenced duplicates in a non-standard folder
        ("content/custom/b.bin", b"X"),
    ]);
    let (out, report) = run(&zip, &CONTENT).unwrap();
    assert_eq!(report.duplicates_removed, 2);
    assert_eq!(
        names(&out),
        [
            "h5p.json",
            "content/content.json",
            "content/videos/1.mp4",
            "content/custom/a.bin"
        ]
    );
    assert_eq!(paths(&json(&out)), ["videos/1.mp4"]);
}

#[test]
fn missing_reference_is_a_warning() {
    let zip = build_zip(&[
        ("h5p.json", b"{}"),
        (
            "content/content.json",
            br#"{"a":{"path":"images/gone.png"},"u":{"path":"https://example.com/x.mp4"}}"#,
        ),
    ]);
    let (_, report) = run(&zip, &CONTENT).unwrap();
    assert_eq!(report.warnings.len(), 1);
    assert!(report.warnings[0].contains("images/gone.png"));
}

#[test]
fn missing_or_invalid_content_json_is_an_error() {
    let zip = build_zip(&[("h5p.json", b"{}")]);
    assert!(matches!(run(&zip, &CONTENT), Err(Error::NotH5p(_))));

    let zip = build_zip(&[("h5p.json", b"{}"), ("content/content.json", b"{broken")]);
    assert!(matches!(run(&zip, &CONTENT), Err(Error::NotH5p(m)) if m.contains("not valid JSON")));
}

#[test]
fn content_and_libraries_together() {
    let input = std::fs::read(fixture()).unwrap();
    let opts = Options {
        content: true,
        libraries: true,
        limits: None,
    };
    let (out, report) = run(&input, &opts).unwrap();
    assert_eq!(report.duplicates_removed, 2);
    assert_eq!(report.libraries_removed, 5);
    assert_eq!(names(&out).len(), 4); // h5p.json, content.json, 1 PNG, 1 MP3
}
