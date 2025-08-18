use axum::Router;
use axum::http::{StatusCode, Uri, header};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use rust_embed::RustEmbed;

use crate::Shared;

pub(crate) fn router(shared: Shared) -> Router {
    let router = Router::new().route("/", get(index_handler));
    let router = crate::web::common_routes(router, shared);

    router
        .route("/{*file}", get(static_handler))
        .fallback(index_handler)
}

async fn index_handler() -> impl IntoResponse {
    StaticFile(None)
}

async fn static_handler(uri: Uri) -> impl IntoResponse {
    StaticFile(Some(uri.path().trim_start_matches('/').to_string()))
}

#[derive(RustEmbed)]
#[folder = "../web/dist"]
struct Asset;

pub struct StaticFile(Option<String>);

impl IntoResponse for StaticFile {
    #[inline]
    fn into_response(mut self) -> Response {
        loop {
            let value = self.0.take();
            let file = value.as_ref().map(String::as_str).unwrap_or("index.html");

            if let Some(content) = Asset::get(file) {
                let mime = mime_guess::from_path(file).first_or_octet_stream();
                return ([(header::CONTENT_TYPE, mime.as_ref())], content.data).into_response();
            }

            if value.is_none() {
                break;
            }
        }

        (StatusCode::NOT_FOUND, "404 Not Found").into_response()
    }
}
