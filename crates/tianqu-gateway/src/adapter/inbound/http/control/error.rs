use axum::{
    Json,
    http::StatusCode,
    response::{IntoResponse, Response},
};
use serde::Serialize;
use utoipa::ToSchema;

use crate::application::identity::IdentityApplicationError;
use crate::domain::identity::IdentityError;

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
