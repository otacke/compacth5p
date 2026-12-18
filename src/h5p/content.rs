//! `-c` / `--content`: work with references in `content/content.json`.
//!
//! References are string values like `"images/file-123.png"`, relative to `content/`.

use serde_json::Value;
use std::collections::BTreeMap;

/// Replace every string value that exactly equals a key of `map` with the mapped value.
/// No substring replacement. Returns the number of replaced values.
pub fn rewrite_references(value: &mut Value, map: &BTreeMap<String, String>) -> usize {
    match value {
        Value::String(s) => match map.get(s.as_str()) {
            Some(keeper) => {
                *s = keeper.clone();
                1
            }
            None => 0,
        },
        Value::Array(items) => items.iter_mut().map(|v| rewrite_references(v, map)).sum(),
        Value::Object(fields) => fields
            .values_mut()
            .map(|v| rewrite_references(v, map))
            .sum(),
        _ => 0,
    }
}

/// All string values of `"path"` properties that point into the package (URLs excluded).
pub fn path_references(value: &Value) -> Vec<&str> {
    let mut out = Vec::new();
    collect_paths(value, &mut out);
    out
}

fn collect_paths<'a>(value: &'a Value, out: &mut Vec<&'a str>) {
    match value {
        Value::Array(items) => items.iter().for_each(|v| collect_paths(v, out)),
        Value::Object(fields) => {
            for (key, v) in fields {
                match v {
                    Value::String(s) if key == "path" && !s.contains("://") => out.push(s),
                    _ => collect_paths(v, out),
                }
            }
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn rewrites_exact_matches_anywhere() {
        let mut v = json!({
            "a": {"file": {"path": "images/b.png"}},
            "list": [{"path": "images/b.png"}, "images/b.png"],
            "text": "see images/b.png here",
            "other": {"path": "images/a.png"}
        });
        let map = BTreeMap::from([("images/b.png".to_string(), "images/a.png".to_string())]);
        assert_eq!(rewrite_references(&mut v, &map), 3);
        assert_eq!(v["a"]["file"]["path"], "images/a.png");
        assert_eq!(v["list"][0]["path"], "images/a.png");
        assert_eq!(v["list"][1], "images/a.png");
        assert_eq!(
            v["text"], "see images/b.png here",
            "no substring replacement"
        );
    }

    #[test]
    fn collects_path_properties_but_not_urls() {
        let v = json!({
            "file": {"path": "images/a.png"},
            "sources": [{"path": "videos/v.mp4"}, {"path": "https://example.com/v.mp4"}],
            "path": {"nested": {"path": "files/x.txt"}}
        });
        assert_eq!(
            path_references(&v),
            ["images/a.png", "videos/v.mp4", "files/x.txt"]
        );
    }
}
