use axum::{
    Extension, Json,
    extract::{
        Path, Query, State,
        rejection::{JsonRejection, PathRejection, QueryRejection},
    },
    http::{HeaderMap, StatusCode},
};
use uuid::Uuid;

use super::dto::{
    AccountModelListResponse, ApiKeyListResponse, ApiKeyRouteGroupListResponse,
    CreateApiKeyRequest, CreateApiKeyResponse, QuotaResponse, UsagePageResponse,
};
use crate::{
    adapter::inbound::http::{
        auth::middleware::request_id,
        control::{
            error::{ApiError, ErrorResponse},
            governance_dto::ApiKeyPolicyResponse,
            usage_dto::{AccountUsageSummaryResponse, UsageListQueryParams, UsageSummaryParams},
        },
    },
    domain::identity::Principal,
    state::AppState,
};

#[utoipa::path(
    get,
    path = "/api/me/v1/models",
    tag = "Account",
    responses(
        (status = 200, description = "Current user's authorized text-chat models", body = AccountModelListResponse),
        (status = 401, description = "No valid active session", body = ErrorResponse),
        (status = 503, description = "Account storage unavailable", body = ErrorResponse)
    )
)]
pub(crate) async fn list_account_models(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
) -> Result<Json<AccountModelListResponse>, ApiError> {
    let models = state
        .llm()?
        .governance
        .own_models(principal.user_id)
        .await?;
    Ok(Json(models.into()))
}

#[utoipa::path(
    get,
    path = "/api/me/v1/api-key-policy",
    tag = "Account",
    responses(
        (status = 200, description = "Whether the current user may create self-service API keys", body = ApiKeyPolicyResponse),
        (status = 401, description = "No valid active session", body = ErrorResponse),
        (status = 503, description = "Account storage unavailable", body = ErrorResponse)
    )
)]
pub(crate) async fn get_api_key_policy(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
) -> Result<Json<ApiKeyPolicyResponse>, ApiError> {
    let enabled = state
        .llm()?
        .governance
        .own_api_key_policy(principal.user_id)
        .await?;
    Ok(Json(ApiKeyPolicyResponse { enabled }))
}

#[utoipa::path(
    get,
    path = "/api/me/v1/api-key-route-groups",
    tag = "Account",
    responses(
        (status = 200, description = "Current user's groups available for API key route binding", body = ApiKeyRouteGroupListResponse),
        (status = 401, description = "No valid active session", body = ErrorResponse),
        (status = 503, description = "Account storage unavailable", body = ErrorResponse)
    )
)]
pub(crate) async fn list_api_key_route_groups(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
) -> Result<Json<ApiKeyRouteGroupListResponse>, ApiError> {
    let groups = state
        .llm()?
        .api_keys
        .route_groups(principal.user_id)
        .await?;
    Ok(Json(groups.into()))
}

#[utoipa::path(
    get,
    path = "/api/me/v1/api-keys",
    tag = "Account",
    responses(
        (status = 200, description = "Current user's API keys", body = ApiKeyListResponse),
        (status = 401, description = "No valid session", body = ErrorResponse),
        (status = 503, description = "Account storage unavailable", body = ErrorResponse)
    )
)]
pub(crate) async fn list_api_keys(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
) -> Result<Json<ApiKeyListResponse>, ApiError> {
    let keys = state.llm()?.api_keys.list(principal.user_id).await?;
    Ok(Json(keys.into()))
}

#[utoipa::path(
    post,
    path = "/api/me/v1/api-keys",
    tag = "Account",
    request_body = CreateApiKeyRequest,
    responses(
        (status = 200, description = "Created API key; the secret is returned only once", body = CreateApiKeyResponse),
        (status = 400, description = "Invalid request body or expiry", body = ErrorResponse),
        (status = 401, description = "No valid session", body = ErrorResponse),
        (status = 403, description = "Self-service API keys disabled, origin rejected, or route group is not a current group of the user", body = ErrorResponse),
        (status = 409, description = "API key label or count conflict", body = ErrorResponse),
        (status = 503, description = "Account storage unavailable", body = ErrorResponse)
    )
)]
pub(crate) async fn create_api_key(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
    headers: HeaderMap,
    request: Result<Json<CreateApiKeyRequest>, JsonRejection>,
) -> Result<Json<CreateApiKeyResponse>, ApiError> {
    let Json(request) = request.map_err(|_| ApiError::invalid_body())?;
    let (label, expires_at, route_group_id) = request.into_parts()?;
    let created = state
        .llm()?
        .api_keys
        .create(
            principal.user_id,
            label,
            expires_at,
            route_group_id,
            request_id(&headers),
        )
        .await?;
    Ok(Json(created.into()))
}

#[utoipa::path(
    post,
    path = "/api/me/v1/api-keys/{id}/revoke",
    tag = "Account",
    params(("id" = Uuid, Path, description = "API key ID")),
    responses(
        (status = 204, description = "API key revoked; repeated revocation is idempotent"),
        (status = 400, description = "Invalid API key ID", body = ErrorResponse),
        (status = 401, description = "No valid session", body = ErrorResponse),
        (status = 403, description = "Request origin rejected", body = ErrorResponse),
        (status = 404, description = "API key not found", body = ErrorResponse),
        (status = 503, description = "Account storage unavailable", body = ErrorResponse)
    )
)]
pub(crate) async fn revoke_api_key(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
    headers: HeaderMap,
    key_id: Result<Path<Uuid>, PathRejection>,
) -> Result<StatusCode, ApiError> {
    let Path(key_id) = key_id.map_err(|_| ApiError::invalid_path())?;
    state
        .llm()?
        .api_keys
        .revoke(principal.user_id, key_id, request_id(&headers))
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(
    get,
    path = "/api/me/v1/quota",
    tag = "Account",
    responses(
        (status = 200, description = "Current user's CNY/USD balances", body = QuotaResponse),
        (status = 401, description = "No valid session", body = ErrorResponse),
        (status = 503, description = "Account storage unavailable or inconsistent", body = ErrorResponse)
    )
)]
pub(crate) async fn get_quota(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
) -> Result<Json<QuotaResponse>, ApiError> {
    let quota = state.llm()?.governance.own_quota(principal.user_id).await?;
    Ok(Json(quota.try_into()?))
}

#[utoipa::path(
    get,
    path = "/api/me/v1/usage",
    tag = "Account",
    params(UsageListQueryParams),
    responses(
        (status = 200, description = "Current user's usage page", body = UsagePageResponse),
        (status = 400, description = "Invalid pagination or filters", body = ErrorResponse),
        (status = 401, description = "No valid session", body = ErrorResponse),
        (status = 503, description = "Account storage unavailable", body = ErrorResponse)
    )
)]
pub(crate) async fn list_usage(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
    query: Result<Query<UsageListQueryParams>, QueryRejection>,
) -> Result<Json<UsagePageResponse>, ApiError> {
    let Query(query) = query.map_err(|_| ApiError::invalid_query())?;
    let filter = query.filter().map_err(|_| ApiError::invalid_query())?;
    let (page, page_size) = query.pagination();
    let usage = state
        .llm()?
        .governance
        .own_usage(principal.user_id, filter, page, page_size)
        .await?;
    Ok(Json(usage.into()))
}

#[utoipa::path(
    get,
    path = "/api/me/v1/usage/summary",
    tag = "Account",
    params(UsageSummaryParams),
    responses(
        (status = 200, description = "Current user's usage totals, UTC+8 buckets and per-model usage", body = AccountUsageSummaryResponse),
        (status = 400, description = "Invalid or unaligned time range", body = ErrorResponse),
        (status = 401, description = "No valid session", body = ErrorResponse),
        (status = 503, description = "Account storage unavailable", body = ErrorResponse)
    )
)]
pub(crate) async fn get_account_usage_summary(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
    query: Result<Query<UsageSummaryParams>, QueryRejection>,
) -> Result<Json<AccountUsageSummaryResponse>, ApiError> {
    let Query(query) = query.map_err(|_| ApiError::invalid_query())?;
    let range = query.range().map_err(|_| ApiError::invalid_query())?;
    let summary = state
        .llm()?
        .governance
        .own_usage_summary(principal.user_id, range)
        .await?;
    Ok(Json(summary.into()))
}
