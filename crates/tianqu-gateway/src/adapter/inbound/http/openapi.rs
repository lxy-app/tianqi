use utoipa::OpenApi;

use super::control::{
    dto::OverviewResponse,
    error::{ErrorBody, ErrorResponse},
    handler,
};

/// OpenAPI contract for the APIs exposed by the gateway itself.
///
/// This is separate from third-party OpenAPI documents imported as REST assets.
#[derive(OpenApi)]
#[openapi(
    info(
        title = "Tianqu AI Gateway API",
        description = "HTTP APIs exposed by the Tianqu AI Gateway control plane."
    ),
    paths(handler::get_overview),
    components(schemas(OverviewResponse, ErrorResponse, ErrorBody)),
    tags((name = "Admin", description = "Administrative control-plane APIs"))
)]
struct ApiDoc;

/// Builds the document from the same definitions used by the HTTP documentation routes.
#[must_use]
pub fn document() -> utoipa::openapi::OpenApi {
    ApiDoc::openapi()
}
