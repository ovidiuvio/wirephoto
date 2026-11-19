//! The web UI (docs/proposal-ui.md), compiled into the binary from `ui/dist` (`npm run build` in `ui/`; the
//! Docker image builds it in a stage of its own). A debug build reads the folder from disk, so a rebuilt UI shows
//! without rebuilding the server.
//!
//! Every path that is not the API (`/v1`, `/auth`, `/healthz`) is the UI: a file when there is one, else
//! `index.html`, whose router shows the page. Files with a hash in their name are cached for good; `index.html`
//! never is.

use axum::http::{HeaderValue, StatusCode, Uri, header};
use axum::response::{IntoResponse, Response};

#[derive(rust_embed::RustEmbed)]
#[folder = "../../ui/dist"]
struct Dist;

const NOT_BUILT: &str = "<!doctype html><meta charset=utf-8><title>wirephoto</title>\
<body style=\"font:14px system-ui;background:#111113;color:#f5f5f7;padding:48px\">\
<h1 style=\"font-size:18px\">The web UI is not built</h1>\
<p>Run <code>npm ci &amp;&amp; npm run build</code> in <code>ui/</code>, then reload. The API is served as usual.</p>";

fn file(path: &str) -> Option<Response> {
    let f = Dist::get(path)?;
    let mime = f.metadata.mimetype();
    let mut r = (StatusCode::OK, f.data.into_owned()).into_response();
    let h = r.headers_mut();
    h.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_str(mime).unwrap_or(HeaderValue::from_static("application/octet-stream")),
    );
    let immutable = path.starts_with("assets/");
    h.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static(if immutable {
            "public, max-age=31536000, immutable"
        } else {
            "no-cache"
        }),
    );
    h.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    Some(r)
}

/// The UI's pages: a strict content security policy, no framing, the same origin only.
fn page_headers(r: &mut Response) {
    let h = r.headers_mut();
    h.insert(
        header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_static(
            "default-src 'self'; img-src 'self' blob: data:; media-src 'self' blob:; style-src 'self' 'unsafe-inline'; \
             connect-src 'self'; frame-ancestors 'none'; base-uri 'none'; form-action 'self'",
        ),
    );
    h.insert(
        header::REFERRER_POLICY,
        HeaderValue::from_static("same-origin"),
    );
    h.insert(
        "cross-origin-resource-policy",
        HeaderValue::from_static("same-origin"),
    );
}

pub async fn serve(uri: Uri) -> Response {
    let path = uri.path().trim_start_matches('/');
    if !path.is_empty() {
        if let Some(r) = file(path) {
            return r;
        }
        // A missing asset is a 404, not the app: a stale page asking for an old bundle should fail loudly.
        if path.starts_with("assets/") {
            return StatusCode::NOT_FOUND.into_response();
        }
    }
    let mut r = file("index.html").unwrap_or_else(|| {
        let mut r = (StatusCode::OK, NOT_BUILT).into_response();
        r.headers_mut().insert(
            header::CONTENT_TYPE,
            HeaderValue::from_static("text/html; charset=utf-8"),
        );
        r
    });
    page_headers(&mut r);
    r
}

/// The UI's page with `head` (Open Graph tags, escaped by the caller) added to its `<head>`: a share link's guest
/// page, which chat apps unfurl (docs/proposal.md, 6.7).
pub fn page_with_head(head: &str) -> Response {
    let html = Dist::get("index.html")
        .map(|f| String::from_utf8_lossy(&f.data).into_owned())
        .unwrap_or_else(|| NOT_BUILT.to_string());
    let html = match html.find("</head>") {
        Some(i) => format!("{}{head}{}", &html[..i], &html[i..]),
        None => html,
    };
    let mut r = (StatusCode::OK, html).into_response();
    r.headers_mut().insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("text/html; charset=utf-8"),
    );
    r.headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-cache"));
    page_headers(&mut r);
    r
}
