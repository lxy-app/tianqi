use axum::{
    Json,
    http::StatusCode,
    response::{IntoResponse, Response},
};
use serde::Serialize;
use utoipa::ToSchema;

use crate::application::{
    asset::{AssetApplicationError, DiscoveryError},
    identity::{IdentityApplicationError, tenant::TenantApplicationError},
    llm::LlmError,
    mcp::McpError,
};
use crate::domain::{asset::AssetError, identity::IdentityError};

pub struct ApiError {
    status: StatusCode,
    code: &'static str,
    message: &'static str,
}

impl ApiError {
    const fn new(status: StatusCode, code: &'static str, message: &'static str) -> Self {
        Self {
            status,
            code,
            message,
        }
    }

    pub(crate) const fn not_found() -> Self {
        Self::new(
            StatusCode::NOT_FOUND,
            "not_found",
            "The requested admin API endpoint does not exist.",
        )
    }

    pub(crate) const fn unauthenticated() -> Self {
        Self::new(
            StatusCode::UNAUTHORIZED,
            "unauthenticated",
            "A valid session is required.",
        )
    }

    pub(crate) const fn forbidden() -> Self {
        Self::new(
            StatusCode::FORBIDDEN,
            "forbidden",
            "The required management permission is missing.",
        )
    }

    pub(crate) const fn csrf_rejected() -> Self {
        Self::new(
            StatusCode::FORBIDDEN,
            "csrf_rejected",
            "The write request origin could not be verified.",
        )
    }

    pub(crate) const fn invalid_path() -> Self {
        Self::new(
            StatusCode::BAD_REQUEST,
            "invalid_path",
            "The path parameters are invalid.",
        )
    }

    pub(crate) const fn invalid_body() -> Self {
        Self::new(
            StatusCode::BAD_REQUEST,
            "invalid_body",
            "The JSON request body is invalid.",
        )
    }

    pub(crate) const fn authentication_failed() -> Self {
        Self::new(
            StatusCode::UNAUTHORIZED,
            "authentication_failed",
            "Authentication failed. Please start the login flow again.",
        )
    }

    pub(crate) const fn too_many_requests() -> Self {
        Self::new(
            StatusCode::TOO_MANY_REQUESTS,
            "too_many_requests",
            "Too many authentication attempts. Please try again later.",
        )
    }
}

impl From<IdentityApplicationError> for ApiError {
    fn from(error: IdentityApplicationError) -> Self {
        match error {
            IdentityApplicationError::Unauthenticated
            | IdentityApplicationError::AccountDisabled => Self::unauthenticated(),
            IdentityApplicationError::LoginFailed => Self::authentication_failed(),
            IdentityApplicationError::UserNotFound => Self::new(
                StatusCode::NOT_FOUND,
                "user_not_found",
                "The requested user does not exist.",
            ),
            IdentityApplicationError::Forbidden => Self::forbidden(),
            IdentityApplicationError::InvalidQuery => Self::new(
                StatusCode::BAD_REQUEST,
                "invalid_query",
                "The supplied query parameters are invalid.",
            ),
            IdentityApplicationError::InvalidInvariant(
                IdentityError::LastPlatformAdministrator,
            ) => Self::new(
                StatusCode::CONFLICT,
                "last_platform_admin",
                "The last active platform administrator cannot be disabled or demoted.",
            ),
            IdentityApplicationError::StoreUnavailable => Self::new(
                StatusCode::SERVICE_UNAVAILABLE,
                "identity_unavailable",
                "Identity storage is temporarily unavailable.",
            ),
            IdentityApplicationError::ProviderUnavailable => Self::new(
                StatusCode::SERVICE_UNAVAILABLE,
                "identity_provider_unavailable",
                "The identity provider is temporarily unavailable.",
            ),
        }
    }
}

impl From<TenantApplicationError> for ApiError {
    fn from(error: TenantApplicationError) -> Self {
        match error {
            TenantApplicationError::Forbidden => Self::forbidden(),
            TenantApplicationError::NotFound => Self::new(
                StatusCode::NOT_FOUND,
                "tenant_not_found",
                "The requested tenant does not exist.",
            ),
            TenantApplicationError::SlugConflict => Self::new(
                StatusCode::CONFLICT,
                "tenant_slug_conflict",
                "The tenant slug is already registered.",
            ),
            TenantApplicationError::IdentityBindingConflict => Self::new(
                StatusCode::CONFLICT,
                "identity_binding_conflict",
                "The identity is already bound or the existing user belongs to another tenant.",
            ),
            TenantApplicationError::LastPlatformAdministrator => Self::new(
                StatusCode::CONFLICT,
                "last_platform_admin",
                "Disabling this tenant would leave the platform without an active administrator.",
            ),
            TenantApplicationError::InvalidIdentityBinding => Self::new(
                StatusCode::BAD_REQUEST,
                "invalid_identity_binding",
                "The issuer or subject is invalid.",
            ),
            TenantApplicationError::InvalidQuery => Self::invalid_query(),
            TenantApplicationError::InvalidDefinition(_) => Self::new(
                StatusCode::BAD_REQUEST,
                "invalid_tenant",
                "The supplied tenant definition is invalid.",
            ),
            TenantApplicationError::StoreUnavailable => Self::new(
                StatusCode::SERVICE_UNAVAILABLE,
                "tenant_unavailable",
                "Tenant storage is temporarily unavailable.",
            ),
        }
    }
}

impl From<AssetApplicationError> for ApiError {
    fn from(error: AssetApplicationError) -> Self {
        match error {
            AssetApplicationError::Forbidden => Self::forbidden(),
            AssetApplicationError::NotFound => Self::new(
                StatusCode::NOT_FOUND,
                "asset_not_found",
                "The requested asset does not exist.",
            ),
            AssetApplicationError::InvalidQuery => Self::new(
                StatusCode::BAD_REQUEST,
                "invalid_query",
                "The supplied query parameters are invalid.",
            ),
            AssetApplicationError::NameConflict => Self::new(
                StatusCode::CONFLICT,
                "asset_name_conflict",
                "The asset name is already registered.",
            ),
            AssetApplicationError::Conflict => Self::new(
                StatusCode::CONFLICT,
                "asset_conflict",
                "The asset or its references changed concurrently.",
            ),
            AssetApplicationError::TargetRejected => Self::new(
                StatusCode::CONFLICT,
                "unsafe_provider_target",
                "The provider target was rejected by the network policy.",
            ),
            AssetApplicationError::TargetValidationUnavailable => Self::new(
                StatusCode::SERVICE_UNAVAILABLE,
                "target_validation_unavailable",
                "Provider target validation is temporarily unavailable.",
            ),
            AssetApplicationError::CredentialRequiredForOriginChange => Self::new(
                StatusCode::BAD_REQUEST,
                "channel_credential_required",
                "Changing the provider origin requires affected channel credentials to be disabled first.",
            ),
            AssetApplicationError::CredentialLabelConflict => Self::new(
                StatusCode::CONFLICT,
                "credential_label_conflict",
                "A credential with this label already exists in the channel.",
            ),
            AssetApplicationError::CredentialKeyUnavailable => Self::new(
                StatusCode::SERVICE_UNAVAILABLE,
                "credential_key_unavailable",
                "The server credential master key is not configured.",
            ),
            AssetApplicationError::StoreUnavailable => Self::new(
                StatusCode::SERVICE_UNAVAILABLE,
                "assets_unavailable",
                "Asset storage is temporarily unavailable.",
            ),
            AssetApplicationError::InvalidDefinition(AssetError::ProviderModelInUse { .. }) => {
                Self::new(
                    StatusCode::CONFLICT,
                    "provider_model_in_use",
                    "The provider model is still referenced by a channel model.",
                )
            }
            AssetApplicationError::InvalidDefinition(AssetError::ChannelModelInUse { .. }) => {
                Self::new(
                    StatusCode::CONFLICT,
                    "channel_model_in_use",
                    "The channel model is still referenced by an enabled route.",
                )
            }
            error @ AssetApplicationError::InvalidDefinition(_) if error.is_conflict() => {
                Self::new(
                    StatusCode::CONFLICT,
                    "asset_conflict",
                    "The asset references conflict with this operation.",
                )
            }
            AssetApplicationError::InvalidDefinition(_) => Self::new(
                StatusCode::BAD_REQUEST,
                "invalid_asset",
                "The supplied asset definition is invalid.",
            ),
        }
    }
}

impl From<DiscoveryError> for ApiError {
    fn from(error: DiscoveryError) -> Self {
        match error {
            DiscoveryError::Forbidden => Self::forbidden(),
            DiscoveryError::NotFound => Self::new(
                StatusCode::NOT_FOUND,
                "channel_not_found",
                "The requested channel does not exist.",
            ),
            DiscoveryError::ConnectionUnavailable => Self::new(
                StatusCode::CONFLICT,
                "channel_connection_unavailable",
                "Save and enable the channel connection before discovering models.",
            ),
            DiscoveryError::ConnectionChanged => Self::new(
                StatusCode::CONFLICT,
                "channel_connection_changed",
                "The channel connection changed. Reload it before discovering models.",
            ),
            DiscoveryError::CredentialUnavailable => Self::new(
                StatusCode::SERVICE_UNAVAILABLE,
                "credential_unavailable",
                "The channel credential is not configured or cannot be read.",
            ),
            DiscoveryError::Unsupported => Self::new(
                StatusCode::CONFLICT,
                "model_discovery_unsupported",
                "This channel or protocol does not support model discovery.",
            ),
            DiscoveryError::UpstreamUnauthorized => Self::new(
                StatusCode::BAD_GATEWAY,
                "upstream_unauthorized",
                "The upstream rejected the configured channel credential.",
            ),
            DiscoveryError::RateLimited => Self::new(
                StatusCode::TOO_MANY_REQUESTS,
                "model_discovery_rate_limited",
                "Too many model discovery requests. Please try again later.",
            ),
            DiscoveryError::Timeout => Self::new(
                StatusCode::GATEWAY_TIMEOUT,
                "upstream_timeout",
                "The upstream model discovery request timed out.",
            ),
            DiscoveryError::UpstreamUnavailable => Self::new(
                StatusCode::BAD_GATEWAY,
                "upstream_unavailable",
                "The upstream model discovery endpoint is unavailable.",
            ),
            DiscoveryError::InvalidResponse => Self::new(
                StatusCode::BAD_GATEWAY,
                "invalid_discovery_response",
                "The upstream returned an invalid or oversized model list.",
            ),
            DiscoveryError::StoreUnavailable => Self::new(
                StatusCode::SERVICE_UNAVAILABLE,
                "discovery_store_unavailable",
                "Channel discovery storage or auditing is temporarily unavailable.",
            ),
        }
    }
}

impl From<McpError> for ApiError {
    fn from(error: McpError) -> Self {
        match error {
            McpError::Forbidden => Self::forbidden(),
            McpError::Denied => Self::new(
                StatusCode::FORBIDDEN,
                "mcp_denied",
                "The MCP request is not authorized.",
            ),
            McpError::NotFound | McpError::ToolUnavailable => Self::new(
                StatusCode::NOT_FOUND,
                "mcp_asset_not_found",
                "The requested MCP asset does not exist.",
            ),
            McpError::InvalidInput => Self::new(
                StatusCode::BAD_REQUEST,
                "invalid_mcp_request",
                "The supplied MCP request is invalid.",
            ),
            McpError::InvalidArguments => Self::new(
                StatusCode::BAD_REQUEST,
                "invalid_mcp_arguments",
                "The supplied MCP tool arguments are invalid.",
            ),
            McpError::InvalidDefinition(_) => Self::new(
                StatusCode::BAD_REQUEST,
                "invalid_mcp_definition",
                "The supplied MCP asset definition is invalid.",
            ),
            McpError::InvalidPolicy(_) => Self::new(
                StatusCode::BAD_REQUEST,
                "invalid_mcp_policy",
                "The supplied MCP policy is invalid.",
            ),
            McpError::Unsupported => Self::new(
                StatusCode::BAD_REQUEST,
                "unsupported_mcp_operation",
                "The requested MCP capability is not supported.",
            ),
            McpError::NameConflict => Self::new(
                StatusCode::CONFLICT,
                "mcp_name_conflict",
                "The MCP asset name is already registered.",
            ),
            McpError::Conflict => Self::new(
                StatusCode::CONFLICT,
                "mcp_conflict",
                "The MCP asset or its references conflict with this operation.",
            ),
            McpError::TargetRejected => Self::new(
                StatusCode::CONFLICT,
                "unsafe_mcp_target",
                "The MCP REST target was rejected by the network policy.",
            ),
            McpError::TargetUnavailable => Self::new(
                StatusCode::SERVICE_UNAVAILABLE,
                "mcp_target_unavailable",
                "MCP REST target validation is temporarily unavailable.",
            ),
            McpError::StoreUnavailable => Self::new(
                StatusCode::SERVICE_UNAVAILABLE,
                "mcp_unavailable",
                "MCP storage is temporarily unavailable.",
            ),
            McpError::SnapshotUnavailable | McpError::SnapshotStale => Self::new(
                StatusCode::SERVICE_UNAVAILABLE,
                "mcp_snapshot_unavailable",
                "The MCP runtime snapshot is unavailable or stale.",
            ),
        }
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        (
            self.status,
            Json(ErrorResponse {
                error: ErrorBody {
                    code: self.code,
                    message: self.message,
                },
            }),
        )
            .into_response()
    }
}

impl ApiError {
    pub(crate) const fn invalid_query() -> Self {
        Self::new(
            StatusCode::BAD_REQUEST,
            "invalid_query",
            "The supplied query parameters are invalid.",
        )
    }
}

impl From<LlmError> for ApiError {
    fn from(error: LlmError) -> Self {
        match error {
            LlmError::Unauthenticated => Self::unauthenticated(),
            LlmError::Forbidden | LlmError::ApiKeyCreationDisabled => Self::forbidden(),
            LlmError::NotFound => Self::new(
                StatusCode::NOT_FOUND,
                "resource_not_found",
                "The requested resource does not exist.",
            ),
            LlmError::InvalidRequest
            | LlmError::RequestBodyTooLarge
            | LlmError::UnsupportedInputModality
            | LlmError::UnsupportedThinking => Self::invalid_body(),
            LlmError::QuotaExceeded => Self::new(
                StatusCode::CONFLICT,
                "quota_exceeded",
                "The balance for the requested currency is insufficient.",
            ),
            LlmError::RateLimited => Self::new(
                StatusCode::TOO_MANY_REQUESTS,
                "rate_limited",
                "Too many requests. Please try again later.",
            ),
            LlmError::Conflict => Self::new(
                StatusCode::CONFLICT,
                "resource_conflict",
                "The resource state conflicts with this operation.",
            ),
            LlmError::SnapshotUnavailable
            | LlmError::RouteUnavailable
            | LlmError::CredentialUnavailable
            | LlmError::UpstreamUnauthorized
            | LlmError::UpstreamRateLimited
            | LlmError::UpstreamRejected
            | LlmError::UpstreamTimeout
            | LlmError::UpstreamUnavailable
            | LlmError::InvalidUpstreamResponse
            | LlmError::StoreUnavailable => Self::new(
                StatusCode::SERVICE_UNAVAILABLE,
                "llm_unavailable",
                "The model gateway is temporarily unavailable.",
            ),
        }
    }
}

#[derive(Serialize, ToSchema)]
pub(crate) struct ErrorResponse {
    error: ErrorBody,
}

#[derive(Serialize, ToSchema)]
pub(crate) struct ErrorBody {
    code: &'static str,
    message: &'static str,
}
