//! Tests for the web service (`compacth5p serve`). Requests go straight into the router via
//! `tower::ServiceExt::oneshot`, so no network port is needed.

mod common;

use axum::body::{to_bytes, Body};
use axum::http::{header, Request, Response, StatusCode};
use common::*;
use compacth5p::h5p::Limits;
use compacth5p::serve::{router, Config};
use tower::ServiceExt;

const BOUNDARY: &str = "----compacth5p-test-boundary";

fn config() -> Config {
    Config {
        max_upload: 64 * 1024 * 1024,
        limits: Limits {
            max_entries: 10_000,
            max_uncompressed: 1024 * 1024 * 1024,
        },
        cors_origin: None,
    }
}

/// A multipart part: (field name, file name, data).
type Part<'a> = (&'a str, Option<&'a str>, &'a [u8]);

fn multipart_body(parts: &[Part<'_>]) -> Vec<u8> {
    let mut body = Vec::new();
    for (name, file_name, data) in parts {
        body.extend_from_slice(format!("--{BOUNDARY}\r\n").as_bytes());
        match file_name {
            Some(f) => body.extend_from_slice(
                format!(
                    "Content-Disposition: form-data; name=\"{name}\"; filename=\"{f}\"\r\n\
                     Content-Type: application/octet-stream\r\n\r\n"
                )
                .as_bytes(),
            ),
            None => body.extend_from_slice(
                format!("Content-Disposition: form-data; name=\"{name}\"\r\n\r\n").as_bytes(),
            ),
        }
        body.extend_from_slice(data);
        body.extend_from_slice(b"\r\n");
    }
    body.extend_from_slice(format!("--{BOUNDARY}--\r\n").as_bytes());
    body
}

async fn post(config: &Config, parts: &[Part<'_>]) -> Response<Body> {
    let request = Request::post("/compact")
        .header(
            header::CONTENT_TYPE,
            format!("multipart/form-data; boundary={BOUNDARY}"),
        )
        .body(Body::from(multipart_body(parts)))
        .unwrap();
    router(config).unwrap().oneshot(request).await.unwrap()
}

async fn body_bytes(response: Response<Body>) -> Vec<u8> {
    to_bytes(response.into_body(), usize::MAX)
        .await
        .unwrap()
        .to_vec()
}

fn header_value(response: &Response<Body>, name: &str) -> String {
    response
        .headers()
        .get(name)
        .unwrap_or_else(|| panic!("missing header {name}"))
        .to_str()
        .unwrap()
        .to_string()
}

async fn error_message(response: Response<Body>) -> String {
    let json: serde_json::Value = serde_json::from_slice(&body_bytes(response).await).unwrap();
    json["error"].as_str().unwrap().to_string()
}

fn fixture_bytes() -> Vec<u8> {
    std::fs::read(fixture()).unwrap()
}

#[tokio::test]
async fn compacts_and_reports_in_headers() {
    let input = fixture_bytes();
    let response = post(
        &config(),
        &[
            ("file", Some("column-12594.h5p"), &input),
            ("content", None, b"true"),
            ("libraries", None, b"true"),
        ],
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(
        header_value(&response, "content-type"),
        "application/octet-stream"
    );
    assert!(header_value(&response, "content-disposition")
        .contains("filename=\"column-12594-compacted.h5p\""));
    assert_eq!(header_value(&response, "x-libraries-removed"), "5");
    assert_eq!(header_value(&response, "x-duplicates-removed"), "2");
    assert_eq!(
        header_value(&response, "x-input-size"),
        input.len().to_string()
    );
    let output_size = header_value(&response, "x-output-size");
    assert_eq!(header_value(&response, "content-length"), output_size);
    let percent: f64 = header_value(&response, "x-reduction-percent")
        .parse()
        .unwrap();
    assert!(percent > 90.0);

    let body = body_bytes(response).await;
    assert_eq!(body.len().to_string(), output_size);
    assert_eq!(names(&body).len(), 4);
    assert_eq!(total_extra_field_bytes(&body), 0);
}

#[tokio::test]
async fn html_checkbox_value_on_is_accepted() {
    let input = fixture_bytes();
    let response = post(
        &config(),
        &[("libraries", None, b"on"), ("file", Some("a.h5p"), &input)],
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(header_value(&response, "x-libraries-removed"), "5");
    assert_eq!(header_value(&response, "x-duplicates-removed"), "0");
}

#[tokio::test]
async fn missing_file_is_400() {
    let response = post(&config(), &[("libraries", None, b"true")]).await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert!(error_message(response).await.contains("\"file\""));
}

#[tokio::test]
async fn no_option_is_400() {
    let input = fixture_bytes();
    let response = post(&config(), &[("file", Some("a.h5p"), &input)]).await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert!(error_message(response).await.contains("at least one"));
}

#[tokio::test]
async fn invalid_flag_value_is_400() {
    let input = fixture_bytes();
    let response = post(
        &config(),
        &[("file", Some("a.h5p"), &input), ("content", None, b"maybe")],
    )
    .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn not_a_zip_is_400() {
    let response = post(
        &config(),
        &[
            ("file", Some("a.h5p"), b"not a zip"),
            ("libraries", None, b"true"),
        ],
    )
    .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert!(error_message(response).await.contains("zip"));
}

#[tokio::test]
async fn upload_over_limit_is_413() {
    let input = fixture_bytes();
    let mut small = config();
    small.max_upload = 1024;
    let response = post(
        &small,
        &[
            ("file", Some("a.h5p"), &input),
            ("libraries", None, b"true"),
        ],
    )
    .await;
    assert_eq!(response.status(), StatusCode::PAYLOAD_TOO_LARGE);
}

#[tokio::test]
async fn too_many_entries_is_413() {
    let input = fixture_bytes();
    let mut strict = config();
    strict.limits.max_entries = 10;
    let response = post(
        &strict,
        &[
            ("file", Some("a.h5p"), &input),
            ("libraries", None, b"true"),
        ],
    )
    .await;
    assert_eq!(response.status(), StatusCode::PAYLOAD_TOO_LARGE);
    assert!(error_message(response).await.contains("entries"));
}

#[tokio::test]
async fn too_large_uncompressed_is_413() {
    let input = fixture_bytes();
    let mut strict = config();
    strict.limits.max_uncompressed = 1000;
    let response = post(
        &strict,
        &[
            ("file", Some("a.h5p"), &input),
            ("libraries", None, b"true"),
        ],
    )
    .await;
    assert_eq!(response.status(), StatusCode::PAYLOAD_TOO_LARGE);
}

#[tokio::test]
async fn entry_larger_than_declared_is_400() {
    // A "lying" entry: declares 10 bytes, decompresses to 100,000.
    let zip = build_zip(&[
        ("h5p.json", &vec![b'a'; 100_000]),
        ("content/content.json", b"{}"),
    ]);
    let zip = with_declared_size(&zip, "h5p.json", 10);
    let response = post(
        &config(),
        &[
            ("file", Some("bomb.h5p"), &zip),
            ("libraries", None, b"true"),
        ],
    )
    .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert!(error_message(response)
        .await
        .contains("larger than its declared size"));
}

#[tokio::test]
async fn no_cors_headers_by_default() {
    let input = fixture_bytes();
    let response = post(
        &config(),
        &[
            ("file", Some("a.h5p"), &input),
            ("libraries", None, b"true"),
        ],
    )
    .await;
    assert!(response
        .headers()
        .get("access-control-allow-origin")
        .is_none());
}

#[tokio::test]
async fn cors_preflight_and_exposed_headers() {
    let mut cors = config();
    cors.cors_origin = Some("https://app.example".into());

    let preflight = Request::builder()
        .method("OPTIONS")
        .uri("/compact")
        .header("origin", "https://app.example")
        .header("access-control-request-method", "POST")
        .body(Body::empty())
        .unwrap();
    let response = router(&cors).unwrap().oneshot(preflight).await.unwrap();
    assert_eq!(
        header_value(&response, "access-control-allow-origin"),
        "https://app.example"
    );

    let input = fixture_bytes();
    let request = Request::post("/compact")
        .header("origin", "https://app.example")
        .header(
            header::CONTENT_TYPE,
            format!("multipart/form-data; boundary={BOUNDARY}"),
        )
        .body(Body::from(multipart_body(&[
            ("file", Some("a.h5p"), &input),
            ("libraries", None, b"true"),
        ])))
        .unwrap();
    let response = router(&cors).unwrap().oneshot(request).await.unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let exposed = header_value(&response, "access-control-expose-headers").to_lowercase();
    for h in [
        "x-libraries-removed",
        "x-duplicates-removed",
        "x-input-size",
        "x-output-size",
        "x-reduction-percent",
        "content-disposition",
    ] {
        assert!(exposed.contains(h), "{h} not exposed: {exposed}");
    }
}

#[test]
fn invalid_cors_origin_is_rejected() {
    let mut cors = config();
    cors.cors_origin = Some("bad\norigin".into());
    assert!(router(&cors).is_err());
}
