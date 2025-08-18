use axum::Router;

use crate::Shared;

pub(crate) static PORT: Option<u16> = Some(8080);

pub(crate) fn router(shared: Shared, shared: Shared) -> Router {
    crate::web::common_routes(Router::new(), shared)
}
