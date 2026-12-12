use axum::{
    Router, middleware,
    routing::{get, put},
};

use super::{error::ApiError, handler};
use crate::{adapter::inbound::http::auth::middleware::authenticate_admin, state::AppState};

pub fn router(state: AppState) -> Router<AppState> {
    Router::new()
        .route("/overview", get(handler::get_overview))
        .route("/users", get(handler::list_users))
        .route("/users/{id}", get(handler::get_user))
        .route("/users/{id}/status", put(handler::update_user_status))
        .route("/users/{id}/roles", put(handler::update_user_roles))
        .route("/audit-events", get(handler::list_audit_events))
        .fallback(not_found)
        .layer(middleware::from_fn_with_state(state, authenticate_admin))
        .layer(middleware::from_fn(
            crate::adapter::inbound::http::auth::middleware::no_store,
        ))
}

async fn not_found() -> ApiError {
    ApiError::not_found()
}
