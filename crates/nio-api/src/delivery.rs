//! How answers travel to the browser: compressed, and not again while a page or picture is the
//! one the browser already has. The records of a car are never kept by the browser.

use axum::body::{to_bytes, Body, Bytes};
use axum::http::{header, HeaderMap, HeaderValue, StatusCode};
use axum::response::Response;
use flate2::{write::GzEncoder, Compression};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::io::Write;

/// The browser may keep it, but asks each time whether it is still the same.
pub const ASK_FIRST: HeaderValue = HeaderValue::from_static("private, no-cache");
/// The name changes with the content.
pub const KEEP: HeaderValue = HeaderValue::from_static("private, max-age=31536000, immutable");
const NEVER: HeaderValue = HeaderValue::from_static("no-store");
/// Smaller ones fit in one packet anyway.
const WORTH_IT: usize = 1024;

/// The build tools add a mark of the content to these names, as in `chunk-SX2TO4XE.js`.
pub fn named_by_content(path: &str) -> bool {
    let marked = |name: &str| {
        let mark = name
            .split('.')
            .next()
            .and_then(|stem| stem.rsplit_once('-'));
        mark.is_some_and(|(_, mark)| {
            let mut letters = mark.bytes();
            mark.len() == 8 && letters.all(|b| b.is_ascii_uppercase() || b.is_ascii_digit())
        })
    };
    path.starts_with("/assets/") || path.strip_prefix("/react/").is_some_and(marked)
}

pub struct Browser {
    gzip: bool,
    has: Option<HeaderValue>,
}

impl Browser {
    pub fn of(headers: &HeaderMap) -> Self {
        let text = |name| headers.get(name).and_then(|value| value.to_str().ok());
        let host = text(header::HOST).unwrap_or("");
        // On the same machine compressing takes longer than sending.
        let here = host.starts_with("127.0.0.1") || host.starts_with("localhost");
        let mut accepted = text(header::ACCEPT_ENCODING).unwrap_or("").split(',');
        Self {
            gzip: !here && accepted.any(|coding| coding.trim() == "gzip"),
            has: headers.get(header::IF_NONE_MATCH).cloned(),
        }
    }

    pub async fn deliver(self, response: Response) -> Response {
        let (mut parts, body) = response.into_parts();
        let kept = parts.headers.contains_key(header::CACHE_CONTROL);
        if !kept {
            parts.headers.insert(header::CACHE_CONTROL, NEVER);
        }
        let mut body = to_bytes(body, usize::MAX).await.unwrap_or_default();
        if kept && parts.status == StatusCode::OK {
            // A browser keeps the page rules it got with the page, so they count as content.
            let rules = parts.headers.get(header::CONTENT_SECURITY_POLICY);
            let mut hasher = DefaultHasher::new();
            (rules, &body).hash(&mut hasher);
            let tag = format!("W/\"{:016x}\"", hasher.finish());
            let tag = HeaderValue::from_str(&tag).expect("only hexadecimal digits");
            let same = self.has.as_ref() == Some(&tag);
            parts.headers.insert(header::ETAG, tag);
            if same {
                parts.status = StatusCode::NOT_MODIFIED;
                return Response::from_parts(parts, Body::empty());
            }
        }
        if body.len() >= WORTH_IT && is_text(&parts.headers) {
            let vary = HeaderValue::from_static("accept-encoding");
            parts.headers.insert(header::VARY, vary);
            if let Some(smaller) = self.gzip.then(|| gzip(&body)).flatten() {
                let coding = HeaderValue::from_static("gzip");
                parts.headers.insert(header::CONTENT_ENCODING, coding);
                parts.headers.remove(header::CONTENT_LENGTH);
                body = smaller;
            }
        }
        Response::from_parts(parts, Body::from(body))
    }
}

fn is_text(headers: &HeaderMap) -> bool {
    let kind = headers.get(header::CONTENT_TYPE);
    let kind = kind.and_then(|value| value.to_str().ok()).unwrap_or("");
    ["text/", "application/json", "image/svg"]
        .iter()
        .any(|text| kind.starts_with(text))
}

fn gzip(body: &[u8]) -> Option<Bytes> {
    let mut encoder = GzEncoder::new(Vec::with_capacity(body.len() / 3), Compression::new(5));
    encoder.write_all(body).ok()?;
    Some(encoder.finish().ok()?.into())
}
