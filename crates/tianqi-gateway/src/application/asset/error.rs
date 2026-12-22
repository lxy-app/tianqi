use crate::domain::asset::AssetError;

#[derive(Clone, Debug, Eq, PartialEq, thiserror::Error)]
pub(crate) enum AssetApplicationError {
    #[error("management permission is required")]
    Forbidden,
    #[error("the requested asset was not found")]
    NotFound,
    #[error("the query parameters are invalid")]
    InvalidQuery,
    #[error("the asset definition is invalid")]
    InvalidDefinition(#[from] AssetError),
    #[error("the asset name is already registered")]
    NameConflict,
    #[error("the asset or its references changed concurrently")]
    Conflict,
    #[error("asset storage is unavailable")]
    StoreUnavailable,
    #[error("the provider target was rejected by the network policy")]
    TargetRejected,
    #[error("provider target validation is unavailable")]
    TargetValidationUnavailable,
    #[error(
        "changing the provider origin requires affected channel credentials to be disabled first"
    )]
    CredentialRequiredForOriginChange,
    #[error("a credential with this label already exists in the channel")]
    CredentialLabelConflict,
    #[error("the server credential master key is unavailable")]
    CredentialKeyUnavailable,
}

impl AssetApplicationError {
    pub(crate) fn is_conflict(&self) -> bool {
        match self {
            Self::Conflict | Self::NameConflict | Self::TargetRejected => true,
            Self::InvalidDefinition(error) => matches!(
                error,
                AssetError::MissingAssetReference { .. }
                    | AssetError::AssetTenantMismatch { .. }
                    | AssetError::UnexpectedAssetKind { .. }
                    | AssetError::RouteModelMismatch { .. }
                    | AssetError::CandidateProviderMismatch { .. }
                    | AssetError::DisabledAssetReference { .. }
                    | AssetError::ProviderModelNotInCatalog { .. }
                    | AssetError::ProviderModelInUse { .. }
                    | AssetError::ChannelModelInUse { .. }
                    | AssetError::ChannelModelNotInChannel { .. }
                    | AssetError::MissingChannelModelBinding { .. }
                    | AssetError::DisabledChannelModel { .. }
                    | AssetError::ChannelModelIdentityConflict { .. }
                    | AssetError::ChannelModelProviderModelImmutable { .. }
                    | AssetError::ProviderModelIdentityConflict { .. }
                    | AssetError::ConflictingEnabledRoute { .. }
                    | AssetError::ConflictingRoutePriority { .. }
            ),
            _ => false,
        }
    }
}
