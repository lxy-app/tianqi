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
    super::error::{ApiError, ErrorResponse},
    dto::{
        CreateOperationRequest, CreateRestApiRequest, CreateServiceRequest,
        CreateServiceVersionRequest, CreateToolRequest, CreateToolVersionRequest,
        CurrentPolicyResponse, PublishPolicyRequest, RestApiListResponse, RestApiResponse,
        RestOperationResponse, ServiceListResponse, ServiceResponse, ServiceVersionResponse,
        TenantQueryParams, ToolListResponse, ToolResponse, ToolVersionResponse,
    },
};
use crate::{
    adapter::inbound::http::auth::middleware::request_id,
    application::mcp::{McpOperationInput, McpToolExposureInput, McpToolVersionInput},
    domain::identity::Principal,
    state::AppState,
};

#[utoipa::path(
    get,
    path = "/api/admin/v1/mcp/rest-apis",
    tag = "MCP",
    params(TenantQueryParams),
    responses(
        (status = 200, description = "Registered REST API assets", body = RestApiListResponse),
        (status = 401, description = "No valid session", body = ErrorResponse),
        (status = 403, description = "No management role", body = ErrorResponse),
        (status = 503, description = "MCP storage unavailable", body = ErrorResponse)
    )
)]
pub(crate) async fn list_rest_apis(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
    query: Result<Query<TenantQueryParams>, QueryRejection>,
) -> Result<Json<RestApiListResponse>, ApiError> {
    let Query(query) = query.map_err(|_| ApiError::invalid_query())?;
    let apis = state
        .mcp_control()?
        .list_rest_apis(&principal, query.tenant_id)
        .await?;
    Ok(Json(apis.into()))
}

#[utoipa::path(
    post,
    path = "/api/admin/v1/mcp/rest-apis",
    tag = "MCP",
    request_body = CreateRestApiRequest,
    responses(
        (status = 200, description = "Created REST API asset", body = RestApiResponse),
        (status = 400, description = "Invalid REST API name or target", body = ErrorResponse),
        (status = 401, description = "No valid session", body = ErrorResponse),
        (status = 403, description = "Platform administrator required", body = ErrorResponse),
        (status = 404, description = "Target tenant not found or inactive", body = ErrorResponse),
        (status = 409, description = "Unsafe target or duplicate name", body = ErrorResponse),
        (status = 503, description = "MCP storage or target validation unavailable", body = ErrorResponse)
    )
)]
pub(crate) async fn create_rest_api(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
    headers: HeaderMap,
    request: Result<Json<CreateRestApiRequest>, JsonRejection>,
) -> Result<Json<RestApiResponse>, ApiError> {
    let Json(request) = request.map_err(|_| ApiError::invalid_body())?;
    let api = state
        .mcp_control()?
        .create_rest_api(
            &principal,
            request.name,
            request.base_url,
            request.tenant_id,
            request_id(&headers),
        )
        .await?;
    Ok(Json(api.into()))
}

#[utoipa::path(
    post,
    path = "/api/admin/v1/mcp/rest-apis/{id}/disable",
    tag = "MCP",
    params(("id" = Uuid, Path, description = "REST API asset ID")),
    responses(
        (status = 200, description = "Disabled REST API asset", body = RestApiResponse),
        (status = 400, description = "Invalid REST API ID", body = ErrorResponse),
        (status = 401, description = "No valid session", body = ErrorResponse),
        (status = 403, description = "Platform administrator required", body = ErrorResponse),
        (status = 404, description = "REST API not found", body = ErrorResponse),
        (status = 503, description = "MCP storage unavailable", body = ErrorResponse)
    )
)]
pub(crate) async fn disable_rest_api(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
    headers: HeaderMap,
    id: Result<Path<Uuid>, PathRejection>,
) -> Result<Json<RestApiResponse>, ApiError> {
    let Path(id) = id.map_err(|_| ApiError::invalid_path())?;
    let api = state
        .mcp_control()?
        .disable_rest_api(&principal, id, request_id(&headers))
        .await?;
    Ok(Json(api.into()))
}

#[utoipa::path(
    post,
    path = "/api/admin/v1/mcp/rest-apis/{id}/enable",
    tag = "MCP",
    params(("id" = Uuid, Path, description = "REST API asset ID")),
    responses(
        (status = 200, description = "Enabled REST API asset", body = RestApiResponse),
        (status = 400, description = "Invalid REST API ID", body = ErrorResponse),
        (status = 401, description = "No valid session", body = ErrorResponse),
        (status = 403, description = "Platform administrator required", body = ErrorResponse),
        (status = 404, description = "REST API not found", body = ErrorResponse),
        (status = 503, description = "MCP storage unavailable", body = ErrorResponse)
    )
)]
pub(crate) async fn enable_rest_api(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
    headers: HeaderMap,
    id: Result<Path<Uuid>, PathRejection>,
) -> Result<Json<RestApiResponse>, ApiError> {
    let Path(id) = id.map_err(|_| ApiError::invalid_path())?;
    let api = state
        .mcp_control()?
        .enable_rest_api(&principal, id, request_id(&headers))
        .await?;
    Ok(Json(api.into()))
}

#[utoipa::path(
    post,
    path = "/api/admin/v1/mcp/rest-apis/{id}/operations",
    tag = "MCP",
    params(("id" = Uuid, Path, description = "REST API asset ID")),
    request_body = CreateOperationRequest,
    responses(
        (status = 200, description = "Created REST operation", body = RestOperationResponse),
        (status = 400, description = "Invalid REST operation mapping", body = ErrorResponse),
        (status = 401, description = "No valid session", body = ErrorResponse),
        (status = 403, description = "Platform administrator required", body = ErrorResponse),
        (status = 404, description = "REST API not found", body = ErrorResponse),
        (status = 409, description = "Disabled REST API or duplicate operation name", body = ErrorResponse),
        (status = 503, description = "MCP storage unavailable", body = ErrorResponse)
    )
)]
pub(crate) async fn create_operation(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
    headers: HeaderMap,
    id: Result<Path<Uuid>, PathRejection>,
    request: Result<Json<CreateOperationRequest>, JsonRejection>,
) -> Result<Json<RestOperationResponse>, ApiError> {
    let Path(id) = id.map_err(|_| ApiError::invalid_path())?;
    let Json(request) = request.map_err(|_| ApiError::invalid_body())?;
    let operation = state
        .mcp_control()?
        .create_operation(
            &principal,
            id,
            McpOperationInput {
                name: request.name,
                method: request.method.as_str().to_owned(),
                path_template: request.path_template,
                query_parameters: request.query_parameters,
            },
            request_id(&headers),
        )
        .await?;
    Ok(Json(operation.into()))
}

#[utoipa::path(
    get,
    path = "/api/admin/v1/mcp/tools",
    tag = "MCP",
    params(TenantQueryParams),
    responses(
        (status = 200, description = "Registered MCP tools and their versions", body = ToolListResponse),
        (status = 401, description = "No valid session", body = ErrorResponse),
        (status = 403, description = "No management role", body = ErrorResponse),
        (status = 503, description = "MCP storage unavailable", body = ErrorResponse)
    )
)]
pub(crate) async fn list_tools(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
    query: Result<Query<TenantQueryParams>, QueryRejection>,
) -> Result<Json<ToolListResponse>, ApiError> {
    let Query(query) = query.map_err(|_| ApiError::invalid_query())?;
    let tools = state
        .mcp_control()?
        .list_tools(&principal, query.tenant_id)
        .await?;
    Ok(Json(tools.into()))
}

#[utoipa::path(
    post,
    path = "/api/admin/v1/mcp/tools",
    tag = "MCP",
    request_body = CreateToolRequest,
    responses(
        (status = 200, description = "Created MCP tool", body = ToolResponse),
        (status = 400, description = "Invalid tool name", body = ErrorResponse),
        (status = 401, description = "No valid session", body = ErrorResponse),
        (status = 403, description = "Platform administrator required", body = ErrorResponse),
        (status = 404, description = "Target tenant not found or inactive", body = ErrorResponse),
        (status = 409, description = "Tool name conflict", body = ErrorResponse),
        (status = 503, description = "MCP storage unavailable", body = ErrorResponse)
    )
)]
pub(crate) async fn create_tool(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
    headers: HeaderMap,
    request: Result<Json<CreateToolRequest>, JsonRejection>,
) -> Result<Json<ToolResponse>, ApiError> {
    let Json(request) = request.map_err(|_| ApiError::invalid_body())?;
    let tool = state
        .mcp_control()?
        .create_tool(
            &principal,
            request.name,
            request.tenant_id,
            request_id(&headers),
        )
        .await?;
    Ok(Json(tool.into()))
}

#[utoipa::path(
    post,
    path = "/api/admin/v1/mcp/tools/{id}/versions",
    tag = "MCP",
    params(("id" = Uuid, Path, description = "MCP tool ID")),
    request_body = CreateToolVersionRequest,
    responses(
        (status = 200, description = "Created draft MCP tool version", body = ToolVersionResponse),
        (status = 400, description = "Invalid tool definition or schema", body = ErrorResponse),
        (status = 401, description = "No valid session", body = ErrorResponse),
        (status = 403, description = "Platform administrator required", body = ErrorResponse),
        (status = 404, description = "Tool or REST operation not found", body = ErrorResponse),
        (status = 409, description = "Disabled tool, REST API, or operation", body = ErrorResponse),
        (status = 503, description = "MCP storage unavailable", body = ErrorResponse)
    )
)]
pub(crate) async fn create_tool_version(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
    headers: HeaderMap,
    id: Result<Path<Uuid>, PathRejection>,
    request: Result<Json<CreateToolVersionRequest>, JsonRejection>,
) -> Result<Json<ToolVersionResponse>, ApiError> {
    let Path(id) = id.map_err(|_| ApiError::invalid_path())?;
    let Json(request) = request.map_err(|_| ApiError::invalid_body())?;
    let version = state
        .mcp_control()?
        .create_tool_version(
            &principal,
            id,
            McpToolVersionInput {
                description: request.description,
                input_schema: request.input_schema,
                effect: request.effect.as_str().to_owned(),
                risk_level: request.risk_level.as_str().to_owned(),
                rest_operation_id: request.rest_operation_id,
                timeout_seconds: request.timeout_seconds,
            },
            request_id(&headers),
        )
        .await?;
    Ok(Json(version.into()))
}

#[utoipa::path(
    post,
    path = "/api/admin/v1/mcp/tools/{id}/versions/{version}/publish",
    tag = "MCP",
    params(
        ("id" = Uuid, Path, description = "MCP tool ID"),
        ("version" = u32, Path, description = "MCP tool version")
    ),
    responses(
        (status = 200, description = "Published MCP tool version", body = ToolResponse),
        (status = 400, description = "Invalid tool ID or version", body = ErrorResponse),
        (status = 401, description = "No valid session", body = ErrorResponse),
        (status = 403, description = "Platform administrator required", body = ErrorResponse),
        (status = 404, description = "Tool or version not found", body = ErrorResponse),
        (status = 409, description = "Disabled tool, REST API, or operation", body = ErrorResponse),
        (status = 503, description = "MCP storage unavailable", body = ErrorResponse)
    )
)]
pub(crate) async fn publish_tool_version(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
    headers: HeaderMap,
    path: Result<Path<(Uuid, u32)>, PathRejection>,
) -> Result<Json<ToolResponse>, ApiError> {
    let Path((id, version)) = path.map_err(|_| ApiError::invalid_path())?;
    let tool = state
        .mcp_control()?
        .publish_tool_version(&principal, id, version, request_id(&headers))
        .await?;
    Ok(Json(tool.into()))
}

#[utoipa::path(
    post,
    path = "/api/admin/v1/mcp/tools/{id}/disable",
    tag = "MCP",
    params(("id" = Uuid, Path, description = "MCP tool ID")),
    responses(
        (status = 200, description = "Disabled MCP tool", body = ToolResponse),
        (status = 400, description = "Invalid tool ID", body = ErrorResponse),
        (status = 401, description = "No valid session", body = ErrorResponse),
        (status = 403, description = "Platform administrator required", body = ErrorResponse),
        (status = 404, description = "Tool not found", body = ErrorResponse),
        (status = 503, description = "MCP storage unavailable", body = ErrorResponse)
    )
)]
pub(crate) async fn disable_tool(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
    headers: HeaderMap,
    id: Result<Path<Uuid>, PathRejection>,
) -> Result<Json<ToolResponse>, ApiError> {
    let Path(id) = id.map_err(|_| ApiError::invalid_path())?;
    let tool = state
        .mcp_control()?
        .disable_tool(&principal, id, request_id(&headers))
        .await?;
    Ok(Json(tool.into()))
}

#[utoipa::path(
    post,
    path = "/api/admin/v1/mcp/tools/{id}/enable",
    tag = "MCP",
    params(("id" = Uuid, Path, description = "MCP tool ID")),
    responses(
        (status = 200, description = "Enabled MCP tool", body = ToolResponse),
        (status = 400, description = "Invalid tool ID", body = ErrorResponse),
        (status = 401, description = "No valid session", body = ErrorResponse),
        (status = 403, description = "Platform administrator required", body = ErrorResponse),
        (status = 404, description = "Tool not found", body = ErrorResponse),
        (status = 503, description = "MCP storage unavailable", body = ErrorResponse)
    )
)]
pub(crate) async fn enable_tool(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
    headers: HeaderMap,
    id: Result<Path<Uuid>, PathRejection>,
) -> Result<Json<ToolResponse>, ApiError> {
    let Path(id) = id.map_err(|_| ApiError::invalid_path())?;
    let tool = state
        .mcp_control()?
        .enable_tool(&principal, id, request_id(&headers))
        .await?;
    Ok(Json(tool.into()))
}

#[utoipa::path(
    get,
    path = "/api/admin/v1/mcp/services",
    tag = "MCP",
    params(TenantQueryParams),
    responses(
        (status = 200, description = "Registered MCP services and releases", body = ServiceListResponse),
        (status = 401, description = "No valid session", body = ErrorResponse),
        (status = 403, description = "No management role", body = ErrorResponse),
        (status = 503, description = "MCP storage unavailable", body = ErrorResponse)
    )
)]
pub(crate) async fn list_services(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
    query: Result<Query<TenantQueryParams>, QueryRejection>,
) -> Result<Json<ServiceListResponse>, ApiError> {
    let Query(query) = query.map_err(|_| ApiError::invalid_query())?;
    let services = state
        .mcp_control()?
        .list_services(&principal, query.tenant_id)
        .await?;
    Ok(Json(services.into()))
}

#[utoipa::path(
    post,
    path = "/api/admin/v1/mcp/services",
    tag = "MCP",
    request_body = CreateServiceRequest,
    responses(
        (status = 200, description = "Created MCP service", body = ServiceResponse),
        (status = 400, description = "Invalid service name", body = ErrorResponse),
        (status = 401, description = "No valid session", body = ErrorResponse),
        (status = 403, description = "Platform administrator required", body = ErrorResponse),
        (status = 404, description = "Target tenant not found or inactive", body = ErrorResponse),
        (status = 409, description = "Service name conflict", body = ErrorResponse),
        (status = 503, description = "MCP storage unavailable", body = ErrorResponse)
    )
)]
pub(crate) async fn create_service(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
    headers: HeaderMap,
    request: Result<Json<CreateServiceRequest>, JsonRejection>,
) -> Result<Json<ServiceResponse>, ApiError> {
    let Json(request) = request.map_err(|_| ApiError::invalid_body())?;
    let service = state
        .mcp_control()?
        .create_service(
            &principal,
            request.name,
            request.tenant_id,
            request_id(&headers),
        )
        .await?;
    Ok(Json(service.into()))
}

#[utoipa::path(
    post,
    path = "/api/admin/v1/mcp/services/{id}/versions",
    tag = "MCP",
    params(("id" = Uuid, Path, description = "MCP service ID")),
    request_body = CreateServiceVersionRequest,
    responses(
        (status = 200, description = "Created draft MCP service version", body = ServiceVersionResponse),
        (status = 400, description = "Invalid service version", body = ErrorResponse),
        (status = 401, description = "No valid session", body = ErrorResponse),
        (status = 403, description = "Platform administrator required", body = ErrorResponse),
        (status = 404, description = "Service or tool version not found", body = ErrorResponse),
        (status = 409, description = "Disabled service or tool, or unpublished tool version", body = ErrorResponse),
        (status = 503, description = "MCP storage unavailable", body = ErrorResponse)
    )
)]
pub(crate) async fn create_service_version(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
    headers: HeaderMap,
    id: Result<Path<Uuid>, PathRejection>,
    request: Result<Json<CreateServiceVersionRequest>, JsonRejection>,
) -> Result<Json<ServiceVersionResponse>, ApiError> {
    let Path(id) = id.map_err(|_| ApiError::invalid_path())?;
    let Json(request) = request.map_err(|_| ApiError::invalid_body())?;
    let version = state
        .mcp_control()?
        .create_service_version(
            &principal,
            id,
            request
                .tools
                .into_iter()
                .map(|tool| McpToolExposureInput {
                    tool_version_id: tool.tool_version_id,
                    public_name: tool.public_name,
                })
                .collect(),
            request_id(&headers),
        )
        .await?;
    Ok(Json(version.into()))
}

#[utoipa::path(
    post,
    path = "/api/admin/v1/mcp/services/{id}/versions/{version}/publish",
    tag = "MCP",
    params(
        ("id" = Uuid, Path, description = "MCP service ID"),
        ("version" = u32, Path, description = "MCP service version")
    ),
    responses(
        (status = 200, description = "Published MCP service release", body = ServiceResponse),
        (status = 400, description = "Invalid service ID or version", body = ErrorResponse),
        (status = 401, description = "No valid session", body = ErrorResponse),
        (status = 403, description = "Platform administrator required", body = ErrorResponse),
        (status = 404, description = "Service or version not found", body = ErrorResponse),
        (status = 409, description = "Disabled service, tool, REST asset, or invalid reference", body = ErrorResponse),
        (status = 503, description = "MCP storage unavailable", body = ErrorResponse)
    )
)]
pub(crate) async fn publish_service_version(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
    headers: HeaderMap,
    path: Result<Path<(Uuid, u32)>, PathRejection>,
) -> Result<Json<ServiceResponse>, ApiError> {
    let Path((id, version)) = path.map_err(|_| ApiError::invalid_path())?;
    let service = state
        .mcp_control()?
        .publish_service_version(&principal, id, version, request_id(&headers))
        .await?;
    Ok(Json(service.into()))
}

#[utoipa::path(
    post,
    path = "/api/admin/v1/mcp/services/{id}/disable",
    tag = "MCP",
    params(("id" = Uuid, Path, description = "MCP service ID")),
    responses(
        (status = 200, description = "Disabled MCP service", body = ServiceResponse),
        (status = 400, description = "Invalid service ID", body = ErrorResponse),
        (status = 401, description = "No valid session", body = ErrorResponse),
        (status = 403, description = "Platform administrator required", body = ErrorResponse),
        (status = 404, description = "Service not found", body = ErrorResponse),
        (status = 503, description = "MCP storage unavailable", body = ErrorResponse)
    )
)]
pub(crate) async fn disable_service(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
    headers: HeaderMap,
    id: Result<Path<Uuid>, PathRejection>,
) -> Result<Json<ServiceResponse>, ApiError> {
    let Path(id) = id.map_err(|_| ApiError::invalid_path())?;
    let service = state
        .mcp_control()?
        .disable_service(&principal, id, request_id(&headers))
        .await?;
    Ok(Json(service.into()))
}

#[utoipa::path(
    post,
    path = "/api/admin/v1/mcp/services/{id}/enable",
    tag = "MCP",
    params(("id" = Uuid, Path, description = "MCP service ID")),
    responses(
        (status = 200, description = "Enabled MCP service", body = ServiceResponse),
        (status = 400, description = "Invalid service ID", body = ErrorResponse),
        (status = 401, description = "No valid session", body = ErrorResponse),
        (status = 403, description = "Platform administrator required", body = ErrorResponse),
        (status = 404, description = "Service not found", body = ErrorResponse),
        (status = 503, description = "MCP storage unavailable", body = ErrorResponse)
    )
)]
pub(crate) async fn enable_service(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
    headers: HeaderMap,
    id: Result<Path<Uuid>, PathRejection>,
) -> Result<Json<ServiceResponse>, ApiError> {
    let Path(id) = id.map_err(|_| ApiError::invalid_path())?;
    let service = state
        .mcp_control()?
        .enable_service(&principal, id, request_id(&headers))
        .await?;
    Ok(Json(service.into()))
}

#[utoipa::path(
    get,
    path = "/api/admin/v1/mcp/policies/current",
    tag = "MCP",
    params(TenantQueryParams),
    responses(
        (status = 200, description = "Current published MCP policy release", body = CurrentPolicyResponse),
        (status = 401, description = "No valid session", body = ErrorResponse),
        (status = 403, description = "No management role", body = ErrorResponse),
        (status = 404, description = "Target tenant not found", body = ErrorResponse),
        (status = 503, description = "MCP storage unavailable", body = ErrorResponse)
    )
)]
pub(crate) async fn current_policy(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
    query: Result<Query<TenantQueryParams>, QueryRejection>,
) -> Result<Json<CurrentPolicyResponse>, ApiError> {
    let Query(query) = query.map_err(|_| ApiError::invalid_query())?;
    let release = state
        .mcp_control()?
        .current_policy(&principal, query.tenant_id)
        .await?;
    Ok(Json(CurrentPolicyResponse {
        release: release.map(Into::into),
    }))
}

#[utoipa::path(
    put,
    path = "/api/admin/v1/mcp/policies/current",
    tag = "MCP",
    params(TenantQueryParams),
    request_body = PublishPolicyRequest,
    responses(
        (status = 200, description = "Published complete MCP policy release", body = CurrentPolicyResponse),
        (status = 400, description = "Invalid policy rules or references", body = ErrorResponse),
        (status = 401, description = "No valid session", body = ErrorResponse),
        (status = 403, description = "Platform administrator required", body = ErrorResponse),
        (status = 404, description = "Target tenant not found", body = ErrorResponse),
        (status = 409, description = "Policy publication conflict", body = ErrorResponse),
        (status = 503, description = "MCP storage unavailable", body = ErrorResponse)
    )
)]
pub(crate) async fn publish_policy(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
    headers: HeaderMap,
    query: Result<Query<TenantQueryParams>, QueryRejection>,
    request: Result<Json<PublishPolicyRequest>, JsonRejection>,
) -> Result<Json<CurrentPolicyResponse>, ApiError> {
    let Query(query) = query.map_err(|_| ApiError::invalid_query())?;
    let Json(request) = request.map_err(|_| ApiError::invalid_body())?;
    let release = state
        .mcp_control()?
        .publish_policy(
            &principal,
            request.rules.into_iter().map(Into::into).collect(),
            query.tenant_id,
            request_id(&headers),
        )
        .await?;
    Ok(Json(CurrentPolicyResponse {
        release: Some(release.into()),
    }))
}
