use std::time::Duration;

use axum::{
    Router,
    body::Body,
    extract::{DefaultBodyLimit, MatchedPath},
    http::{HeaderName, Request},
    middleware,
    response::Response,
    routing::{get, post},
};
use tower_http::{
    catch_panic::CatchPanicLayer,
    request_id::{MakeRequestUuid, PropagateRequestIdLayer, SetRequestIdLayer},
    trace::TraceLayer,
};
use utoipa_swagger_ui::SwaggerUi;

use super::{account, auth, control, llm, mcp, openapi::document, system};
use crate::state::AppState;

const REQUEST_ID_HEADER: &str = "x-request-id";

pub fn build_router(state: AppState) -> Router {
    build_router_with_docs(state, false)
}

/// Builds the HTTP router with optional interactive API documentation.
pub fn build_router_with_docs(state: AppState, docs_enabled: bool) -> Router {
    let request_id_header = HeaderName::from_static(REQUEST_ID_HEADER);

    let router = Router::new()
        .route("/", get(system::service_info))
        .route("/healthz", get(system::healthz))
        .route("/readyz", get(system::readyz))
        .route(
            "/v1/messages",
            post(llm::handler::create_message)
                .layer(DefaultBodyLimit::max(llm::handler::BODY_LIMIT))
                .layer(middleware::from_fn(auth::middleware::no_store)),
        )
        .route(
            "/v1/models",
            get(llm::handler::list_data_plane_models)
                .layer(middleware::from_fn(auth::middleware::no_store)),
        )
        .nest("/auth", auth::router::router(state.clone()))
        .nest("/api/me/v1", account::router::router(state.clone()))
        .nest("/api/admin/v1", control::router::router(state.clone()));

    let router = if docs_enabled {
        let docs = Router::from(SwaggerUi::new("/docs").url("/api-docs/openapi.json", document()))
            .layer(middleware::from_fn_with_state(
                state.clone(),
                auth::middleware::authenticate_admin,
            ))
            .layer(middleware::from_fn(auth::middleware::no_store));
        router.merge(docs)
    } else {
        router
    };

    router
        .with_state(state.clone())
        .merge(mcp::router(state))
        .layer(
            TraceLayer::new_for_http()
                .make_span_with(|request: &Request<Body>| {
                    let request_id = request
                        .headers()
                        .get(REQUEST_ID_HEADER)
                        .and_then(|value| value.to_str().ok())
                        .unwrap_or("unknown");
                    let route = request
                        .extensions()
                        .get::<MatchedPath>()
                        .map_or("unmatched", MatchedPath::as_str);
                    tracing::info_span!(
                        "http.request",
                        method = %request.method(),
                        route,
                        request_id,
                    )
                })
                .on_request(())
                .on_response(log_response)
                .on_failure(()),
        )
        .layer(PropagateRequestIdLayer::new(request_id_header.clone()))
        .layer(SetRequestIdLayer::new(request_id_header, MakeRequestUuid))
        .layer(CatchPanicLayer::new())
}

fn log_response(response: &Response, latency: Duration, span: &tracing::Span) {
    let status = response.status();
    let latency_ms = u64::try_from(latency.as_millis()).unwrap_or(u64::MAX);

    if status.is_server_error() {
        tracing::event!(
            parent: span,
            tracing::Level::ERROR,
            status = status.as_u16(),
            latency_ms,
            "request completed"
        );
    } else {
        tracing::event!(
            parent: span,
            tracing::Level::INFO,
            status = status.as_u16(),
            latency_ms,
            "request completed"
        );
    }
}
