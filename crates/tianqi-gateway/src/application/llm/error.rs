#[derive(Clone, Copy, Debug, Eq, PartialEq, thiserror::Error)]
pub(crate) enum LlmError {
    #[error("a valid data-plane credential is required")]
    Unauthenticated,
    #[error("the principal is not authorized for this operation")]
    Forbidden,
    #[error("the requested resource was not found")]
    NotFound,
    #[error("the request is invalid")]
    InvalidRequest,
    #[error("the request body exceeds the selected logical model size limit")]
    RequestBodyTooLarge,
    #[error("no route supports the request input modalities")]
    UnsupportedInputModality,
    #[error("the selected route does not support extended thinking")]
    UnsupportedThinking,
    #[error("self-service API keys are disabled for this user")]
    ApiKeyCreationDisabled,
    #[error("the balance for the model pricing currency is insufficient")]
    QuotaExceeded,
    #[error("too many concurrent model invocations")]
    RateLimited,
    #[error("the asset snapshot is unavailable or stale")]
    SnapshotUnavailable,
    #[error("the logical model has no usable route")]
    RouteUnavailable,
    #[error("the selected channel credential is unavailable")]
    CredentialUnavailable,
    #[error("the upstream rejected the channel credential")]
    UpstreamUnauthorized,
    #[error("the upstream rate limit was exceeded")]
    UpstreamRateLimited,
    #[error("the upstream rejected the request")]
    UpstreamRejected,
    #[error("the upstream request timed out")]
    UpstreamTimeout,
    #[error("the upstream is unavailable")]
    UpstreamUnavailable,
    #[error("the upstream returned an invalid response")]
    InvalidUpstreamResponse,
    #[error("the requested state conflicts with the current state")]
    Conflict,
    #[error("the gateway store is unavailable")]
    StoreUnavailable,
}

impl LlmError {
    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            Self::Unauthenticated => "authentication_error",
            Self::Forbidden => "permission_error",
            Self::NotFound => "not_found_error",
            Self::InvalidRequest => "invalid_request_error",
            Self::RequestBodyTooLarge => "request_body_too_large",
            Self::UnsupportedInputModality => "unsupported_input_modality",
            Self::UnsupportedThinking => "unsupported_thinking",
            Self::ApiKeyCreationDisabled => "api_key_creation_disabled",
            Self::QuotaExceeded => "quota_exceeded",
            Self::RateLimited => "rate_limit_error",
            Self::SnapshotUnavailable => "snapshot_unavailable",
            Self::RouteUnavailable => "route_unavailable",
            Self::CredentialUnavailable => "credential_unavailable",
            Self::UpstreamUnauthorized => "upstream_unauthorized",
            Self::UpstreamRateLimited => "upstream_rate_limited",
            Self::UpstreamRejected => "upstream_rejected",
            Self::UpstreamTimeout => "upstream_timeout",
            Self::UpstreamUnavailable => "upstream_unavailable",
            Self::InvalidUpstreamResponse => "invalid_upstream_response",
            Self::Conflict => "conflict",
            Self::StoreUnavailable => "store_unavailable",
        }
    }
}
