use axum::{
    Router, middleware,
    routing::{get, post},
};

use super::handler;
use crate::{
    adapter::inbound::http::auth::middleware::{authenticate_user, no_store},
    state::AppState,
};

pub fn router(state: AppState) -> Router<AppState> {
    Router::new()
        .route(
            "/api-keys",
            get(handler::list_api_keys).post(handler::create_api_key),
        )
        .route("/api-keys/{id}/revoke", post(handler::revoke_api_key))
        .route("/quota", get(handler::get_quota))
        .route("/usage", get(handler::list_usage))
        .layer(middleware::from_fn_with_state(state, authenticate_user))
        .layer(middleware::from_fn(no_store))
}
