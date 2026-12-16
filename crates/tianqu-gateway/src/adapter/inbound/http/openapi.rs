use utoipa::OpenApi;

use super::{
    auth::{dto::SessionResponse, handler as auth_handler},
    control::{
        assets::{
            dto::{
                AssetChangeResponse, AssetDefinitionResponse, AssetDiffResponse, AssetKindDto,
                AssetListResponse, AssetMutationResponse, AssetResponse, AssetSnapshotResponse,
                AssetStatusDto, AssetSummaryResponse, AssetVersionRequest, CreateModelRequest,
                CreateProviderRequest, CreateRouteRequest, ModelCapabilityDto,
                ModelDefinitionResponse, ModelDiscoveryItemResponse, ModelDiscoveryRequest,
                ModelDiscoveryResponse, ProviderDefinitionResponse, ProviderProtocolDto,
                ReviewStateDto, RouteCandidateRequest, RouteCandidateResponse,
                RouteDefinitionResponse, SnapshotFailureDto, SnapshotHealthDto,
                UpdateModelDraftRequest, UpdateProviderDraftRequest, UpdateRouteDraftRequest,
                VersionResponse,
            },
            handler as asset_handler,
        },
        dto::{
            AuditEventResponse, AuditListResponse, ManagementRoleDto, OverviewResponse,
            UpdateRolesRequest, UpdateStatusRequest, UserDetailResponse, UserListResponse,
            UserMutationResponse, UserResponse, UserStatusDto,
        },
        error::{ErrorBody, ErrorResponse},
        handler,
    },
};

/// OpenAPI contract for the APIs exposed by the gateway itself.
///
/// This is separate from third-party OpenAPI documents imported as REST assets.
#[derive(OpenApi)]
#[openapi(
    info(
        title = "Tianqu AI Gateway API",
        description = "HTTP APIs exposed by the Tianqu AI Gateway control plane."
    ),
    paths(
        auth_handler::login,
        auth_handler::callback,
        auth_handler::current_session,
        auth_handler::logout,
        handler::get_overview,
        handler::list_users,
        handler::get_user,
        handler::update_user_status,
        handler::update_user_roles,
        handler::list_audit_events,
        asset_handler::list_models,
        asset_handler::create_model,
        asset_handler::get_model,
        asset_handler::update_model_draft,
        asset_handler::diff_model,
        asset_handler::publish_model,
        asset_handler::disable_model,
        asset_handler::list_providers,
        asset_handler::create_provider,
        asset_handler::get_provider,
        asset_handler::update_provider_draft,
        asset_handler::diff_provider,
        asset_handler::discover_provider_models,
        asset_handler::publish_provider,
        asset_handler::disable_provider,
        asset_handler::list_routes,
        asset_handler::create_route,
        asset_handler::get_route,
        asset_handler::update_route_draft,
        asset_handler::diff_route,
        asset_handler::publish_route,
        asset_handler::disable_route,
        asset_handler::get_asset_snapshot
    ),
    components(schemas(
        OverviewResponse,
        SessionResponse,
        UserResponse,
        UserListResponse,
        UserDetailResponse,
        UserMutationResponse,
        UserStatusDto,
        ManagementRoleDto,
        UpdateStatusRequest,
        UpdateRolesRequest,
        AuditEventResponse,
        AuditListResponse,
        AssetKindDto,
        ReviewStateDto,
        AssetStatusDto,
        ModelCapabilityDto,
        ProviderProtocolDto,
        CreateModelRequest,
        UpdateModelDraftRequest,
        CreateProviderRequest,
        UpdateProviderDraftRequest,
        RouteCandidateRequest,
        CreateRouteRequest,
        UpdateRouteDraftRequest,
        AssetVersionRequest,
        ModelDefinitionResponse,
        ProviderDefinitionResponse,
        ModelDiscoveryRequest,
        ModelDiscoveryItemResponse,
        ModelDiscoveryResponse,
        RouteCandidateResponse,
        RouteDefinitionResponse,
        AssetDefinitionResponse,
        VersionResponse,
        AssetResponse,
        AssetSummaryResponse,
        AssetListResponse,
        AssetMutationResponse,
        AssetChangeResponse,
        AssetDiffResponse,
        SnapshotHealthDto,
        SnapshotFailureDto,
        AssetSnapshotResponse,
        ErrorResponse,
        ErrorBody
    )),
    tags(
        (name = "Authentication", description = "OIDC session APIs"),
        (name = "Admin", description = "Administrative control-plane APIs"),
        (name = "Users", description = "User and management-role administration"),
        (name = "Audit", description = "Identity and asset audit queries"),
        (name = "Models", description = "Versioned logical model assets"),
        (name = "Providers", description = "Versioned fixed-target model providers"),
        (name = "Routes", description = "Versioned model-to-provider route policies"),
        (name = "Assets", description = "Asset snapshot reconciliation status")
    )
)]
struct ApiDoc;

/// Builds the document from the same definitions used by the HTTP documentation routes.
#[must_use]
pub fn document() -> utoipa::openapi::OpenApi {
    ApiDoc::openapi()
}
