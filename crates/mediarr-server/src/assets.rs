//! Serves the embedded web interface.
//!
//! Files are looked up by path. Anything that is not a file falls back to `index.html` so that
//! client-side routes can be opened directly, except paths that look like asset requests, which
//! get a 404 instead of an HTML page.

use axum::body::Body;
use axum::http::{HeaderValue, StatusCode, Uri, header};
use axum::response::{IntoResponse, Response};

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

pub async fn serve(uri: Uri) -> Response {
    let path = uri.path().trim_start_matches('/');
    if !path.is_empty()
        && let Some(found) = file_response(path)
    {
        return found;
    }
    let looks_like_file = path.rsplit('/').next().is_some_and(|last| last.contains('.'));
    if path.starts_with("assets/") || looks_like_file {
        return StatusCode::NOT_FOUND.into_response();
    }
    match file_response("index.html") {
        Some(index) => index,
        None => {
            (StatusCode::INTERNAL_SERVER_ERROR, "web interface is missing from this build").into_response()
        }
    }
}
