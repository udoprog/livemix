use axum::Router;

use crate::Shared;

pub(crate) fn router(shared: Shared) -> Router {
    crate::web::common_routes(Router::new(), shared)
}
