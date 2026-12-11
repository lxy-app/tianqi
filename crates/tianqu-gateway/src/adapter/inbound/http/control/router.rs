use axum::{Router, routing::get};

use super::{error::ApiError, handler};
use crate::state::AppState;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/overview", get(handler::get_overview))
        .fallback(not_found)
}

async fn not_found() -> ApiError {
    ApiError::not_found()
}
