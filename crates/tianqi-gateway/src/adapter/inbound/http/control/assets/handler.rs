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
        ChannelCredentialListResponse, ChannelCredentialMutationResponse, CreateAssetRequest,
        CreateChannelCredentialRequest, CreateChannelRequest, CreateModelRequest,
        CreateProviderRequest, CreateRouteRequest, ListAssetsParams, ModelDiscoveryResponse,
        RotateChannelCredentialRequest, UpdateAssetRequest, UpdateChannelRequest,
        UpdateModelRequest, UpdateProviderRequest, UpdateRouteRequest,
    },
};
use crate::{
    adapter::inbound::http::auth::middleware::request_id,
    application::asset::AssetApplicationError,
    domain::{
        asset::{AssetDefinition, AssetKind},
        identity::Principal,
    },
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
    let (name, definition, tenant_id) = request.into_create()?;
    let mutation = state
        .assets()?
        .create_asset(
            &principal,
            kind,
            name,
            definition,
            tenant_id,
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
    Ok(Json(asset.into()))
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
    let (name, definition) = request.into_update()?;
    let mutation = state
        .assets()?
        .update_asset(&principal, kind, id, name, definition, request_id(&headers))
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
        (status = 404, description = "Target tenant not found or not active", body = ErrorResponse),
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
        (status = 400, description = "Invalid path, body, model name, or model definition", body = ErrorResponse),
        (status = 404, description = "Model asset not found", body = ErrorResponse),
        (status = 409, description = "Model name conflict, references, or concurrent change conflict", body = ErrorResponse),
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
        (status = 404, description = "Target tenant not found or not active", body = ErrorResponse),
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
    path = "/api/admin/v1/channels/{id}/model-discovery",
    tag = "Channels",
    params(("id" = Uuid, Path, description = "Channel asset ID")),
    responses(
        (status = 200, description = "Discovered upstream models", body = ModelDiscoveryResponse),
        (status = 400, description = "Invalid channel ID", body = ErrorResponse),
        (status = 401, description = "No valid session", body = ErrorResponse),
        (status = 403, description = "Platform administrator required", body = ErrorResponse),
        (status = 404, description = "Channel asset not found", body = ErrorResponse),
        (status = 409, description = "Channel connection is disabled, changed, or unsupported", body = ErrorResponse),
        (status = 429, description = "Model discovery rate limit exceeded", body = ErrorResponse),
        (status = 502, description = "Upstream discovery failed", body = ErrorResponse),
        (status = 503, description = "Credential, asset, or audit storage unavailable", body = ErrorResponse),
        (status = 504, description = "Upstream discovery timed out", body = ErrorResponse)
    )
)]
pub(crate) async fn discover_channel_models(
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
    path = "/api/admin/v1/channels",
    tag = "Channels",
    params(ListAssetsParams),
    responses(
        (status = 200, description = "Channel assets page", body = AssetListResponse),
        (status = 401, description = "No valid session", body = ErrorResponse),
        (status = 403, description = "No management role", body = ErrorResponse),
        (status = 400, description = "Invalid query", body = ErrorResponse),
        (status = 503, description = "Asset storage unavailable", body = ErrorResponse)
    )
)]
pub(crate) async fn list_channels(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
    query: Result<Query<ListAssetsParams>, QueryRejection>,
) -> Result<Json<AssetListResponse>, ApiError> {
    list_assets(state, principal, AssetKind::Channel, query).await
}

#[utoipa::path(
    post,
    path = "/api/admin/v1/channels",
    tag = "Channels",
    request_body = CreateChannelRequest,
    responses(
        (status = 200, description = "Created channel asset", body = AssetMutationResponse),
        (status = 401, description = "No valid session", body = ErrorResponse),
        (status = 403, description = "Platform administrator required", body = ErrorResponse),
        (status = 400, description = "Invalid body or channel definition", body = ErrorResponse),
        (status = 404, description = "Target tenant not found or not active", body = ErrorResponse),
        (status = 409, description = "Channel name, provider, or target conflict", body = ErrorResponse),
        (status = 503, description = "Asset storage unavailable", body = ErrorResponse)
    )
)]
pub(crate) async fn create_channel(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
    headers: HeaderMap,
    request: Result<Json<CreateChannelRequest>, JsonRejection>,
) -> Result<Json<AssetMutationResponse>, ApiError> {
    create_asset(state, principal, headers, AssetKind::Channel, request).await
}

#[utoipa::path(
    get,
    path = "/api/admin/v1/channels/{id}",
    tag = "Channels",
    params(("id" = Uuid, Path, description = "Channel asset ID")),
    responses(
        (status = 200, description = "Channel asset detail", body = AssetResponse),
        (status = 401, description = "No valid session", body = ErrorResponse),
        (status = 403, description = "No management role", body = ErrorResponse),
        (status = 400, description = "Invalid channel asset ID", body = ErrorResponse),
        (status = 404, description = "Channel asset not found", body = ErrorResponse),
        (status = 503, description = "Asset storage unavailable", body = ErrorResponse)
    )
)]
pub(crate) async fn get_channel(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
    id: Result<Path<Uuid>, PathRejection>,
) -> Result<Json<AssetResponse>, ApiError> {
    asset_detail(state, principal, AssetKind::Channel, id).await
}

#[utoipa::path(
    put,
    path = "/api/admin/v1/channels/{id}",
    tag = "Channels",
    params(("id" = Uuid, Path, description = "Channel asset ID")),
    request_body = UpdateChannelRequest,
    responses(
        (status = 200, description = "Updated channel asset", body = AssetMutationResponse),
        (status = 401, description = "No valid session", body = ErrorResponse),
        (status = 403, description = "Platform administrator required", body = ErrorResponse),
        (status = 400, description = "Invalid path, body, or channel definition", body = ErrorResponse),
        (status = 404, description = "Channel asset not found", body = ErrorResponse),
        (status = 409, description = "Channel references, credential origin, or concurrent change conflict", body = ErrorResponse),
        (status = 503, description = "Asset storage or target validation unavailable", body = ErrorResponse)
    )
)]
pub(crate) async fn update_channel(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
    headers: HeaderMap,
    id: Result<Path<Uuid>, PathRejection>,
    request: Result<Json<UpdateChannelRequest>, JsonRejection>,
) -> Result<Json<AssetMutationResponse>, ApiError> {
    let Path(id) = id.map_err(|_| ApiError::invalid_path())?;
    let Json(request) = request.map_err(|_| ApiError::invalid_body())?;
    let (definition, provider_model_additions) = request.into_update()?;
    let mutation = state
        .assets()?
        .update_channel(
            &principal,
            id,
            definition,
            provider_model_additions,
            request_id(&headers),
        )
        .await?;
    Ok(Json(mutation.into()))
}

#[utoipa::path(
    post,
    path = "/api/admin/v1/channels/{id}/disable",
    tag = "Channels",
    params(("id" = Uuid, Path, description = "Channel asset ID")),
    responses(
        (status = 200, description = "Channel asset disabled", body = AssetMutationResponse),
        (status = 401, description = "No valid session", body = ErrorResponse),
        (status = 403, description = "Platform administrator required", body = ErrorResponse),
        (status = 400, description = "Invalid path", body = ErrorResponse),
        (status = 404, description = "Channel asset not found", body = ErrorResponse),
        (status = 503, description = "Asset storage unavailable", body = ErrorResponse)
    )
)]
pub(crate) async fn disable_channel(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
    headers: HeaderMap,
    id: Result<Path<Uuid>, PathRejection>,
) -> Result<Json<AssetMutationResponse>, ApiError> {
    disable_asset(state, principal, headers, AssetKind::Channel, id).await
}

#[utoipa::path(
    get,
    path = "/api/admin/v1/channels/{id}/credentials",
    tag = "Channels",
    params(("id" = Uuid, Path, description = "Channel asset ID")),
    responses(
        (status = 200, description = "Channel credentials", body = ChannelCredentialListResponse),
        (status = 401, description = "No valid session", body = ErrorResponse),
        (status = 403, description = "No management role", body = ErrorResponse),
        (status = 404, description = "Channel asset not found", body = ErrorResponse),
        (status = 503, description = "Asset storage unavailable", body = ErrorResponse)
    )
)]
pub(crate) async fn list_channel_credentials(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
    id: Result<Path<Uuid>, PathRejection>,
) -> Result<Json<ChannelCredentialListResponse>, ApiError> {
    let Path(channel_id) = id.map_err(|_| ApiError::invalid_path())?;
    let credentials = state
        .assets()?
        .channel_credentials(&principal, channel_id)
        .await?;
    Ok(Json(credentials.into()))
}

#[utoipa::path(
    post,
    path = "/api/admin/v1/channels/{id}/credentials",
    tag = "Channels",
    params(("id" = Uuid, Path, description = "Channel asset ID")),
    request_body = CreateChannelCredentialRequest,
    responses(
        (status = 200, description = "Created channel credential", body = ChannelCredentialMutationResponse),
        (status = 400, description = "Invalid credential body", body = ErrorResponse),
        (status = 401, description = "No valid session", body = ErrorResponse),
        (status = 403, description = "Platform administrator required", body = ErrorResponse),
        (status = 404, description = "Channel asset not found", body = ErrorResponse),
        (status = 409, description = "Credential label conflict", body = ErrorResponse),
        (status = 503, description = "Credential or asset storage unavailable", body = ErrorResponse)
    )
)]
pub(crate) async fn create_channel_credential(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
    headers: HeaderMap,
    id: Result<Path<Uuid>, PathRejection>,
    request: Result<Json<CreateChannelCredentialRequest>, JsonRejection>,
) -> Result<Json<ChannelCredentialMutationResponse>, ApiError> {
    let Path(channel_id) = id.map_err(|_| ApiError::invalid_path())?;
    let Json(request) = request.map_err(|_| ApiError::invalid_body())?;
    let (label, api_key) = request.into_parts();
    let mutation = state
        .assets()?
        .create_channel_credential(&principal, channel_id, label, api_key, request_id(&headers))
        .await?;
    Ok(Json(mutation.into()))
}

#[utoipa::path(
    post,
    path = "/api/admin/v1/channels/{id}/credentials/{credential_id}/rotate",
    tag = "Channels",
    params(
        ("id" = Uuid, Path, description = "Channel asset ID"),
        ("credential_id" = Uuid, Path, description = "Credential ID")
    ),
    request_body = RotateChannelCredentialRequest,
    responses(
        (status = 200, description = "Rotated channel credential", body = ChannelCredentialMutationResponse),
        (status = 400, description = "Invalid credential body", body = ErrorResponse),
        (status = 401, description = "No valid session", body = ErrorResponse),
        (status = 403, description = "Platform administrator required", body = ErrorResponse),
        (status = 404, description = "Channel or credential not found", body = ErrorResponse),
        (status = 503, description = "Credential or asset storage unavailable", body = ErrorResponse)
    )
)]
pub(crate) async fn rotate_channel_credential(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
    headers: HeaderMap,
    ids: Result<Path<(Uuid, Uuid)>, PathRejection>,
    request: Result<Json<RotateChannelCredentialRequest>, JsonRejection>,
) -> Result<Json<ChannelCredentialMutationResponse>, ApiError> {
    let Path((channel_id, credential_id)) = ids.map_err(|_| ApiError::invalid_path())?;
    let Json(request) = request.map_err(|_| ApiError::invalid_body())?;
    let mutation = state
        .assets()?
        .rotate_channel_credential(
            &principal,
            channel_id,
            credential_id,
            request.into_api_key(),
            request_id(&headers),
        )
        .await?;
    Ok(Json(mutation.into()))
}

#[utoipa::path(
    post,
    path = "/api/admin/v1/channels/{id}/credentials/{credential_id}/disable",
    tag = "Channels",
    params(
        ("id" = Uuid, Path, description = "Channel asset ID"),
        ("credential_id" = Uuid, Path, description = "Credential ID")
    ),
    responses(
        (status = 200, description = "Disabled channel credential", body = ChannelCredentialMutationResponse),
        (status = 401, description = "No valid session", body = ErrorResponse),
        (status = 403, description = "Platform administrator required", body = ErrorResponse),
        (status = 404, description = "Channel or credential not found", body = ErrorResponse),
        (status = 503, description = "Asset storage unavailable", body = ErrorResponse)
    )
)]
pub(crate) async fn disable_channel_credential(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
    headers: HeaderMap,
    ids: Result<Path<(Uuid, Uuid)>, PathRejection>,
) -> Result<Json<ChannelCredentialMutationResponse>, ApiError> {
    let Path((channel_id, credential_id)) = ids.map_err(|_| ApiError::invalid_path())?;
    let mutation = state
        .assets()?
        .disable_channel_credential(&principal, channel_id, credential_id, request_id(&headers))
        .await?;
    Ok(Json(mutation.into()))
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
        (status = 404, description = "Target tenant not found or not active", body = ErrorResponse),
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
    let Path(id) = id.map_err(|_| ApiError::invalid_path())?;
    let asset = state
        .assets()?
        .asset_detail(&principal, AssetKind::Route, id)
        .await?;
    let group_id = match &asset.definition {
        AssetDefinition::Route(route) => route.group_id,
        _ => None,
    };
    let route_group_name = match group_id {
        Some(group_id) => {
            state
                .assets()?
                .route_group_name(&principal, group_id)
                .await?
        }
        None => None,
    };
    Ok(Json(
        AssetResponse::from(asset).with_route_group_name(route_group_name),
    ))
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
    let Path(id) = id.map_err(|_| ApiError::invalid_path())?;
    let Json(request) = request.map_err(|_| ApiError::invalid_body())?;
    let (definition, scope) = request.into_route_update();
    let mutation = state
        .assets()?
        .update_route(&principal, id, definition, scope, request_id(&headers))
        .await?;
    Ok(Json(mutation.into()))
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
