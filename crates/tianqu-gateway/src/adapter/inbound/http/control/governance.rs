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
    error::ApiError,
    governance_dto::{
        AdjustQuotaRequest, AdminQuotaResponse, AdminUsagePageResponse, ApiKeyPolicyRequest,
        ApiKeyPolicyResponse, GroupListResponse, GroupResponse, UpdateGroupModelsRequest,
        UsageQueryParams,
    },
};
use crate::{
    adapter::inbound::http::auth::middleware::request_id, domain::identity::Principal,
    state::AppState,
};

#[utoipa::path(
    get, path = "/api/admin/v1/tenant/api-key-policy", tag = "Governance",
    responses((status = 200, body = ApiKeyPolicyResponse), (status = 401, body = super::error::ErrorResponse), (status = 503, body = super::error::ErrorResponse))
)]
pub(crate) async fn get_tenant_api_key_policy(
    State(state): State<AppState>,
) -> Result<Json<ApiKeyPolicyResponse>, ApiError> {
    let enabled = state.llm()?.governance.tenant_api_keys_enabled().await?;
    Ok(Json(ApiKeyPolicyResponse { enabled }))
}

#[utoipa::path(
    put, path = "/api/admin/v1/tenant/api-key-policy", tag = "Governance",
    request_body = ApiKeyPolicyRequest,
    responses((status = 200, body = ApiKeyPolicyResponse), (status = 400, body = super::error::ErrorResponse), (status = 403, body = super::error::ErrorResponse))
)]
pub(crate) async fn set_tenant_api_key_policy(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
    headers: HeaderMap,
    request: Result<Json<ApiKeyPolicyRequest>, JsonRejection>,
) -> Result<Json<ApiKeyPolicyResponse>, ApiError> {
    let Json(request) = request.map_err(|_| ApiError::invalid_body())?;
    state
        .llm()?
        .governance
        .set_tenant_api_keys_enabled(&principal, request.enabled, request_id(&headers))
        .await?;
    Ok(Json(ApiKeyPolicyResponse {
        enabled: request.enabled,
    }))
}

#[utoipa::path(
    put, path = "/api/admin/v1/users/{id}/api-key-policy", tag = "Governance",
    params(("id" = Uuid, Path)),
    request_body = ApiKeyPolicyRequest,
    responses((status = 200, body = ApiKeyPolicyResponse), (status = 404, body = super::error::ErrorResponse), (status = 403, body = super::error::ErrorResponse))
)]
pub(crate) async fn set_user_api_key_policy(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
    headers: HeaderMap,
    user_id: Result<Path<Uuid>, PathRejection>,
    request: Result<Json<ApiKeyPolicyRequest>, JsonRejection>,
) -> Result<Json<ApiKeyPolicyResponse>, ApiError> {
    let Path(user_id) = user_id.map_err(|_| ApiError::invalid_path())?;
    let Json(request) = request.map_err(|_| ApiError::invalid_body())?;
    state
        .llm()?
        .governance
        .set_user_api_keys_enabled(&principal, user_id, request.enabled, request_id(&headers))
        .await?;
    Ok(Json(ApiKeyPolicyResponse {
        enabled: request.enabled,
    }))
}

#[utoipa::path(
    get, path = "/api/admin/v1/users/{id}/api-key-policy", tag = "Governance",
    params(("id" = Uuid, Path)),
    responses(
        (status = 200, description = "Target user's raw user-level API key policy", body = ApiKeyPolicyResponse),
        (status = 400, body = super::error::ErrorResponse),
        (status = 401, body = super::error::ErrorResponse),
        (status = 403, body = super::error::ErrorResponse),
        (status = 404, body = super::error::ErrorResponse),
        (status = 503, body = super::error::ErrorResponse)
    )
)]
pub(crate) async fn get_user_api_key_policy(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
    user_id: Result<Path<Uuid>, PathRejection>,
) -> Result<Json<ApiKeyPolicyResponse>, ApiError> {
    let Path(user_id) = user_id.map_err(|_| ApiError::invalid_path())?;
    let enabled = state
        .llm()?
        .governance
        .admin_user_api_key_policy(&principal, user_id)
        .await?;
    Ok(Json(ApiKeyPolicyResponse { enabled }))
}

#[utoipa::path(
    get, path = "/api/admin/v1/groups", tag = "Governance",
    responses((status = 200, body = GroupListResponse), (status = 403, body = super::error::ErrorResponse))
)]
pub(crate) async fn list_groups(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
) -> Result<Json<GroupListResponse>, ApiError> {
    let groups = state.llm()?.governance.list_groups(&principal).await?;
    Ok(Json(GroupListResponse {
        items: groups.into_iter().map(Into::into).collect(),
    }))
}

#[utoipa::path(
    put, path = "/api/admin/v1/groups/{id}/model-grants", tag = "Governance",
    params(("id" = Uuid, Path)),
    request_body = UpdateGroupModelsRequest,
    responses((status = 200, body = GroupResponse), (status = 404, body = super::error::ErrorResponse), (status = 403, body = super::error::ErrorResponse))
)]
pub(crate) async fn replace_group_models(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
    headers: HeaderMap,
    group_id: Result<Path<Uuid>, PathRejection>,
    request: Result<Json<UpdateGroupModelsRequest>, JsonRejection>,
) -> Result<Json<GroupResponse>, ApiError> {
    let Path(group_id) = group_id.map_err(|_| ApiError::invalid_path())?;
    let Json(request) = request.map_err(|_| ApiError::invalid_body())?;
    let group = state
        .llm()?
        .governance
        .replace_group_models(
            &principal,
            group_id,
            request.model_ids,
            request_id(&headers),
        )
        .await?;
    Ok(Json(group.into()))
}

#[utoipa::path(
    get, path = "/api/admin/v1/users/{id}/quota", tag = "Governance",
    params(("id" = Uuid, Path)),
    responses((status = 200, body = AdminQuotaResponse), (status = 404, body = super::error::ErrorResponse), (status = 403, body = super::error::ErrorResponse))
)]
pub(crate) async fn get_user_quota(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
    user_id: Result<Path<Uuid>, PathRejection>,
) -> Result<Json<AdminQuotaResponse>, ApiError> {
    let Path(user_id) = user_id.map_err(|_| ApiError::invalid_path())?;
    let quota = state
        .llm()?
        .governance
        .admin_quota(&principal, user_id)
        .await?;
    Ok(Json(quota.try_into()?))
}

#[utoipa::path(
    post, path = "/api/admin/v1/users/{id}/quota-adjustments", tag = "Governance",
    params(("id" = Uuid, Path)),
    request_body = AdjustQuotaRequest,
    responses((status = 200, body = AdminQuotaResponse), (status = 409, body = super::error::ErrorResponse), (status = 403, body = super::error::ErrorResponse))
)]
pub(crate) async fn adjust_user_quota(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
    headers: HeaderMap,
    user_id: Result<Path<Uuid>, PathRejection>,
    request: Result<Json<AdjustQuotaRequest>, JsonRejection>,
) -> Result<Json<AdminQuotaResponse>, ApiError> {
    let Path(user_id) = user_id.map_err(|_| ApiError::invalid_path())?;
    let Json(request) = request.map_err(|_| ApiError::invalid_body())?;
    let quota = state
        .llm()?
        .governance
        .adjust_quota(
            &principal,
            user_id,
            request.operation_id,
            request.currency.into(),
            request.delta_micros,
            request_id(&headers),
        )
        .await?;
    Ok(Json(quota.try_into()?))
}

#[utoipa::path(
    get, path = "/api/admin/v1/users/{id}/usage", tag = "Governance",
    params(("id" = Uuid, Path), UsageQueryParams),
    responses((status = 200, body = AdminUsagePageResponse), (status = 403, body = super::error::ErrorResponse))
)]
pub(crate) async fn list_user_usage(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
    user_id: Result<Path<Uuid>, PathRejection>,
    query: Result<Query<UsageQueryParams>, QueryRejection>,
) -> Result<Json<AdminUsagePageResponse>, ApiError> {
    let Path(user_id) = user_id.map_err(|_| ApiError::invalid_path())?;
    let Query(query) = query.map_err(|_| ApiError::invalid_query())?;
    let usage = state
        .llm()?
        .governance
        .admin_usage(&principal, user_id, query.page, query.page_size)
        .await?;
    Ok(Json(usage.into()))
}
