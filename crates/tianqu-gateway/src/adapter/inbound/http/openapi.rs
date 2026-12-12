use utoipa::OpenApi;

use super::{
    auth::{dto::SessionResponse, handler as auth_handler},
    control::{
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
        handler::list_audit_events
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
        ErrorResponse,
        ErrorBody
    )),
    tags(
        (name = "Authentication", description = "OIDC session APIs"),
        (name = "Admin", description = "Administrative control-plane APIs"),
        (name = "Users", description = "User and management-role administration"),
        (name = "Audit", description = "Identity audit queries")
    )
)]
struct ApiDoc;

/// Builds the document from the same definitions used by the HTTP documentation routes.
#[must_use]
pub fn document() -> utoipa::openapi::OpenApi {
    ApiDoc::openapi()
}
