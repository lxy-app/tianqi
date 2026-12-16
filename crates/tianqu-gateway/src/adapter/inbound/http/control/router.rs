use axum::{
    Router, middleware,
    routing::{get, post, put},
};

use super::{assets, error::ApiError, handler};
use crate::{adapter::inbound::http::auth::middleware::authenticate_admin, state::AppState};

pub fn router(state: AppState) -> Router<AppState> {
    Router::new()
        .route("/overview", get(handler::get_overview))
        .route("/users", get(handler::list_users))
        .route("/users/{id}", get(handler::get_user))
        .route("/users/{id}/status", put(handler::update_user_status))
        .route("/users/{id}/roles", put(handler::update_user_roles))
        .route("/audit-events", get(handler::list_audit_events))
        .route(
            "/models",
            get(assets::handler::list_models).post(assets::handler::create_model),
        )
        .route("/models/{id}", get(assets::handler::get_model))
        .route(
            "/models/{id}/draft",
            put(assets::handler::update_model_draft),
        )
        .route("/models/{id}/diff", get(assets::handler::diff_model))
        .route("/models/{id}/publish", post(assets::handler::publish_model))
        .route("/models/{id}/disable", post(assets::handler::disable_model))
        .route(
            "/providers",
            get(assets::handler::list_providers).post(assets::handler::create_provider),
        )
        .route("/providers/{id}", get(assets::handler::get_provider))
        .route(
            "/providers/{id}/model-discovery",
            post(assets::handler::discover_provider_models),
        )
        .route(
            "/providers/{id}/draft",
            put(assets::handler::update_provider_draft),
        )
        .route("/providers/{id}/diff", get(assets::handler::diff_provider))
        .route(
            "/providers/{id}/publish",
            post(assets::handler::publish_provider),
        )
        .route(
            "/providers/{id}/disable",
            post(assets::handler::disable_provider),
        )
        .route(
            "/routes",
            get(assets::handler::list_routes).post(assets::handler::create_route),
        )
        .route("/routes/{id}", get(assets::handler::get_route))
        .route(
            "/routes/{id}/draft",
            put(assets::handler::update_route_draft),
        )
        .route("/routes/{id}/diff", get(assets::handler::diff_route))
        .route("/routes/{id}/publish", post(assets::handler::publish_route))
        .route("/routes/{id}/disable", post(assets::handler::disable_route))
        .route("/asset-snapshot", get(assets::handler::get_asset_snapshot))
        .fallback(not_found)
        .layer(middleware::from_fn_with_state(state, authenticate_admin))
        .layer(middleware::from_fn(
            crate::adapter::inbound::http::auth::middleware::no_store,
        ))
}

async fn not_found() -> ApiError {
    ApiError::not_found()
}
