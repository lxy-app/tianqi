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
        AssetListResponse, AssetMutationResponse, AssetResponse, AssetSnapshotResponse,
        CreateAssetRequest, CreateModelRequest, CreateProviderRequest, CreateRouteRequest,
        ListAssetsParams, ModelDiscoveryResponse, UpdateAssetRequest, UpdateModelRequest,
        UpdateProviderRequest, UpdateRouteRequest,
    },
};
use crate::{
    adapter::inbound::http::auth::middleware::request_id,
    application::asset::AssetApplicationError,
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
    let (name, definition, provider_api_key) = request.into_create()?;
    let mutation = state
        .assets()?
        .create_asset(
            &principal,
            kind,
            name,
            definition,
            provider_api_key,
            request_id(&headers),
        )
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
    let response: AssetResponse = asset.into();
    let response = with_provider_credential_asset(&state, &principal, kind, id, response).await?;
    Ok(Json(response))
}

async fn update_asset<R: UpdateAssetRequest>(
    state: AppState,
    principal: Principal,
    headers: HeaderMap,
    kind: AssetKind,
    id: Result<Path<Uuid>, PathRejection>,
    request: Result<Json<R>, JsonRejection>,
) -> Result<Json<AssetMutationResponse>, ApiError> {
    let Path(id) = id.map_err(|_| ApiError::invalid_path())?;
    let Json(request) = request.map_err(|_| ApiError::invalid_body())?;
    let (definition, provider_api_key) = request.into_update()?;
    let mutation = state
        .assets()?
        .update_asset(
            &principal,
            kind,
            id,
            definition,
            provider_api_key,
            request_id(&headers),
        )
        .await?;
    Ok(Json(mutation.into()))
}

async fn disable_asset(
    state: AppState,
    principal: Principal,
    headers: HeaderMap,
    kind: AssetKind,
    id: Result<Path<Uuid>, PathRejection>,
) -> Result<Json<AssetMutationResponse>, ApiError> {
    let Path(id) = id.map_err(|_| ApiError::invalid_path())?;
    let mutation = state
        .assets()?
        .disable(&principal, kind, id, request_id(&headers))
        .await?;
    Ok(Json(mutation.into()))
}

async fn with_provider_credential_asset(
    state: &AppState,
    principal: &Principal,
    kind: AssetKind,
    id: Uuid,
    response: AssetResponse,
) -> Result<AssetResponse, ApiError> {
    if kind != AssetKind::Provider {
        return Ok(response);
    }
    let status = state
        .assets()?
        .provider_credential_status(principal, id)
        .await?;
    Ok(response.with_credential(status))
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
        (status = 200, description = "Created model asset", body = AssetMutationResponse),
        (status = 401, description = "No valid session", body = ErrorResponse),
        (status = 403, description = "Platform administrator required", body = ErrorResponse),
        (status = 400, description = "Invalid body or model definition", body = ErrorResponse),
        (status = 409, description = "Model name conflict", body = ErrorResponse),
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
    path = "/api/admin/v1/models/{id}",
    tag = "Models",
    params(("id" = Uuid, Path, description = "Model asset ID")),
    request_body = UpdateModelRequest,
    responses(
        (status = 200, description = "Updated model asset", body = AssetMutationResponse),
        (status = 401, description = "No valid session", body = ErrorResponse),
        (status = 403, description = "Platform administrator required", body = ErrorResponse),
        (status = 400, description = "Invalid path, body, or model definition", body = ErrorResponse),
        (status = 404, description = "Model asset not found", body = ErrorResponse),
        (status = 409, description = "Model references or concurrent change conflict", body = ErrorResponse),
        (status = 503, description = "Asset storage unavailable", body = ErrorResponse)
    )
)]
pub(crate) async fn update_model(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
    headers: HeaderMap,
    id: Result<Path<Uuid>, PathRejection>,
    request: Result<Json<UpdateModelRequest>, JsonRejection>,
) -> Result<Json<AssetMutationResponse>, ApiError> {
    update_asset(state, principal, headers, AssetKind::Model, id, request).await
}

#[utoipa::path(
    post,
    path = "/api/admin/v1/models/{id}/disable",
    tag = "Models",
    params(("id" = Uuid, Path, description = "Model asset ID")),
    responses(
        (status = 200, description = "Model asset disabled", body = AssetMutationResponse),
        (status = 401, description = "No valid session", body = ErrorResponse),
        (status = 403, description = "Platform administrator required", body = ErrorResponse),
        (status = 400, description = "Invalid path", body = ErrorResponse),
        (status = 404, description = "Model asset not found", body = ErrorResponse),
        (status = 503, description = "Asset storage unavailable", body = ErrorResponse)
    )
)]
pub(crate) async fn disable_model(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
    headers: HeaderMap,
    id: Result<Path<Uuid>, PathRejection>,
) -> Result<Json<AssetMutationResponse>, ApiError> {
    disable_asset(state, principal, headers, AssetKind::Model, id).await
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
        (status = 200, description = "Created provider asset", body = AssetMutationResponse),
        (status = 401, description = "No valid session", body = ErrorResponse),
        (status = 403, description = "Platform administrator required", body = ErrorResponse),
        (status = 400, description = "Invalid body or provider definition", body = ErrorResponse),
        (status = 409, description = "Provider name conflict or unsafe target", body = ErrorResponse),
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
    responses(
        (status = 200, description = "Discovered upstream models", body = ModelDiscoveryResponse),
        (status = 400, description = "Invalid provider ID", body = ErrorResponse),
        (status = 401, description = "No valid session", body = ErrorResponse),
        (status = 403, description = "Platform administrator required", body = ErrorResponse),
        (status = 404, description = "Provider asset not found", body = ErrorResponse),
        (status = 409, description = "Provider connection is disabled, changed, or unsupported", body = ErrorResponse),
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
) -> Result<Json<ModelDiscoveryResponse>, ApiError> {
    let Path(id) = id.map_err(|_| ApiError::invalid_path())?;
    let result = state
        .model_discovery()?
        .discover(&principal, id, request_id(&headers))
        .await?;
    Ok(Json(result.into()))
}

#[utoipa::path(
    put,
    path = "/api/admin/v1/providers/{id}",
    tag = "Providers",
    params(("id" = Uuid, Path, description = "Provider asset ID")),
    request_body = UpdateProviderRequest,
    responses(
        (status = 200, description = "Updated provider asset", body = AssetMutationResponse),
        (status = 401, description = "No valid session", body = ErrorResponse),
        (status = 403, description = "Platform administrator required", body = ErrorResponse),
        (status = 400, description = "Invalid path, body, or provider definition", body = ErrorResponse),
        (status = 404, description = "Provider asset not found", body = ErrorResponse),
        (status = 409, description = "Provider references, target, or concurrent change conflict", body = ErrorResponse),
        (status = 503, description = "Asset storage or target validation unavailable", body = ErrorResponse)
    )
)]
pub(crate) async fn update_provider(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
    headers: HeaderMap,
    id: Result<Path<Uuid>, PathRejection>,
    request: Result<Json<UpdateProviderRequest>, JsonRejection>,
) -> Result<Json<AssetMutationResponse>, ApiError> {
    update_asset(state, principal, headers, AssetKind::Provider, id, request).await
}

#[utoipa::path(
    post,
    path = "/api/admin/v1/providers/{id}/disable",
    tag = "Providers",
    params(("id" = Uuid, Path, description = "Provider asset ID")),
    responses(
        (status = 200, description = "Provider asset disabled", body = AssetMutationResponse),
        (status = 401, description = "No valid session", body = ErrorResponse),
        (status = 403, description = "Platform administrator required", body = ErrorResponse),
        (status = 400, description = "Invalid path", body = ErrorResponse),
        (status = 404, description = "Provider asset not found", body = ErrorResponse),
        (status = 503, description = "Asset storage unavailable", body = ErrorResponse)
    )
)]
pub(crate) async fn disable_provider(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
    headers: HeaderMap,
    id: Result<Path<Uuid>, PathRejection>,
) -> Result<Json<AssetMutationResponse>, ApiError> {
    disable_asset(state, principal, headers, AssetKind::Provider, id).await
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
        (status = 200, description = "Created route asset", body = AssetMutationResponse),
        (status = 401, description = "No valid session", body = ErrorResponse),
        (status = 403, description = "Platform administrator required", body = ErrorResponse),
        (status = 400, description = "Invalid body or route definition", body = ErrorResponse),
        (status = 409, description = "Route name or reference conflict", body = ErrorResponse),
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
    path = "/api/admin/v1/routes/{id}",
    tag = "Routes",
    params(("id" = Uuid, Path, description = "Route asset ID")),
    request_body = UpdateRouteRequest,
    responses(
        (status = 200, description = "Updated route asset", body = AssetMutationResponse),
        (status = 401, description = "No valid session", body = ErrorResponse),
        (status = 403, description = "Platform administrator required", body = ErrorResponse),
        (status = 400, description = "Invalid path, body, or route definition", body = ErrorResponse),
        (status = 404, description = "Route asset not found", body = ErrorResponse),
        (status = 409, description = "Route references or concurrent change conflict", body = ErrorResponse),
        (status = 503, description = "Asset storage unavailable", body = ErrorResponse)
    )
)]
pub(crate) async fn update_route(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
    headers: HeaderMap,
    id: Result<Path<Uuid>, PathRejection>,
    request: Result<Json<UpdateRouteRequest>, JsonRejection>,
) -> Result<Json<AssetMutationResponse>, ApiError> {
    update_asset(state, principal, headers, AssetKind::Route, id, request).await
}

#[utoipa::path(
    post,
    path = "/api/admin/v1/routes/{id}/disable",
    tag = "Routes",
    params(("id" = Uuid, Path, description = "Route asset ID")),
    responses(
        (status = 200, description = "Route asset disabled", body = AssetMutationResponse),
        (status = 401, description = "No valid session", body = ErrorResponse),
        (status = 403, description = "Platform administrator required", body = ErrorResponse),
        (status = 400, description = "Invalid path", body = ErrorResponse),
        (status = 404, description = "Route asset not found", body = ErrorResponse),
        (status = 503, description = "Asset storage unavailable", body = ErrorResponse)
    )
)]
pub(crate) async fn disable_route(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
    headers: HeaderMap,
    id: Result<Path<Uuid>, PathRejection>,
) -> Result<Json<AssetMutationResponse>, ApiError> {
    disable_asset(state, principal, headers, AssetKind::Route, id).await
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
