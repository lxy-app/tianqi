use axum::{
    Extension, Json,
    extract::{
        Path, Query, State,
        rejection::{JsonRejection, PathRejection, QueryRejection},
    },
    http::{HeaderMap, StatusCode},
};
use uuid::Uuid;

use super::{
    error::ApiError,
    governance_dto::{
        AdjustQuotaRequest, AdminQuotaResponse, AdminUsagePageResponse, ApiKeyPolicyRequest,
        ApiKeyPolicyResponse, CreateGroupRequest, GroupListResponse, GroupMemberListResponse,
        GroupMemberQueryParams, GroupResponse, ListGroupsParams, UpdateGroupMembersRequest,
        UpdateGroupModelsRequest, UpdateGroupRequest,
    },
    usage_dto::{
        AdminUsageSummaryParams, UsageBreakdownQueryParams, UsageBreakdownResponse,
        UsageListQueryParams, UsageSummaryResponse,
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
    get, path = "/api/admin/v1/tenants/{id}/api-key-policy", tag = "Tenants",
    params(("id" = Uuid, Path)),
    responses((status = 200, body = ApiKeyPolicyResponse), (status = 401, body = super::error::ErrorResponse), (status = 403, body = super::error::ErrorResponse), (status = 404, body = super::error::ErrorResponse), (status = 503, body = super::error::ErrorResponse))
)]
pub(crate) async fn get_scoped_tenant_api_key_policy(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
    tenant_id: Result<Path<Uuid>, PathRejection>,
) -> Result<Json<ApiKeyPolicyResponse>, ApiError> {
    let Path(tenant_id) = tenant_id.map_err(|_| ApiError::invalid_path())?;
    let enabled = state
        .llm()?
        .governance
        .tenant_api_keys_enabled_for(&principal, tenant_id)
        .await?;
    Ok(Json(ApiKeyPolicyResponse { enabled }))
}

#[utoipa::path(
    put, path = "/api/admin/v1/tenants/{id}/api-key-policy", tag = "Tenants",
    params(("id" = Uuid, Path)),
    request_body = ApiKeyPolicyRequest,
    responses((status = 200, body = ApiKeyPolicyResponse), (status = 400, body = super::error::ErrorResponse), (status = 401, body = super::error::ErrorResponse), (status = 403, body = super::error::ErrorResponse), (status = 404, body = super::error::ErrorResponse), (status = 503, body = super::error::ErrorResponse))
)]
pub(crate) async fn set_scoped_tenant_api_key_policy(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
    headers: HeaderMap,
    tenant_id: Result<Path<Uuid>, PathRejection>,
    request: Result<Json<ApiKeyPolicyRequest>, JsonRejection>,
) -> Result<Json<ApiKeyPolicyResponse>, ApiError> {
    let Path(tenant_id) = tenant_id.map_err(|_| ApiError::invalid_path())?;
    let Json(request) = request.map_err(|_| ApiError::invalid_body())?;
    state
        .llm()?
        .governance
        .set_tenant_api_keys_enabled_for(
            &principal,
            tenant_id,
            request.enabled,
            request_id(&headers),
        )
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
    get, path = "/api/admin/v1/users/{id}/tenant-api-key-policy", tag = "Governance",
    params(("id" = Uuid, Path)),
    responses(
        (status = 200, description = "Raw policy of the target user's actual tenant", body = ApiKeyPolicyResponse),
        (status = 400, body = super::error::ErrorResponse),
        (status = 401, body = super::error::ErrorResponse),
        (status = 403, body = super::error::ErrorResponse),
        (status = 404, body = super::error::ErrorResponse),
        (status = 503, body = super::error::ErrorResponse)
    )
)]
pub(crate) async fn get_user_tenant_api_key_policy(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
    user_id: Result<Path<Uuid>, PathRejection>,
) -> Result<Json<ApiKeyPolicyResponse>, ApiError> {
    let Path(user_id) = user_id.map_err(|_| ApiError::invalid_path())?;
    let enabled = state
        .llm()?
        .governance
        .admin_user_tenant_api_key_policy(&principal, user_id)
        .await?;
    Ok(Json(ApiKeyPolicyResponse { enabled }))
}

#[utoipa::path(
    get, path = "/api/admin/v1/groups", tag = "Governance", params(ListGroupsParams),
    responses((status = 200, body = GroupListResponse), (status = 403, body = super::error::ErrorResponse))
)]
pub(crate) async fn list_groups(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
    query: Result<Query<ListGroupsParams>, QueryRejection>,
) -> Result<Json<GroupListResponse>, ApiError> {
    let Query(params) = query.map_err(|_| crate::application::llm::LlmError::InvalidRequest)?;
    let groups = state
        .llm()?
        .governance
        .list_groups(&principal, params.tenant_id)
        .await?;
    Ok(Json(GroupListResponse {
        items: groups.into_iter().map(Into::into).collect(),
    }))
}

#[utoipa::path(
    post, path = "/api/admin/v1/groups", tag = "Governance",
    request_body = CreateGroupRequest,
    responses(
        (status = 200, body = GroupResponse),
        (status = 400, body = super::error::ErrorResponse),
        (status = 401, body = super::error::ErrorResponse),
        (status = 403, body = super::error::ErrorResponse),
        (status = 409, body = super::error::ErrorResponse)
    )
)]
pub(crate) async fn create_group(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
    headers: HeaderMap,
    request: Result<Json<CreateGroupRequest>, JsonRejection>,
) -> Result<Json<GroupResponse>, ApiError> {
    let Json(request) = request.map_err(|_| ApiError::invalid_body())?;
    let group = state
        .llm()?
        .governance
        .create_group(
            &principal,
            &request.name,
            request.tenant_id,
            request_id(&headers),
        )
        .await?;
    Ok(Json(group.into()))
}

#[utoipa::path(
    put, path = "/api/admin/v1/groups/{id}", tag = "Governance",
    params(("id" = Uuid, Path)),
    request_body = UpdateGroupRequest,
    responses(
        (status = 200, body = GroupResponse),
        (status = 400, body = super::error::ErrorResponse),
        (status = 401, body = super::error::ErrorResponse),
        (status = 403, body = super::error::ErrorResponse),
        (status = 404, body = super::error::ErrorResponse),
        (status = 409, body = super::error::ErrorResponse)
    )
)]
pub(crate) async fn update_group(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
    headers: HeaderMap,
    group_id: Result<Path<Uuid>, PathRejection>,
    request: Result<Json<UpdateGroupRequest>, JsonRejection>,
) -> Result<Json<GroupResponse>, ApiError> {
    let Path(group_id) = group_id.map_err(|_| ApiError::invalid_path())?;
    let Json(request) = request.map_err(|_| ApiError::invalid_body())?;
    let group = state
        .llm()?
        .governance
        .update_group(&principal, group_id, &request.name, request_id(&headers))
        .await?;
    Ok(Json(group.into()))
}

#[utoipa::path(
    post, path = "/api/admin/v1/groups/{id}/delete", tag = "Governance",
    params(("id" = Uuid, Path)),
    responses(
        (status = 204),
        (status = 401, body = super::error::ErrorResponse),
        (status = 403, body = super::error::ErrorResponse),
        (status = 404, body = super::error::ErrorResponse),
        (status = 409, body = super::error::ErrorResponse)
    )
)]
pub(crate) async fn delete_group(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
    headers: HeaderMap,
    group_id: Result<Path<Uuid>, PathRejection>,
) -> Result<StatusCode, ApiError> {
    let Path(group_id) = group_id.map_err(|_| ApiError::invalid_path())?;
    state
        .llm()?
        .governance
        .delete_group(&principal, group_id, request_id(&headers))
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(
    get, path = "/api/admin/v1/groups/{id}/members", tag = "Governance",
    params(("id" = Uuid, Path), GroupMemberQueryParams),
    responses(
        (status = 200, body = GroupMemberListResponse),
        (status = 400, body = super::error::ErrorResponse),
        (status = 401, body = super::error::ErrorResponse),
        (status = 403, body = super::error::ErrorResponse),
        (status = 404, body = super::error::ErrorResponse)
    )
)]
pub(crate) async fn list_group_members(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
    group_id: Result<Path<Uuid>, PathRejection>,
    query: Result<Query<GroupMemberQueryParams>, QueryRejection>,
) -> Result<Json<GroupMemberListResponse>, ApiError> {
    let Path(group_id) = group_id.map_err(|_| ApiError::invalid_path())?;
    let Query(query) = query.map_err(|_| ApiError::invalid_query())?;
    let members = state
        .llm()?
        .governance
        .group_members(&principal, group_id, query.into())
        .await?;
    Ok(Json(members.into()))
}

#[utoipa::path(
    put, path = "/api/admin/v1/groups/{id}/members", tag = "Governance",
    params(("id" = Uuid, Path)),
    request_body = UpdateGroupMembersRequest,
    responses(
        (status = 200, body = GroupResponse),
        (status = 400, body = super::error::ErrorResponse),
        (status = 401, body = super::error::ErrorResponse),
        (status = 403, body = super::error::ErrorResponse),
        (status = 404, body = super::error::ErrorResponse),
        (status = 409, body = super::error::ErrorResponse)
    )
)]
pub(crate) async fn replace_group_members(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
    headers: HeaderMap,
    group_id: Result<Path<Uuid>, PathRejection>,
    request: Result<Json<UpdateGroupMembersRequest>, JsonRejection>,
) -> Result<Json<GroupResponse>, ApiError> {
    let Path(group_id) = group_id.map_err(|_| ApiError::invalid_path())?;
    let Json(request) = request.map_err(|_| ApiError::invalid_body())?;
    let group = state
        .llm()?
        .governance
        .replace_group_members(&principal, group_id, request.user_ids, request_id(&headers))
        .await?;
    Ok(Json(group.into()))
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
    params(("id" = Uuid, Path), UsageListQueryParams),
    responses(
        (status = 200, body = AdminUsagePageResponse),
        (status = 400, body = super::error::ErrorResponse),
        (status = 403, body = super::error::ErrorResponse)
    )
)]
pub(crate) async fn list_user_usage(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
    user_id: Result<Path<Uuid>, PathRejection>,
    query: Result<Query<UsageListQueryParams>, QueryRejection>,
) -> Result<Json<AdminUsagePageResponse>, ApiError> {
    let Path(user_id) = user_id.map_err(|_| ApiError::invalid_path())?;
    let Query(query) = query.map_err(|_| ApiError::invalid_query())?;
    let filter = query.filter().map_err(|_| ApiError::invalid_query())?;
    let (page, page_size) = query.pagination();
    let usage = state
        .llm()?
        .governance
        .admin_usage(&principal, user_id, filter, page, page_size)
        .await?;
    Ok(Json(usage.into()))
}

#[utoipa::path(
    get, path = "/api/admin/v1/usage/summary", tag = "Governance",
    params(AdminUsageSummaryParams),
    responses(
        (status = 200, description = "Usage totals and UTC+8 buckets for the selected scope", body = UsageSummaryResponse),
        (status = 400, body = super::error::ErrorResponse),
        (status = 403, body = super::error::ErrorResponse),
        (status = 503, body = super::error::ErrorResponse)
    )
)]
pub(crate) async fn get_admin_usage_summary(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
    query: Result<Query<AdminUsageSummaryParams>, QueryRejection>,
) -> Result<Json<UsageSummaryResponse>, ApiError> {
    let Query(query) = query.map_err(|_| ApiError::invalid_query())?;
    let range = query.range().map_err(|_| ApiError::invalid_query())?;
    let summary = state
        .llm()?
        .governance
        .admin_usage_summary(&principal, range, query.scope())
        .await?;
    Ok(Json(summary.into()))
}

#[utoipa::path(
    get, path = "/api/admin/v1/usage/breakdown", tag = "Governance",
    params(UsageBreakdownQueryParams),
    responses(
        (status = 200, description = "Paginated usage ranking by user or by model", body = UsageBreakdownResponse),
        (status = 400, body = super::error::ErrorResponse),
        (status = 403, body = super::error::ErrorResponse),
        (status = 503, body = super::error::ErrorResponse)
    )
)]
pub(crate) async fn get_usage_breakdown(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
    query: Result<Query<UsageBreakdownQueryParams>, QueryRejection>,
) -> Result<Json<UsageBreakdownResponse>, ApiError> {
    let Query(query) = query.map_err(|_| ApiError::invalid_query())?;
    let query = query.into_query().map_err(|_| ApiError::invalid_query())?;
    let breakdown = state
        .llm()?
        .governance
        .admin_usage_breakdown(&principal, query)
        .await?;
    Ok(Json(breakdown.into()))
}
