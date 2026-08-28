//! Serves the compiled web frontend embedded into the binary.

use axum::http::{StatusCode, Uri, header};
use axum::response::{IntoResponse, Response};
use rust_embed::RustEmbed;

#[derive(RustEmbed)]
#[folder = "../web/dist"]
struct Asset;

/// Router fallback: serve the embedded asset at `uri`, or `index.html` for any
/// path that has no file of its own (client-side routes, `/`).
pub(crate) async fn handler(uri: Uri) -> impl IntoResponse {
    StaticFile(uri.path().trim_start_matches('/').to_string())
}

struct StaticFile(String);

impl IntoResponse for StaticFile {
    fn into_response(self) -> Response {
        if !self.0.is_empty()
            && let Some(content) = Asset::get(&self.0)
        {
            let mime = mime_guess::from_path(&self.0).first_or_octet_stream();
            return ([(header::CONTENT_TYPE, mime.as_ref())], content.data).into_response();
        }

        match Asset::get("index.html") {
            Some(content) => (
                [(header::CONTENT_TYPE, "text/html; charset=utf-8")],
                content.data,
            )
                .into_response(),
            None => (StatusCode::NOT_FOUND, "404 Not Found").into_response(),
        }
    }
}
