use axum::{
    Json,
    http::StatusCode,
    response::{IntoResponse, Response},
};
use serde::Serialize;
use utoipa::ToSchema;

use crate::application::{
    asset::{AssetApplicationError, DiscoveryError},
    identity::IdentityApplicationError,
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
                "provider_credential_required",
                "Changing the provider origin requires a new API key.",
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
                    "The provider model is still referenced by an enabled route.",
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
                "provider_not_found",
                "The requested provider does not exist.",
            ),
            DiscoveryError::ConnectionUnavailable => Self::new(
                StatusCode::CONFLICT,
                "provider_connection_unavailable",
                "Save and enable the provider connection before discovering models.",
            ),
            DiscoveryError::ConnectionChanged => Self::new(
                StatusCode::CONFLICT,
                "provider_connection_changed",
                "The provider connection changed. Reload it before discovering models.",
            ),
            DiscoveryError::CredentialUnavailable => Self::new(
                StatusCode::SERVICE_UNAVAILABLE,
                "credential_unavailable",
                "The provider credential is not configured or cannot be read.",
            ),
            DiscoveryError::Unsupported => Self::new(
                StatusCode::CONFLICT,
                "model_discovery_unsupported",
                "This provider or protocol does not support model discovery.",
            ),
            DiscoveryError::UpstreamUnauthorized => Self::new(
                StatusCode::BAD_GATEWAY,
                "upstream_unauthorized",
                "The upstream rejected the configured provider credential.",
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
                "Provider discovery storage or auditing is temporarily unavailable.",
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

#[derive(Serialize, ToSchema)]
pub(crate) struct ErrorResponse {
    error: ErrorBody,
}

#[derive(Serialize, ToSchema)]
pub(crate) struct ErrorBody {
    code: &'static str,
    message: &'static str,
}
