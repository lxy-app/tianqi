use axum::{Json, extract::State};

use super::dto::OverviewResponse;
use crate::{application::control as overview_use_case, state::AppState};

/// Returns service information and current readiness for the admin overview.
#[utoipa::path(
    get,
    path = "/api/admin/v1/overview",
    tag = "Admin",
    responses(
        (status = 200, description = "Service overview and readiness", body = OverviewResponse)
    )
)]
pub(crate) async fn get_overview(State(state): State<AppState>) -> Json<OverviewResponse> {
    let overview = overview_use_case::get_overview(state.service_metadata(), state.is_ready());
    Json(overview.into())
}
