mod credential;
mod discovery;
mod error;
mod model;
mod port;
mod service;
mod snapshot;

pub(crate) use credential::{
    CHANNEL_LABEL_AAD_VERSION, ChannelCredentialCipher, ChannelCredentialStatus,
    CredentialCipherError, EncryptedChannelCredential, StoredChannelCredential, channel_origin,
    validate_channel_api_key, validate_credential_label,
};
pub(crate) use discovery::{
    ChannelApiKey, ChannelConnection, ChannelDiscoveryResult, ChannelModelDiscovery,
    CredentialResolver, DiscoverChannelModels, DiscoveredModel, DiscoveredModels,
    DiscoveredReasoningLevel, DiscoveryAudit, DiscoveryAuditStore, DiscoveryError,
};
pub(crate) use error::AssetApplicationError;
pub(crate) use model::{
    AssetListQuery, AssetMutation, AssetPage, AssetStatusFilter, AssetSummary, AuditContext,
    ChannelCredentialMutation, RouteScopeUpdate,
};
pub(crate) use port::{
    AssetChangeNotifier, AssetSnapshotStore, AssetStore, AssetWriteTransaction, ChannelTargetError,
    ChannelTargetValidator, NotificationError,
};
pub(crate) use service::AssetService;
pub(crate) use snapshot::{
    AssetSnapshotService, LocalAssetChangeNotifier, SnapshotFailure, SnapshotHealth,
    SnapshotStatusView, SnapshotUseError, run_snapshot_worker,
};

fn validate_page(page: u64, page_size: u64) -> Result<(), AssetApplicationError> {
    if page == 0 || !(1..=100).contains(&page_size) {
        return Err(AssetApplicationError::InvalidQuery);
    }
    page.checked_sub(1)
        .and_then(|page| page.checked_mul(page_size))
        .and_then(|offset| i64::try_from(offset).ok())
        .ok_or(AssetApplicationError::InvalidQuery)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extreme_asset_pages_are_rejected_before_storage() {
        assert_eq!(
            validate_page(u64::MAX, 100),
            Err(AssetApplicationError::InvalidQuery)
        );
        assert_eq!(validate_page(1, 100), Ok(()));
    }
}
