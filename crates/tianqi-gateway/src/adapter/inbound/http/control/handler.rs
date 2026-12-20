use axum::{
    Extension, Json,
    extract::{
        Path, Query, State,
        rejection::{JsonRejection, PathRejection, QueryRejection},
    },
    http::HeaderMap,
};
use uuid::Uuid;

use super::{
    dto::{
        AuditListResponse, AuditQueryParams, ListUsersParams, OverviewResponse, UpdateRolesRequest,
        UpdateStatusRequest, UserDetailResponse, UserListResponse, UserMutationResponse,
    },
    error::ApiError,
};
use crate::{
    adapter::inbound::http::auth::middleware::request_id,
    application::{control as overview_use_case, identity::IdentityApplicationError},
    domain::identity::{Principal, UserUpdate},
    state::AppState,
};

/// Returns service information and current readiness for the admin overview.
#[utoipa::path(
    get,
    path = "/api/admin/v1/overview",
    tag = "Admin",
    responses(
        (status = 200, description = "Service overview and readiness", body = OverviewResponse),
        (status = 401, description = "No valid session", body = super::error::ErrorResponse),
        (status = 403, description = "No management role", body = super::error::ErrorResponse),
        (status = 503, description = "Identity storage unavailable", body = super::error::ErrorResponse)
    )
)]
pub(crate) async fn get_overview(State(state): State<AppState>) -> Json<OverviewResponse> {
    let overview = overview_use_case::get_overview(state.service_metadata(), state.is_ready());
    Json(overview.into())
}

#[utoipa::path(
    get,
    path = "/api/admin/v1/users",
    tag = "Users",
    params(ListUsersParams),
    responses(
        (status = 200, description = "Users page", body = UserListResponse),
        (status = 401, description = "No valid session", body = super::error::ErrorResponse),
        (status = 400, description = "Invalid query", body = super::error::ErrorResponse),
        (status = 403, description = "Platform administrator required", body = super::error::ErrorResponse),
        (status = 503, description = "Identity storage unavailable", body = super::error::ErrorResponse)
    )
)]
pub(crate) async fn list_users(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
    query: Result<Query<ListUsersParams>, QueryRejection>,
) -> Result<Json<UserListResponse>, ApiError> {
    let Query(params) = query.map_err(|_| IdentityApplicationError::InvalidQuery)?;
    let users = state
        .directory()?
        .list_users(&principal, params.try_into()?)
        .await?;
    Ok(Json(users.into()))
}

#[utoipa::path(
    get,
    path = "/api/admin/v1/users/{id}",
    tag = "Users",
    params(("id" = Uuid, Path, description = "User ID")),
    responses(
        (status = 200, description = "User detail and recent audit", body = UserDetailResponse),
        (status = 401, description = "No valid session", body = super::error::ErrorResponse),
        (status = 400, description = "Invalid user ID", body = super::error::ErrorResponse),
        (status = 403, description = "Platform administrator required", body = super::error::ErrorResponse),
        (status = 404, description = "User not found", body = super::error::ErrorResponse),
        (status = 503, description = "Identity storage unavailable", body = super::error::ErrorResponse)
    )
)]
pub(crate) async fn get_user(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
    user_id: Result<Path<Uuid>, PathRejection>,
) -> Result<Json<UserDetailResponse>, ApiError> {
    let Path(user_id) = user_id.map_err(|_| ApiError::invalid_path())?;
    let detail = state.directory()?.user_detail(&principal, user_id).await?;
    Ok(Json(detail.into()))
}

#[utoipa::path(
    put,
    path = "/api/admin/v1/users/{id}/status",
    tag = "Users",
    params(("id" = Uuid, Path, description = "User ID")),
    request_body = UpdateStatusRequest,
    responses(
        (status = 200, description = "Updated user", body = UserMutationResponse),
        (status = 401, description = "No valid session", body = super::error::ErrorResponse),
        (status = 400, description = "Invalid path or body", body = super::error::ErrorResponse),
        (status = 403, description = "Platform administrator required", body = super::error::ErrorResponse),
        (status = 404, description = "User not found", body = super::error::ErrorResponse),
        (status = 409, description = "Last platform administrator protected", body = super::error::ErrorResponse),
        (status = 503, description = "Identity storage unavailable", body = super::error::ErrorResponse)
    )
)]
pub(crate) async fn update_user_status(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
    headers: HeaderMap,
    user_id: Result<Path<Uuid>, PathRejection>,
    request: Result<Json<UpdateStatusRequest>, JsonRejection>,
) -> Result<Json<UserMutationResponse>, ApiError> {
    let Path(user_id) = user_id.map_err(|_| ApiError::invalid_path())?;
    let Json(request) = request.map_err(|_| ApiError::invalid_body())?;
    let user = state
        .directory()?
        .update_user(
            &principal,
            user_id,
            UserUpdate::SetStatus(request.into_domain()),
            request_id(&headers),
        )
        .await?;
    Ok(Json(user.into()))
}

#[utoipa::path(
    put,
    path = "/api/admin/v1/users/{id}/roles",
    tag = "Users",
    params(("id" = Uuid, Path, description = "User ID")),
    request_body = UpdateRolesRequest,
    responses(
        (status = 200, description = "Updated user", body = UserMutationResponse),
        (status = 401, description = "No valid session", body = super::error::ErrorResponse),
        (status = 400, description = "Invalid path or body", body = super::error::ErrorResponse),
        (status = 403, description = "Platform administrator required", body = super::error::ErrorResponse),
        (status = 404, description = "User not found", body = super::error::ErrorResponse),
        (status = 409, description = "Last platform administrator protected", body = super::error::ErrorResponse),
        (status = 503, description = "Identity storage unavailable", body = super::error::ErrorResponse)
    )
)]
pub(crate) async fn update_user_roles(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
    headers: HeaderMap,
    user_id: Result<Path<Uuid>, PathRejection>,
    request: Result<Json<UpdateRolesRequest>, JsonRejection>,
) -> Result<Json<UserMutationResponse>, ApiError> {
    let Path(user_id) = user_id.map_err(|_| ApiError::invalid_path())?;
    let Json(request) = request.map_err(|_| ApiError::invalid_body())?;
    let user = state
        .directory()?
        .update_user(
            &principal,
            user_id,
            UserUpdate::SetRoles(request.into_domain()),
            request_id(&headers),
        )
        .await?;
    Ok(Json(user.into()))
}

#[utoipa::path(
    get,
    path = "/api/admin/v1/audit-events",
    tag = "Audit",
    params(AuditQueryParams),
    responses(
        (status = 200, description = "Audit events page", body = AuditListResponse),
        (status = 401, description = "No valid session", body = super::error::ErrorResponse),
        (status = 400, description = "Invalid audit query", body = super::error::ErrorResponse),
        (status = 403, description = "Platform administrator or auditor required", body = super::error::ErrorResponse),
        (status = 503, description = "Identity storage unavailable", body = super::error::ErrorResponse)
    )
)]
pub(crate) async fn list_audit_events(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
    query: Result<Query<AuditQueryParams>, QueryRejection>,
) -> Result<Json<AuditListResponse>, ApiError> {
    let Query(params) = query.map_err(|_| IdentityApplicationError::InvalidQuery)?;
    let events = state
        .directory()?
        .list_audit_events(&principal, params.try_into()?)
        .await?;
    Ok(Json(events.into()))
}
