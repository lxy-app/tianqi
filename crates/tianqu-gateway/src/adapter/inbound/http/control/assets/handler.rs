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
        AssetDiffParams, AssetDiffResponse, AssetListResponse, AssetMutationResponse,
        AssetResponse, AssetSnapshotResponse, AssetVersionRequest, CreateAssetRequest,
        CreateModelRequest, CreateProviderRequest, CreateRouteRequest, ListAssetsParams,
        ModelDiscoveryRequest, ModelDiscoveryResponse, UpdateDraftRequest, UpdateModelDraftRequest,
        UpdateProviderDraftRequest, UpdateRouteDraftRequest,
    },
};
use crate::{
    adapter::inbound::http::auth::middleware::request_id,
    application::asset::{AssetApplicationError, DraftUpdateOptions},
    domain::{asset::AssetKind, identity::Principal},
    state::AppState,
};

async fn list_assets(
    state: AppState,
    principal: Principal,
    kind: AssetKind,
    query: Result<Query<ListAssetsParams>, QueryRejection>,
) -> Result<Json<AssetListResponse>, ApiError> {
    let Query(params) = query.map_err(|_| AssetApplicationError::InvalidQuery)?;
    let assets = state
        .assets()?
        .list_assets(&principal, kind, params.try_into()?)
        .await?;
    Ok(Json(assets.into()))
}

async fn create_asset<R: CreateAssetRequest>(
    state: AppState,
    principal: Principal,
    headers: HeaderMap,
    kind: AssetKind,
    request: Result<Json<R>, JsonRejection>,
) -> Result<Json<AssetMutationResponse>, ApiError> {
    let Json(request) = request.map_err(|_| ApiError::invalid_body())?;
    let (name, definition) = request.into_create()?;
    let mutation = state
        .assets()?
        .create_asset(&principal, kind, name, definition, request_id(&headers))
        .await?;
    Ok(Json(mutation.into()))
}

async fn asset_detail(
    state: AppState,
    principal: Principal,
    kind: AssetKind,
    id: Result<Path<Uuid>, PathRejection>,
) -> Result<Json<AssetResponse>, ApiError> {
    let Path(id) = id.map_err(|_| ApiError::invalid_path())?;
    let asset = state.assets()?.asset_detail(&principal, kind, id).await?;
    Ok(Json(asset.into()))
}

async fn update_draft<R: UpdateDraftRequest>(
    state: AppState,
    principal: Principal,
    headers: HeaderMap,
    kind: AssetKind,
    id: Result<Path<Uuid>, PathRejection>,
    request: Result<Json<R>, JsonRejection>,
) -> Result<Json<AssetMutationResponse>, ApiError> {
    let Path(id) = id.map_err(|_| ApiError::invalid_path())?;
    let Json(request) = request.map_err(|_| ApiError::invalid_body())?;
    let (version, source_state, definition, preserve_provider_catalog) = request.into_draft()?;
    if version == Some(0) {
        return Err(AssetApplicationError::InvalidQuery.into());
    }
    let mutation = state
        .assets()?
        .update_draft(
            &principal,
            kind,
            id,
            definition,
            DraftUpdateOptions {
                expected_open_version: version,
                expected_source_state: source_state,
                preserve_provider_catalog,
            },
            request_id(&headers),
        )
        .await?;
    Ok(Json(mutation.into()))
}

async fn asset_diff(
    state: AppState,
    principal: Principal,
    kind: AssetKind,
    id: Result<Path<Uuid>, PathRejection>,
    query: Result<Query<AssetDiffParams>, QueryRejection>,
) -> Result<Json<AssetDiffResponse>, ApiError> {
    let Path(id) = id.map_err(|_| ApiError::invalid_path())?;
    let Query(params) = query.map_err(|_| AssetApplicationError::InvalidQuery)?;
    let diff = state
        .assets()?
        .diff(&principal, kind, id, params.try_into()?)
        .await?;
    Ok(Json(diff.into()))
}

#[derive(Clone, Copy)]
enum VersionAction {
    Publish,
    Disable,
}

async fn mutate_version(
    state: AppState,
    principal: Principal,
    headers: HeaderMap,
    kind: AssetKind,
    id: Result<Path<Uuid>, PathRejection>,
    request: Result<Json<AssetVersionRequest>, JsonRejection>,
    action: VersionAction,
) -> Result<Json<AssetMutationResponse>, ApiError> {
    let Path(id) = id.map_err(|_| ApiError::invalid_path())?;
    let Json(request) = request.map_err(|_| ApiError::invalid_body())?;
    let version = request.version();
    if version == 0 {
        return Err(AssetApplicationError::InvalidQuery.into());
    }
    let request_id = request_id(&headers);
    let assets = state.assets()?;
    let mutation = match action {
        VersionAction::Publish => {
            assets
                .publish(&principal, kind, id, version, request_id)
                .await?
        }
        VersionAction::Disable => {
            assets
                .disable(&principal, kind, id, version, request_id)
                .await?
        }
    };
    Ok(Json(mutation.into()))
}

#[utoipa::path(
    get,
    path = "/api/admin/v1/models",
    tag = "Models",
    params(ListAssetsParams),
    responses(
        (status = 200, description = "Model assets page", body = AssetListResponse),
        (status = 401, description = "No valid session", body = ErrorResponse),
        (status = 403, description = "No management role", body = ErrorResponse),
        (status = 400, description = "Invalid query", body = ErrorResponse),
        (status = 503, description = "Asset storage unavailable", body = ErrorResponse)
    )
)]
pub(crate) async fn list_models(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
    query: Result<Query<ListAssetsParams>, QueryRejection>,
) -> Result<Json<AssetListResponse>, ApiError> {
    list_assets(state, principal, AssetKind::Model, query).await
}

#[utoipa::path(
    post,
    path = "/api/admin/v1/models",
    tag = "Models",
    request_body = CreateModelRequest,
    responses(
        (status = 200, description = "Created and published model version", body = AssetMutationResponse),
        (status = 401, description = "No valid session", body = ErrorResponse),
        (status = 403, description = "Platform administrator required", body = ErrorResponse),
        (status = 400, description = "Invalid body or model definition", body = ErrorResponse),
        (status = 409, description = "Model name or version conflict", body = ErrorResponse),
        (status = 503, description = "Asset storage unavailable", body = ErrorResponse)
    )
)]
pub(crate) async fn create_model(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
    headers: HeaderMap,
    request: Result<Json<CreateModelRequest>, JsonRejection>,
) -> Result<Json<AssetMutationResponse>, ApiError> {
    create_asset(state, principal, headers, AssetKind::Model, request).await
}

#[utoipa::path(
    get,
    path = "/api/admin/v1/models/{id}",
    tag = "Models",
    params(("id" = Uuid, Path, description = "Model asset ID")),
    responses(
        (status = 200, description = "Model asset detail", body = AssetResponse),
        (status = 401, description = "No valid session", body = ErrorResponse),
        (status = 403, description = "No management role", body = ErrorResponse),
        (status = 400, description = "Invalid model asset ID", body = ErrorResponse),
        (status = 404, description = "Model asset not found", body = ErrorResponse),
        (status = 503, description = "Asset storage unavailable", body = ErrorResponse)
    )
)]
pub(crate) async fn get_model(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
    id: Result<Path<Uuid>, PathRejection>,
) -> Result<Json<AssetResponse>, ApiError> {
    asset_detail(state, principal, AssetKind::Model, id).await
}

#[utoipa::path(
    put,
    path = "/api/admin/v1/models/{id}/draft",
    tag = "Models",
    params(("id" = Uuid, Path, description = "Model asset ID")),
    request_body = UpdateModelDraftRequest,
    responses(
        (status = 200, description = "Updated and published model version", body = AssetMutationResponse),
        (status = 401, description = "No valid session", body = ErrorResponse),
        (status = 403, description = "Platform administrator required", body = ErrorResponse),
        (status = 400, description = "Invalid path, body, or model definition", body = ErrorResponse),
        (status = 404, description = "Model asset not found", body = ErrorResponse),
        (status = 409, description = "Model version or publication state conflict", body = ErrorResponse),
        (status = 503, description = "Asset storage unavailable", body = ErrorResponse)
    )
)]
pub(crate) async fn update_model_draft(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
    headers: HeaderMap,
    id: Result<Path<Uuid>, PathRejection>,
    request: Result<Json<UpdateModelDraftRequest>, JsonRejection>,
) -> Result<Json<AssetMutationResponse>, ApiError> {
    update_draft(state, principal, headers, AssetKind::Model, id, request).await
}

#[utoipa::path(
    get,
    path = "/api/admin/v1/models/{id}/diff",
    tag = "Models",
    params(("id" = Uuid, Path, description = "Model asset ID"), AssetDiffParams),
    responses(
        (status = 200, description = "Model definition diff", body = AssetDiffResponse),
        (status = 401, description = "No valid session", body = ErrorResponse),
        (status = 403, description = "No management role", body = ErrorResponse),
        (status = 400, description = "Invalid path or diff query", body = ErrorResponse),
        (status = 404, description = "Model asset not found", body = ErrorResponse),
        (status = 409, description = "Requested model versions cannot be diffed", body = ErrorResponse),
        (status = 503, description = "Asset storage unavailable", body = ErrorResponse)
    )
)]
pub(crate) async fn diff_model(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
    id: Result<Path<Uuid>, PathRejection>,
    query: Result<Query<AssetDiffParams>, QueryRejection>,
) -> Result<Json<AssetDiffResponse>, ApiError> {
    asset_diff(state, principal, AssetKind::Model, id, query).await
}

#[utoipa::path(
    post,
    path = "/api/admin/v1/models/{id}/publish",
    tag = "Models",
    params(("id" = Uuid, Path, description = "Model asset ID")),
    request_body = AssetVersionRequest,
    responses(
        (status = 200, description = "Model version published", body = AssetMutationResponse),
        (status = 401, description = "No valid session", body = ErrorResponse),
        (status = 403, description = "Platform administrator required", body = ErrorResponse),
        (status = 400, description = "Invalid path, body, or model version", body = ErrorResponse),
        (status = 404, description = "Model asset not found", body = ErrorResponse),
        (status = 409, description = "Model version, publication state, or release conflict", body = ErrorResponse),
        (status = 503, description = "Asset storage unavailable", body = ErrorResponse)
    )
)]
pub(crate) async fn publish_model(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
    headers: HeaderMap,
    id: Result<Path<Uuid>, PathRejection>,
    request: Result<Json<AssetVersionRequest>, JsonRejection>,
) -> Result<Json<AssetMutationResponse>, ApiError> {
    mutate_version(
        state,
        principal,
        headers,
        AssetKind::Model,
        id,
        request,
        VersionAction::Publish,
    )
    .await
}

#[utoipa::path(
    post,
    path = "/api/admin/v1/models/{id}/disable",
    tag = "Models",
    params(("id" = Uuid, Path, description = "Model asset ID")),
    request_body = AssetVersionRequest,
    responses(
        (status = 200, description = "Model asset disabled", body = AssetMutationResponse),
        (status = 401, description = "No valid session", body = ErrorResponse),
        (status = 403, description = "Platform administrator required", body = ErrorResponse),
        (status = 400, description = "Invalid path, body, or model version", body = ErrorResponse),
        (status = 404, description = "Model asset not found", body = ErrorResponse),
        (status = 409, description = "Model current-version conflict", body = ErrorResponse),
        (status = 503, description = "Asset storage unavailable", body = ErrorResponse)
    )
)]
pub(crate) async fn disable_model(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
    headers: HeaderMap,
    id: Result<Path<Uuid>, PathRejection>,
    request: Result<Json<AssetVersionRequest>, JsonRejection>,
) -> Result<Json<AssetMutationResponse>, ApiError> {
    mutate_version(
        state,
        principal,
        headers,
        AssetKind::Model,
        id,
        request,
        VersionAction::Disable,
    )
    .await
}

#[utoipa::path(
    get,
    path = "/api/admin/v1/providers",
    tag = "Providers",
    params(ListAssetsParams),
    responses(
        (status = 200, description = "Provider assets page", body = AssetListResponse),
        (status = 401, description = "No valid session", body = ErrorResponse),
        (status = 403, description = "No management role", body = ErrorResponse),
        (status = 400, description = "Invalid query", body = ErrorResponse),
        (status = 503, description = "Asset storage unavailable", body = ErrorResponse)
    )
)]
pub(crate) async fn list_providers(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
    query: Result<Query<ListAssetsParams>, QueryRejection>,
) -> Result<Json<AssetListResponse>, ApiError> {
    list_assets(state, principal, AssetKind::Provider, query).await
}

#[utoipa::path(
    post,
    path = "/api/admin/v1/providers",
    tag = "Providers",
    request_body = CreateProviderRequest,
    responses(
        (status = 200, description = "Created and published provider version", body = AssetMutationResponse),
        (status = 401, description = "No valid session", body = ErrorResponse),
        (status = 403, description = "Platform administrator required", body = ErrorResponse),
        (status = 400, description = "Invalid body or provider definition", body = ErrorResponse),
        (status = 409, description = "Provider name or version conflict", body = ErrorResponse),
        (status = 503, description = "Asset storage unavailable", body = ErrorResponse)
    )
)]
pub(crate) async fn create_provider(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
    headers: HeaderMap,
    request: Result<Json<CreateProviderRequest>, JsonRejection>,
) -> Result<Json<AssetMutationResponse>, ApiError> {
    create_asset(state, principal, headers, AssetKind::Provider, request).await
}

#[utoipa::path(
    get,
    path = "/api/admin/v1/providers/{id}",
    tag = "Providers",
    params(("id" = Uuid, Path, description = "Provider asset ID")),
    responses(
        (status = 200, description = "Provider asset detail", body = AssetResponse),
        (status = 401, description = "No valid session", body = ErrorResponse),
        (status = 403, description = "No management role", body = ErrorResponse),
        (status = 400, description = "Invalid provider asset ID", body = ErrorResponse),
        (status = 404, description = "Provider asset not found", body = ErrorResponse),
        (status = 503, description = "Asset storage unavailable", body = ErrorResponse)
    )
)]
pub(crate) async fn get_provider(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
    id: Result<Path<Uuid>, PathRejection>,
) -> Result<Json<AssetResponse>, ApiError> {
    asset_detail(state, principal, AssetKind::Provider, id).await
}

#[utoipa::path(
    post,
    path = "/api/admin/v1/providers/{id}/model-discovery",
    tag = "Providers",
    params(("id" = Uuid, Path, description = "Provider asset ID")),
    request_body = ModelDiscoveryRequest,
    responses(
        (status = 200, description = "Discovered upstream models", body = ModelDiscoveryResponse),
        (status = 400, description = "Invalid provider ID or connection version", body = ErrorResponse),
        (status = 401, description = "No valid session", body = ErrorResponse),
        (status = 403, description = "Platform administrator required", body = ErrorResponse),
        (status = 404, description = "Provider asset not found", body = ErrorResponse),
        (status = 409, description = "Provider connection is unpublished, disabled, changed, or unsupported", body = ErrorResponse),
        (status = 429, description = "Model discovery rate limit exceeded", body = ErrorResponse),
        (status = 502, description = "Upstream discovery failed", body = ErrorResponse),
        (status = 503, description = "Credential, asset, or audit storage unavailable", body = ErrorResponse),
        (status = 504, description = "Upstream discovery timed out", body = ErrorResponse)
    )
)]
pub(crate) async fn discover_provider_models(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
    headers: HeaderMap,
    id: Result<Path<Uuid>, PathRejection>,
    request: Result<Json<ModelDiscoveryRequest>, JsonRejection>,
) -> Result<Json<ModelDiscoveryResponse>, ApiError> {
    let Path(id) = id.map_err(|_| ApiError::invalid_path())?;
    let Json(request) = request.map_err(|_| ApiError::invalid_body())?;
    let connection_version = request.connection_version();
    if connection_version == 0 {
        return Err(ApiError::invalid_body());
    }
    let result = state
        .model_discovery()?
        .discover(&principal, id, connection_version, request_id(&headers))
        .await?;
    Ok(Json(result.into()))
}

#[utoipa::path(
    put,
    path = "/api/admin/v1/providers/{id}/draft",
    tag = "Providers",
    params(("id" = Uuid, Path, description = "Provider asset ID")),
    request_body = UpdateProviderDraftRequest,
    responses(
        (status = 200, description = "Updated and published provider version", body = AssetMutationResponse),
        (status = 401, description = "No valid session", body = ErrorResponse),
        (status = 403, description = "Platform administrator required", body = ErrorResponse),
        (status = 400, description = "Invalid path, body, or provider definition", body = ErrorResponse),
        (status = 404, description = "Provider asset not found", body = ErrorResponse),
        (status = 409, description = "Provider version or publication state conflict", body = ErrorResponse),
        (status = 503, description = "Asset storage unavailable", body = ErrorResponse)
    )
)]
pub(crate) async fn update_provider_draft(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
    headers: HeaderMap,
    id: Result<Path<Uuid>, PathRejection>,
    request: Result<Json<UpdateProviderDraftRequest>, JsonRejection>,
) -> Result<Json<AssetMutationResponse>, ApiError> {
    update_draft(state, principal, headers, AssetKind::Provider, id, request).await
}

#[utoipa::path(
    get,
    path = "/api/admin/v1/providers/{id}/diff",
    tag = "Providers",
    params(("id" = Uuid, Path, description = "Provider asset ID"), AssetDiffParams),
    responses(
        (status = 200, description = "Provider definition diff", body = AssetDiffResponse),
        (status = 401, description = "No valid session", body = ErrorResponse),
        (status = 403, description = "No management role", body = ErrorResponse),
        (status = 400, description = "Invalid path or diff query", body = ErrorResponse),
        (status = 404, description = "Provider asset not found", body = ErrorResponse),
        (status = 409, description = "Requested provider versions cannot be diffed", body = ErrorResponse),
        (status = 503, description = "Asset storage unavailable", body = ErrorResponse)
    )
)]
pub(crate) async fn diff_provider(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
    id: Result<Path<Uuid>, PathRejection>,
    query: Result<Query<AssetDiffParams>, QueryRejection>,
) -> Result<Json<AssetDiffResponse>, ApiError> {
    asset_diff(state, principal, AssetKind::Provider, id, query).await
}

#[utoipa::path(
    post,
    path = "/api/admin/v1/providers/{id}/publish",
    tag = "Providers",
    params(("id" = Uuid, Path, description = "Provider asset ID")),
    request_body = AssetVersionRequest,
    responses(
        (status = 200, description = "Provider version published", body = AssetMutationResponse),
        (status = 401, description = "No valid session", body = ErrorResponse),
        (status = 403, description = "Platform administrator required", body = ErrorResponse),
        (status = 400, description = "Invalid path, body, or provider version", body = ErrorResponse),
        (status = 404, description = "Provider asset not found", body = ErrorResponse),
        (status = 409, description = "Provider version, target, or release conflict", body = ErrorResponse),
        (status = 503, description = "Asset storage or target validation unavailable", body = ErrorResponse)
    )
)]
pub(crate) async fn publish_provider(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
    headers: HeaderMap,
    id: Result<Path<Uuid>, PathRejection>,
    request: Result<Json<AssetVersionRequest>, JsonRejection>,
) -> Result<Json<AssetMutationResponse>, ApiError> {
    mutate_version(
        state,
        principal,
        headers,
        AssetKind::Provider,
        id,
        request,
        VersionAction::Publish,
    )
    .await
}

#[utoipa::path(
    post,
    path = "/api/admin/v1/providers/{id}/disable",
    tag = "Providers",
    params(("id" = Uuid, Path, description = "Provider asset ID")),
    request_body = AssetVersionRequest,
    responses(
        (status = 200, description = "Provider asset disabled", body = AssetMutationResponse),
        (status = 401, description = "No valid session", body = ErrorResponse),
        (status = 403, description = "Platform administrator required", body = ErrorResponse),
        (status = 400, description = "Invalid path, body, or provider version", body = ErrorResponse),
        (status = 404, description = "Provider asset not found", body = ErrorResponse),
        (status = 409, description = "Provider current-version conflict", body = ErrorResponse),
        (status = 503, description = "Asset storage unavailable", body = ErrorResponse)
    )
)]
pub(crate) async fn disable_provider(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
    headers: HeaderMap,
    id: Result<Path<Uuid>, PathRejection>,
    request: Result<Json<AssetVersionRequest>, JsonRejection>,
) -> Result<Json<AssetMutationResponse>, ApiError> {
    mutate_version(
        state,
        principal,
        headers,
        AssetKind::Provider,
        id,
        request,
        VersionAction::Disable,
    )
    .await
}

#[utoipa::path(
    get,
    path = "/api/admin/v1/routes",
    tag = "Routes",
    params(ListAssetsParams),
    responses(
        (status = 200, description = "Route assets page", body = AssetListResponse),
        (status = 401, description = "No valid session", body = ErrorResponse),
        (status = 403, description = "No management role", body = ErrorResponse),
        (status = 400, description = "Invalid query", body = ErrorResponse),
        (status = 503, description = "Asset storage unavailable", body = ErrorResponse)
    )
)]
pub(crate) async fn list_routes(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
    query: Result<Query<ListAssetsParams>, QueryRejection>,
) -> Result<Json<AssetListResponse>, ApiError> {
    list_assets(state, principal, AssetKind::Route, query).await
}

#[utoipa::path(
    post,
    path = "/api/admin/v1/routes",
    tag = "Routes",
    request_body = CreateRouteRequest,
    responses(
        (status = 200, description = "Created and published route version", body = AssetMutationResponse),
        (status = 401, description = "No valid session", body = ErrorResponse),
        (status = 403, description = "Platform administrator required", body = ErrorResponse),
        (status = 400, description = "Invalid body or route definition", body = ErrorResponse),
        (status = 409, description = "Route name or version conflict", body = ErrorResponse),
        (status = 503, description = "Asset storage unavailable", body = ErrorResponse)
    )
)]
pub(crate) async fn create_route(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
    headers: HeaderMap,
    request: Result<Json<CreateRouteRequest>, JsonRejection>,
) -> Result<Json<AssetMutationResponse>, ApiError> {
    create_asset(state, principal, headers, AssetKind::Route, request).await
}

#[utoipa::path(
    get,
    path = "/api/admin/v1/routes/{id}",
    tag = "Routes",
    params(("id" = Uuid, Path, description = "Route asset ID")),
    responses(
        (status = 200, description = "Route asset detail", body = AssetResponse),
        (status = 401, description = "No valid session", body = ErrorResponse),
        (status = 403, description = "No management role", body = ErrorResponse),
        (status = 400, description = "Invalid route asset ID", body = ErrorResponse),
        (status = 404, description = "Route asset not found", body = ErrorResponse),
        (status = 503, description = "Asset storage unavailable", body = ErrorResponse)
    )
)]
pub(crate) async fn get_route(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
    id: Result<Path<Uuid>, PathRejection>,
) -> Result<Json<AssetResponse>, ApiError> {
    asset_detail(state, principal, AssetKind::Route, id).await
}

#[utoipa::path(
    put,
    path = "/api/admin/v1/routes/{id}/draft",
    tag = "Routes",
    params(("id" = Uuid, Path, description = "Route asset ID")),
    request_body = UpdateRouteDraftRequest,
    responses(
        (status = 200, description = "Updated and published route version", body = AssetMutationResponse),
        (status = 401, description = "No valid session", body = ErrorResponse),
        (status = 403, description = "Platform administrator required", body = ErrorResponse),
        (status = 400, description = "Invalid path, body, or route definition", body = ErrorResponse),
        (status = 404, description = "Route asset not found", body = ErrorResponse),
        (status = 409, description = "Route version or publication state conflict", body = ErrorResponse),
        (status = 503, description = "Asset storage unavailable", body = ErrorResponse)
    )
)]
pub(crate) async fn update_route_draft(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
    headers: HeaderMap,
    id: Result<Path<Uuid>, PathRejection>,
    request: Result<Json<UpdateRouteDraftRequest>, JsonRejection>,
) -> Result<Json<AssetMutationResponse>, ApiError> {
    update_draft(state, principal, headers, AssetKind::Route, id, request).await
}

#[utoipa::path(
    get,
    path = "/api/admin/v1/routes/{id}/diff",
    tag = "Routes",
    params(("id" = Uuid, Path, description = "Route asset ID"), AssetDiffParams),
    responses(
        (status = 200, description = "Route definition diff", body = AssetDiffResponse),
        (status = 401, description = "No valid session", body = ErrorResponse),
        (status = 403, description = "No management role", body = ErrorResponse),
        (status = 400, description = "Invalid path or diff query", body = ErrorResponse),
        (status = 404, description = "Route asset not found", body = ErrorResponse),
        (status = 409, description = "Requested route versions cannot be diffed", body = ErrorResponse),
        (status = 503, description = "Asset storage unavailable", body = ErrorResponse)
    )
)]
pub(crate) async fn diff_route(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
    id: Result<Path<Uuid>, PathRejection>,
    query: Result<Query<AssetDiffParams>, QueryRejection>,
) -> Result<Json<AssetDiffResponse>, ApiError> {
    asset_diff(state, principal, AssetKind::Route, id, query).await
}

#[utoipa::path(
    post,
    path = "/api/admin/v1/routes/{id}/publish",
    tag = "Routes",
    params(("id" = Uuid, Path, description = "Route asset ID")),
    request_body = AssetVersionRequest,
    responses(
        (status = 200, description = "Route version published", body = AssetMutationResponse),
        (status = 401, description = "No valid session", body = ErrorResponse),
        (status = 403, description = "Platform administrator required", body = ErrorResponse),
        (status = 400, description = "Invalid path, body, or route version", body = ErrorResponse),
        (status = 404, description = "Route asset not found", body = ErrorResponse),
        (status = 409, description = "Route version, references, or release conflict", body = ErrorResponse),
        (status = 503, description = "Asset storage or target validation unavailable", body = ErrorResponse)
    )
)]
pub(crate) async fn publish_route(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
    headers: HeaderMap,
    id: Result<Path<Uuid>, PathRejection>,
    request: Result<Json<AssetVersionRequest>, JsonRejection>,
) -> Result<Json<AssetMutationResponse>, ApiError> {
    mutate_version(
        state,
        principal,
        headers,
        AssetKind::Route,
        id,
        request,
        VersionAction::Publish,
    )
    .await
}

#[utoipa::path(
    post,
    path = "/api/admin/v1/routes/{id}/disable",
    tag = "Routes",
    params(("id" = Uuid, Path, description = "Route asset ID")),
    request_body = AssetVersionRequest,
    responses(
        (status = 200, description = "Route asset disabled", body = AssetMutationResponse),
        (status = 401, description = "No valid session", body = ErrorResponse),
        (status = 403, description = "Platform administrator required", body = ErrorResponse),
        (status = 400, description = "Invalid path, body, or route version", body = ErrorResponse),
        (status = 404, description = "Route asset not found", body = ErrorResponse),
        (status = 409, description = "Route current-version conflict", body = ErrorResponse),
        (status = 503, description = "Asset storage unavailable", body = ErrorResponse)
    )
)]
pub(crate) async fn disable_route(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
    headers: HeaderMap,
    id: Result<Path<Uuid>, PathRejection>,
    request: Result<Json<AssetVersionRequest>, JsonRejection>,
) -> Result<Json<AssetMutationResponse>, ApiError> {
    mutate_version(
        state,
        principal,
        headers,
        AssetKind::Route,
        id,
        request,
        VersionAction::Disable,
    )
    .await
}

#[utoipa::path(
    get,
    path = "/api/admin/v1/asset-snapshot",
    tag = "Assets",
    responses(
        (status = 200, description = "Current asset snapshot status", body = AssetSnapshotResponse),
        (status = 401, description = "No valid session", body = ErrorResponse),
        (status = 403, description = "No management role", body = ErrorResponse),
        (status = 503, description = "Asset snapshot service unavailable", body = ErrorResponse)
    )
)]
pub(crate) async fn get_asset_snapshot(
    State(state): State<AppState>,
    Extension(_principal): Extension<Principal>,
) -> Result<Json<AssetSnapshotResponse>, ApiError> {
    let status = state.asset_snapshot()?.status();
    Ok(Json(status.into()))
}
