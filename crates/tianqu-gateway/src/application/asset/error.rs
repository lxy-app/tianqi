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
    #[error("the asset source version or publication state conflicts with this operation")]
    VersionConflict,
    #[error("asset storage is unavailable")]
    StoreUnavailable,
    #[error("the provider target was rejected by the network policy")]
    TargetRejected,
    #[error("provider target validation is unavailable")]
    TargetValidationUnavailable,
}

impl AssetApplicationError {
    pub(crate) fn is_conflict(&self) -> bool {
        match self {
            Self::VersionConflict | Self::NameConflict | Self::TargetRejected => true,
            Self::InvalidDefinition(error) => matches!(
                error,
                AssetError::VersionConflict { .. }
                    | AssetError::VersionNotFound { .. }
                    | AssetError::InvalidVersionState { .. }
                    | AssetError::NoOpenAssetVersion { .. }
                    | AssetError::MissingAssetReference { .. }
                    | AssetError::AssetTenantMismatch { .. }
                    | AssetError::UnexpectedAssetKind { .. }
                    | AssetError::RouteModelMismatch { .. }
                    | AssetError::CandidateProviderMismatch { .. }
                    | AssetError::CandidateProviderCountMismatch { .. }
                    | AssetError::UnpublishedAssetReference { .. }
                    | AssetError::DisabledAssetReference { .. }
                    | AssetError::MissingProviderModelBinding { .. }
                    | AssetError::ProviderModelNotInCatalog { .. }
                    | AssetError::ProviderModelInUse { .. }
                    | AssetError::ProviderModelIdentityConflict { .. }
                    | AssetError::ConflictingEnabledRoute { .. }
            ),
            _ => false,
        }
    }
}
