use axum::{
    Json,
    http::StatusCode,
    response::{IntoResponse, Response},
};

use super::dto::{AnthropicErrorBody, AnthropicErrorResponse};
use crate::application::llm::LlmError;

pub(crate) struct MessagesError {
    status: StatusCode,
    kind: &'static str,
    message: &'static str,
}

impl MessagesError {
    pub(crate) const fn new(status: StatusCode, kind: &'static str, message: &'static str) -> Self {
        Self {
            status,
            kind,
            message,
        }
    }

    pub(crate) const fn invalid_body() -> Self {
        Self::new(
            StatusCode::BAD_REQUEST,
            "invalid_request_error",
            "The request body is not a supported Anthropic Messages request.",
        )
    }

    pub(crate) const fn unsupported_input_modality() -> Self {
        Self::new(
            StatusCode::BAD_REQUEST,
            "invalid_request_error",
            "The logical model has no route that supports the request input modalities.",
        )
    }

    pub(crate) const fn unsupported_thinking() -> Self {
        Self::new(
            StatusCode::BAD_REQUEST,
            "invalid_request_error",
            "The selected model route does not support Extended Thinking.",
        )
    }

    pub(crate) const fn body_too_large() -> Self {
        Self::new(
            StatusCode::PAYLOAD_TOO_LARGE,
            "invalid_request_error",
            "The request body exceeds the gateway size limit.",
        )
    }

    pub(crate) const fn invalid_model_query() -> Self {
        Self::new(
            StatusCode::BAD_REQUEST,
            "invalid_request_error",
            "The model list pagination query is invalid.",
        )
    }

    pub(crate) const fn invalid_model_protocol() -> Self {
        Self::new(
            StatusCode::BAD_REQUEST,
            "invalid_request_error",
            "The model list request requires anthropic-version 2023-06-01.",
        )
    }

    pub(crate) const fn unauthenticated() -> Self {
        Self::new(
            StatusCode::UNAUTHORIZED,
            "authentication_error",
            "A valid gateway API key or OIDC access token is required.",
        )
    }

    pub(crate) const fn kind(&self) -> &'static str {
        self.kind
    }

    pub(crate) const fn message(&self) -> &'static str {
        self.message
    }
}

impl From<LlmError> for MessagesError {
    fn from(error: LlmError) -> Self {
        match error {
            LlmError::Unauthenticated => Self::new(
                StatusCode::UNAUTHORIZED,
                "authentication_error",
                "A valid gateway API key or OIDC access token is required.",
            ),
            LlmError::Forbidden => Self::new(
                StatusCode::FORBIDDEN,
                "permission_error",
                "The principal is not authorized for this logical model.",
            ),
            LlmError::NotFound => Self::new(
                StatusCode::NOT_FOUND,
                "not_found_error",
                "The logical model was not found.",
            ),
            LlmError::RequestBodyTooLarge => Self::new(
                StatusCode::PAYLOAD_TOO_LARGE,
                "invalid_request_error",
                "The request body exceeds the selected logical model size limit.",
            ),
            LlmError::UnsupportedInputModality => Self::unsupported_input_modality(),
            LlmError::UnsupportedThinking => Self::unsupported_thinking(),
            LlmError::InvalidRequest | LlmError::ApiKeyCreationDisabled | LlmError::Conflict => {
                Self::new(
                    StatusCode::BAD_REQUEST,
                    "invalid_request_error",
                    "The Messages request is invalid for the selected logical model.",
                )
            }
            LlmError::QuotaExceeded => Self::new(
                StatusCode::TOO_MANY_REQUESTS,
                "rate_limit_error",
                "The balance for the model pricing currency is insufficient.",
            ),
            LlmError::RateLimited | LlmError::UpstreamRateLimited => Self::new(
                StatusCode::TOO_MANY_REQUESTS,
                "rate_limit_error",
                "The request rate or concurrency limit was exceeded.",
            ),
            LlmError::SnapshotUnavailable | LlmError::RouteUnavailable => Self::new(
                StatusCode::SERVICE_UNAVAILABLE,
                "overloaded_error",
                "The model route is temporarily unavailable.",
            ),
            LlmError::CredentialUnavailable => Self::new(
                StatusCode::SERVICE_UNAVAILABLE,
                "api_error",
                "The selected channel credential is unavailable.",
            ),
            LlmError::StoreUnavailable => Self::new(
                StatusCode::SERVICE_UNAVAILABLE,
                "api_error",
                "The model gateway storage is temporarily unavailable.",
            ),
            LlmError::UpstreamTimeout => Self::new(
                StatusCode::GATEWAY_TIMEOUT,
                "api_error",
                "The upstream model request timed out.",
            ),
            LlmError::UpstreamUnauthorized
            | LlmError::UpstreamRejected
            | LlmError::UpstreamUnavailable
            | LlmError::InvalidUpstreamResponse => Self::new(
                StatusCode::BAD_GATEWAY,
                "api_error",
                "The upstream model request did not complete successfully.",
            ),
        }
    }
}

impl IntoResponse for MessagesError {
    fn into_response(self) -> Response {
        (
            self.status,
            Json(AnthropicErrorResponse {
                kind: "error",
                error: AnthropicErrorBody {
                    kind: self.kind,
                    message: self.message,
                },
            }),
        )
            .into_response()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unsupported_input_modality_is_a_bad_request() {
        let error = MessagesError::from(LlmError::UnsupportedInputModality);
        assert_eq!(error.status, StatusCode::BAD_REQUEST);
        assert_eq!(error.kind(), "invalid_request_error");
        assert_eq!(
            error.message(),
            "The logical model has no route that supports the request input modalities."
        );
    }

    #[test]
    fn unsupported_thinking_is_a_bad_request() {
        let error = MessagesError::from(LlmError::UnsupportedThinking);
        assert_eq!(error.status, StatusCode::BAD_REQUEST);
        assert_eq!(error.kind(), "invalid_request_error");
        assert_eq!(
            error.message(),
            "The selected model route does not support Extended Thinking."
        );
    }

    #[test]
    fn selected_model_request_size_limit_is_a_payload_too_large() {
        let error = MessagesError::from(LlmError::RequestBodyTooLarge);
        assert_eq!(error.status, StatusCode::PAYLOAD_TOO_LARGE);
        assert_eq!(error.kind(), "invalid_request_error");
        assert_eq!(
            error.message(),
            "The request body exceeds the selected logical model size limit."
        );
    }

    #[test]
    fn unavailable_errors_are_not_reported_as_model_overload() {
        for (error, expected_kind, expected_message) in [
            (
                LlmError::SnapshotUnavailable,
                "overloaded_error",
                "The model route is temporarily unavailable.",
            ),
            (
                LlmError::RouteUnavailable,
                "overloaded_error",
                "The model route is temporarily unavailable.",
            ),
            (
                LlmError::CredentialUnavailable,
                "api_error",
                "The selected channel credential is unavailable.",
            ),
            (
                LlmError::StoreUnavailable,
                "api_error",
                "The model gateway storage is temporarily unavailable.",
            ),
        ] {
            let mapped = MessagesError::from(error);
            assert_eq!(mapped.status, StatusCode::SERVICE_UNAVAILABLE);
            assert_eq!(mapped.kind(), expected_kind);
            assert_eq!(mapped.message(), expected_message);
        }
    }
}
