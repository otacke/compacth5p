//! `compacth5p serve`: HTTP web service around the compaction core.
//!
//! `POST /compact` takes a multipart form (`file` + `content` / `libraries` flags) and returns
//! the compacted package. Upload and result live in anonymous temp files that the OS deletes
//! once they are closed; nothing is persisted.

use crate::cli::derive_output_path;
use crate::h5p::{self, Limits, Options};
use crate::report::Report;
use axum::body::Body;
use axum::extract::multipart::MultipartError;
use axum::extract::{DefaultBodyLimit, Multipart, State};
use axum::http::{header, HeaderMap, HeaderName, HeaderValue, Method, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use axum::{Json, Router};
use std::fs::File;
use std::io::{BufReader, BufWriter, Seek, SeekFrom, Write};
use std::net::SocketAddr;
use std::path::Path;
use tokio_util::io::ReaderStream;
use tower_http::cors::{AllowOrigin, CorsLayer};

/// Report headers on a successful response.
pub const REPORT_HEADERS: [&str; 5] = [
    "x-libraries-removed",
    "x-duplicates-removed",
    "x-input-size",
    "x-output-size",
    "x-reduction-percent",
];

#[derive(Debug, Clone)]
pub struct Config {
    /// Maximum request body size in bytes.
    pub max_upload: usize,
    /// Zip-bomb protection for uploaded packages.
    pub limits: Limits,
    /// Allowed CORS origins (comma-separated) or `*`. `None`: no CORS headers.
    pub cors_origin: Option<String>,
}

/// Build the HTTP application. Fails only on an invalid CORS origin.
pub fn router(config: &Config) -> Result<Router, String> {
    let mut app = Router::new()
        .route("/compact", post(compact_handler))
        .layer(DefaultBodyLimit::max(config.max_upload))
        .with_state(config.limits);

    if let Some(origins) = &config.cors_origin {
        let allow = if origins.trim() == "*" {
            AllowOrigin::any()
        } else {
            let list = origins
                .split(',')
                .map(|o| HeaderValue::from_str(o.trim()))
                .collect::<Result<Vec<_>, _>>()
                .map_err(|_| format!("invalid CORS origin: {origins}"))?;
            AllowOrigin::list(list)
        };
        // Browsers only let JavaScript read response headers that are explicitly exposed.
        let mut exposed: Vec<HeaderName> = REPORT_HEADERS
            .iter()
            .map(|h| HeaderName::from_static(h))
            .collect();
        exposed.push(header::CONTENT_DISPOSITION);
        app = app.layer(
            CorsLayer::new()
                .allow_origin(allow)
                .allow_methods([Method::POST])
                .allow_headers([header::CONTENT_TYPE])
                .expose_headers(exposed),
        );
    }
    Ok(app)
}

/// Run the service until Ctrl+C. Returns the process exit code.
pub fn run(bind: SocketAddr, config: Config) -> i32 {
    let app = match router(&config) {
        Ok(app) => app,
        Err(e) => {
            eprintln!("{e}");
            return 1;
        }
    };
    let runtime = match tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
    {
        Ok(rt) => rt,
        Err(e) => {
            eprintln!("Failed to start the async runtime: {e}");
            return 1;
        }
    };
    runtime.block_on(async move {
        let listener = match tokio::net::TcpListener::bind(bind).await {
            Ok(l) => l,
            Err(e) => {
                eprintln!("Cannot listen on {bind}: {e}");
                return 1;
            }
        };
        let addr = listener.local_addr().map_or(bind, |a| a);
        println!(
            "compacth5p web service listening on http://{addr}  (POST /compact, Ctrl+C to stop)"
        );
        let shutdown = async {
            let _ = tokio::signal::ctrl_c().await;
        };
        match axum::serve(listener, app)
            .with_graceful_shutdown(shutdown)
            .await
        {
            Ok(()) => 0,
            Err(e) => {
                eprintln!("Server error: {e}");
                1
            }
        }
    })
}

/// Error response: status code + JSON body `{"error": "..."}`.
#[derive(Debug)]
struct ApiError {
    status: StatusCode,
    message: String,
}

impl ApiError {
    fn bad_request(message: impl Into<String>) -> Self {
        Self {
            status: StatusCode::BAD_REQUEST,
            message: message.into(),
        }
    }

    fn internal(e: impl std::fmt::Display) -> Self {
        eprintln!("Internal error: {e}");
        Self {
            status: StatusCode::INTERNAL_SERVER_ERROR,
            message: "internal server error".into(),
        }
    }
}

impl From<MultipartError> for ApiError {
    fn from(e: MultipartError) -> Self {
        // Covers "upload too large" (413) as well as malformed multipart bodies (400).
        Self {
            status: e.status(),
            message: e.body_text(),
        }
    }
}

impl From<h5p::Error> for ApiError {
    fn from(e: h5p::Error) -> Self {
        match e {
            h5p::Error::LimitExceeded(_) => Self {
                status: StatusCode::PAYLOAD_TOO_LARGE,
                message: e.to_string(),
            },
            h5p::Error::Zip(_) | h5p::Error::NotH5p(_) | h5p::Error::Corrupt(_) => {
                Self::bad_request(e.to_string())
            }
            h5p::Error::Io(_) => Self::internal(e),
        }
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let body = serde_json::json!({ "error": self.message });
        (self.status, Json(body)).into_response()
    }
}

async fn compact_handler(State(limits): State<Limits>, multipart: Multipart) -> Response {
    match handle(limits, multipart).await {
        Ok(response) => response,
        Err(e) => e.into_response(),
    }
}

async fn handle(limits: Limits, mut multipart: Multipart) -> Result<Response, ApiError> {
    let mut upload: Option<(File, String)> = None;
    let mut content = false;
    let mut libraries = false;

    while let Some(mut field) = multipart.next_field().await? {
        match field.name() {
            Some("file") => {
                let name = field.file_name().unwrap_or_default().to_string();
                // Spool to an anonymous temp file instead of holding the upload in memory.
                let mut file = tempfile::tempfile().map_err(ApiError::internal)?;
                while let Some(chunk) = field.chunk().await? {
                    file.write_all(&chunk).map_err(ApiError::internal)?;
                }
                upload = Some((file, name));
            }
            Some("content") => content = parse_flag("content", &field.text().await?)?,
            Some("libraries") => libraries = parse_flag("libraries", &field.text().await?)?,
            _ => {} // unknown fields are ignored
        }
    }

    let (mut input, upload_name) =
        upload.ok_or_else(|| ApiError::bad_request("missing form field \"file\""))?;
    let opts = Options {
        content,
        libraries,
        limits: Some(limits),
    };
    if !opts.any() {
        return Err(ApiError::bad_request(
            "at least one of \"content\" or \"libraries\" must be true",
        ));
    }
    input.seek(SeekFrom::Start(0)).map_err(ApiError::internal)?;

    // Compaction is CPU-bound and uses blocking file I/O: keep it off the async workers.
    let (output, report) =
        tokio::task::spawn_blocking(move || -> Result<(File, Report), h5p::Error> {
            let mut output = tempfile::tempfile()?;
            let report = h5p::compact(BufReader::new(input), BufWriter::new(&mut output), &opts)?;
            output.seek(SeekFrom::Start(0))?;
            Ok((output, report))
        })
        .await
        .map_err(ApiError::internal)??;

    let mut headers = HeaderMap::new();
    headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/octet-stream"),
    );
    headers.insert(
        header::CONTENT_LENGTH,
        HeaderValue::from(report.output_size),
    );
    headers.insert(
        header::CONTENT_DISPOSITION,
        HeaderValue::from_str(&content_disposition(&upload_name)).map_err(ApiError::internal)?,
    );
    let values = [
        report.libraries_removed.to_string(),
        report.duplicates_removed.to_string(),
        report.input_size.to_string(),
        report.output_size.to_string(),
        format!("{:.1}", report.reduction_percent()),
    ];
    for (name, value) in REPORT_HEADERS.iter().zip(values) {
        headers.insert(
            HeaderName::from_static(name),
            HeaderValue::from_str(&value).map_err(ApiError::internal)?,
        );
    }

    let body = Body::from_stream(ReaderStream::new(tokio::fs::File::from_std(output)));
    Ok((StatusCode::OK, headers, body).into_response())
}

/// Accepts what HTML forms and scripts typically send. A checked checkbox sends "on".
fn parse_flag(name: &str, value: &str) -> Result<bool, ApiError> {
    match value.trim().to_ascii_lowercase().as_str() {
        "true" | "1" | "on" | "yes" => Ok(true),
        "false" | "0" | "off" | "no" | "" => Ok(false),
        other => Err(ApiError::bad_request(format!(
            "invalid value for \"{name}\": \"{other}\" (expected true or false)"
        ))),
    }
}

/// `Content-Disposition` for the result, named after the upload (`foo.h5p` ->
/// `foo-compacted.h5p`). `filename` is an ASCII fallback; `filename*` (RFC 5987) carries the
/// exact UTF-8 name.
pub fn content_disposition(upload_name: &str) -> String {
    // Browsers send a bare file name, but never trust a client-supplied path.
    let base = upload_name.rsplit(['/', '\\']).next().unwrap_or_default();
    let base = if base.trim().is_empty() {
        "compacted.h5p"
    } else {
        base
    };
    let name = if base == "compacted.h5p" {
        base.to_string()
    } else {
        derive_output_path(Path::new(base))
            .to_string_lossy()
            .into_owned()
    };

    let ascii: String = name
        .chars()
        .map(|c| match c {
            '"' | '\\' => '_',
            c if c.is_ascii_graphic() || c == ' ' => c,
            _ => '_',
        })
        .collect();
    let mut encoded = String::new();
    for byte in name.bytes() {
        if byte.is_ascii_alphanumeric() || b"!#$&+-.^_`|~".contains(&byte) {
            encoded.push(byte as char);
        } else {
            encoded.push_str(&format!("%{byte:02X}"));
        }
    }
    format!("attachment; filename=\"{ascii}\"; filename*=UTF-8''{encoded}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn disposition_ascii_name() {
        assert_eq!(
            content_disposition("foo.h5p"),
            "attachment; filename=\"foo-compacted.h5p\"; filename*=UTF-8''foo-compacted.h5p"
        );
    }

    #[test]
    fn disposition_non_ascii_and_spaces() {
        assert_eq!(
            content_disposition("Übung 1.h5p"),
            "attachment; filename=\"_bung 1-compacted.h5p\"; \
             filename*=UTF-8''%C3%9Cbung%201-compacted.h5p"
        );
    }

    #[test]
    fn disposition_strips_paths_and_quotes() {
        assert!(content_disposition(r"C:\Users\x\a.h5p").contains("filename=\"a-compacted.h5p\""));
        assert!(content_disposition("../../etc/a\".h5p").contains("filename=\"a_-compacted.h5p\""));
        assert!(content_disposition("").contains("filename=\"compacted.h5p\""));
    }

    #[test]
    fn flags() {
        assert!(parse_flag("c", "true").unwrap());
        assert!(parse_flag("c", "on").unwrap());
        assert!(!parse_flag("c", "false").unwrap());
        assert!(!parse_flag("c", "").unwrap());
        assert!(parse_flag("c", "maybe").is_err());
    }
}
