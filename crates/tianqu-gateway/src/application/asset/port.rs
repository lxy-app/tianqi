use async_trait::async_trait;
use uuid::Uuid;

use super::{
    AssetApplicationError, AssetListQuery, AssetPage, AuditContext, EncryptedProviderCredential,
    StoredProviderCredential,
};
use crate::domain::{
    asset::{Asset, AssetDefinition, AssetKind, DisablePlan, ProviderBaseUrl, UpdatePlan},
    snapshot::SnapshotData,
};

#[async_trait]
pub(crate) trait AssetStore: Send + Sync {
    async fn list_assets(
        &self,
        kind: AssetKind,
        query: AssetListQuery,
    ) -> Result<AssetPage, AssetApplicationError>;

    async fn asset_detail(
        &self,
        kind: AssetKind,
        id: Uuid,
    ) -> Result<Option<Asset>, AssetApplicationError>;

    async fn begin_asset_create(
        &self,
        kind: AssetKind,
    ) -> Result<Box<dyn AssetWriteTransaction>, AssetApplicationError>;

    async fn begin_asset_write(
        &self,
        kind: AssetKind,
        id: Uuid,
    ) -> Result<Box<dyn AssetWriteTransaction>, AssetApplicationError>;

    async fn provider_credential(
        &self,
        provider_id: Uuid,
    ) -> Result<Option<StoredProviderCredential>, AssetApplicationError>;
}

#[async_trait]
pub(crate) trait AssetWriteTransaction: Send {
    async fn lock_change(&mut self) -> Result<(), AssetApplicationError>;

    async fn asset(&mut self) -> Result<Option<Asset>, AssetApplicationError>;

    async fn create_asset(
        &mut self,
        context: AuditContext,
        name: String,
        definition: AssetDefinition,
    ) -> Result<Asset, AssetApplicationError>;

    async fn apply_update(
        &mut self,
        context: AuditContext,
        plan: UpdatePlan,
    ) -> Result<Asset, AssetApplicationError>;

    async fn asset_by_id(
        &mut self,
        kind: AssetKind,
        id: Uuid,
    ) -> Result<Option<Asset>, AssetApplicationError>;

    async fn another_enabled_route_exists(
        &mut self,
        model_id: Uuid,
        excluded_route_id: Uuid,
    ) -> Result<bool, AssetApplicationError>;

    async fn provider_models_in_use(
        &mut self,
        provider_id: Uuid,
    ) -> Result<Vec<Uuid>, AssetApplicationError>;

    async fn provider_credential(
        &mut self,
        provider_id: Uuid,
    ) -> Result<Option<StoredProviderCredential>, AssetApplicationError>;

    async fn set_provider_credential(
        &mut self,
        context: AuditContext,
        provider_id: Uuid,
        credential: EncryptedProviderCredential,
    ) -> Result<(), AssetApplicationError>;

    async fn apply_disable(
        &mut self,
        context: AuditContext,
        plan: DisablePlan,
    ) -> Result<Asset, AssetApplicationError>;

    async fn commit(self: Box<Self>) -> Result<(), AssetApplicationError>;
}

#[async_trait]
pub(crate) trait AssetSnapshotStore: Send + Sync {
    async fn load_snapshot(&self) -> Result<SnapshotData, AssetApplicationError>;
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, thiserror::Error)]
pub(crate) enum ProviderTargetError {
    #[error("the provider target was rejected")]
    Rejected,
    #[error("the provider target could not be validated")]
    Unavailable,
}

#[async_trait]
pub(crate) trait ProviderTargetValidator: Send + Sync {
    async fn validate(&self, target: &ProviderBaseUrl) -> Result<(), ProviderTargetError>;
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, thiserror::Error)]
#[error("the local asset notification channel is closed")]
pub(crate) struct NotificationError;

pub(crate) trait AssetChangeNotifier: Send + Sync {
    fn notify(&self) -> Result<(), NotificationError>;
}
