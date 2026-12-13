//! Serves the embedded web interface.
//!
//! Files are looked up by path. Anything that is not a file falls back to `index.html` so that
//! client-side routes can be opened directly, except paths that look like asset requests, which
//! get a 404 instead of an HTML page.

use axum::body::Body;
use axum::extract::State;
use axum::http::{HeaderValue, StatusCode, Uri, header};
use axum::response::{IntoResponse, Response};
use mediarr_core::Core;

#[derive(rust_embed::RustEmbed)]
#[folder = "$CARGO_MANIFEST_DIR/../../web/dist"]
struct Dist;

fn file_response(path: &str) -> Option<Response> {
    let file = Dist::get(path)?;
    let mime = mime_guess::from_path(path).first_or_octet_stream();
    // Vite fingerprints everything under assets/, so those can be cached forever.
    let cache = if path.starts_with("assets/") { "public, max-age=31536000, immutable" } else { "no-cache" };
    let mut response = Response::new(Body::from(file.data.into_owned()));
    let headers = response.headers_mut();
    headers.insert(header::CONTENT_TYPE, HeaderValue::from_str(mime.as_ref()).ok()?);
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static(cache));
    headers.insert(header::X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
    Some(response)
}

/// What a page may load and do. Everything comes from this server; nothing may frame it.
const CONTENT_SECURITY_POLICY: &str = "default-src 'self'; img-src 'self' data: blob:; style-src 'self' 'unsafe-inline'; \
     object-src 'none'; base-uri 'none'; frame-ancestors 'none'; form-action 'self'";

/// The page itself, made to work under the configured URL base: its links point below the
/// base, and the base is written into the page for the scripts to read.
pub fn index_page(html: &str, url_base: &str) -> String {
    let base = url_base.replace('&', "&amp;").replace('"', "&quot;").replace('<', "&lt;");
    let meta = format!("<head>\n    <meta name=\"mediarr-url-base\" content=\"{base}\" />");
    html.replace("=\"./", &format!("=\"{base}/")).replacen("<head>", &meta, 1)
}

fn index_response(url_base: &str) -> Response {
    let Some(file) = Dist::get("index.html") else {
        return (StatusCode::INTERNAL_SERVER_ERROR, "web interface is missing from this build")
            .into_response();
    };
    let html = index_page(&String::from_utf8_lossy(&file.data), url_base);
    let mut response = Response::new(Body::from(html));
    let headers = response.headers_mut();
    headers.insert(header::CONTENT_TYPE, HeaderValue::from_static("text/html; charset=utf-8"));
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-cache"));
    headers.insert(header::CONTENT_SECURITY_POLICY, HeaderValue::from_static(CONTENT_SECURITY_POLICY));
    response
}

pub async fn serve(State(core): State<Core>, uri: Uri) -> Response {
    let path = uri.path().trim_start_matches('/');
    if !path.is_empty()
        && path != "index.html"
        && let Some(found) = file_response(path)
    {
        return found;
    }
    let looks_like_file =
        path != "index.html" && path.rsplit('/').next().is_some_and(|last| last.contains('.'));
    if path.starts_with("assets/") || looks_like_file {
        return StatusCode::NOT_FOUND.into_response();
    }
    index_response(&core.config().url_base)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_page_points_below_the_url_base_and_says_what_it_is() {
        let html = r#"<html><head><link rel="icon" href="./favicon.svg" /><script type="module" src="./assets/index-abc.js"></script></head></html>"#;
        let at_root = index_page(html, "");
        assert!(at_root.contains(r#"<meta name="mediarr-url-base" content="" />"#));
        assert!(
            at_root.contains(r#"href="/favicon.svg""#) && at_root.contains(r#"src="/assets/index-abc.js""#)
        );
        let below = index_page(html, "/apps/mediarr");
        assert!(below.contains(r#"<meta name="mediarr-url-base" content="/apps/mediarr" />"#));
        assert!(below.contains(r#"href="/apps/mediarr/favicon.svg""#));
        assert!(below.contains(r#"src="/apps/mediarr/assets/index-abc.js""#));
        assert!(!below.contains("=\"./"));
    }
}
