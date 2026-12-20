use crate::domain::identity::IdentityError;

#[derive(Clone, Debug, Eq, PartialEq, thiserror::Error)]
pub(crate) enum IdentityApplicationError {
    #[error("authentication is required")]
    Unauthenticated,
    #[error("the account is disabled")]
    AccountDisabled,
    #[error("the identity provider rejected the login")]
    LoginFailed,
    #[error("the requested user was not found")]
    UserNotFound,
    #[error("management permission is required")]
    Forbidden,
    #[error("the query parameters are invalid")]
    InvalidQuery,
    #[error(transparent)]
    InvalidInvariant(#[from] IdentityError),
    #[error("identity storage is unavailable")]
    StoreUnavailable,
    #[error("identity provider is unavailable")]
    ProviderUnavailable,
}
