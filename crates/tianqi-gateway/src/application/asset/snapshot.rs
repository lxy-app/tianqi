use std::{
    sync::{Arc, RwLock},
    time::Duration,
};

use time::OffsetDateTime;
use tokio::sync::watch;

use super::{
    AssetChangeNotifier, AssetSnapshotStore, ChannelTargetError, ChannelTargetValidator,
    NotificationError,
};
use crate::domain::{
    asset::{AssetDefinition, AssetKind, ProviderBaseUrl},
    snapshot::{AssetSnapshot, SnapshotResolveError},
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum SnapshotHealth {
    Ready,
    Stale,
    Unavailable,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum SnapshotFailure {
    Load,
    Validation,
    Target,
}

#[derive(Clone, Debug)]
pub(crate) struct SnapshotStatusView {
    pub(crate) health: SnapshotHealth,
    pub(crate) revision: Option<u64>,
    pub(crate) refreshed_at: Option<OffsetDateTime>,
    pub(crate) max_staleness_seconds: u64,
    pub(crate) last_failure: Option<SnapshotFailure>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, thiserror::Error)]
pub(crate) enum SnapshotUseError {
    #[error("no complete asset snapshot is available")]
    Unavailable,
    #[error("the asset snapshot exceeds its maximum staleness")]
    Stale,
    #[error("the requested model has no usable published route")]
    NoRoute,
}

impl From<SnapshotResolveError> for SnapshotUseError {
    fn from(_: SnapshotResolveError) -> Self {
        Self::NoRoute
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, thiserror::Error)]
pub(crate) enum SnapshotRefreshError {
    #[error("asset snapshot loading failed")]
    Load,
    #[error("asset snapshot validation failed")]
    Validation,
    #[error("provider target validation failed")]
    Target,
}

struct SnapshotState {
    snapshot: Option<Arc<AssetSnapshot>>,
    refreshed_at: Option<OffsetDateTime>,
    last_failure: Option<SnapshotFailure>,
}

/// Owns only the last fully validated snapshot. Failed refreshes never expose
/// partially loaded rows and never clear the last-known-good snapshot.
pub(crate) struct AssetSnapshotService {
    store: Arc<dyn AssetSnapshotStore>,
    target_validator: Arc<dyn ChannelTargetValidator>,
    max_staleness: Duration,
    state: RwLock<SnapshotState>,
}

impl AssetSnapshotService {
    pub(crate) fn new(
        store: Arc<dyn AssetSnapshotStore>,
        target_validator: Arc<dyn ChannelTargetValidator>,
        max_staleness: Duration,
    ) -> Self {
        Self {
            store,
            target_validator,
            max_staleness,
            state: RwLock::new(SnapshotState {
                snapshot: None,
                refreshed_at: None,
                last_failure: None,
            }),
        }
    }

    pub(crate) async fn refresh(&self) -> Result<SnapshotStatusView, SnapshotRefreshError> {
        self.refresh_at(OffsetDateTime::now_utc()).await
    }

    pub(crate) async fn refresh_at(
        &self,
        now: OffsetDateTime,
    ) -> Result<SnapshotStatusView, SnapshotRefreshError> {
        let result = self.load_complete().await;
        match result {
            Ok(snapshot) => {
                let revision = snapshot.revision();
                let mut state = self.write_state()?;
                state.snapshot = Some(Arc::new(snapshot));
                state.refreshed_at = Some(now);
                state.last_failure = None;
                drop(state);
                tracing::info!(revision, "asset snapshot activated");
                Ok(self.status_at(now))
            }
            Err(error) => {
                let failure = match error {
                    SnapshotRefreshError::Load => SnapshotFailure::Load,
                    SnapshotRefreshError::Validation => SnapshotFailure::Validation,
                    SnapshotRefreshError::Target => SnapshotFailure::Target,
                };
                self.write_state()?.last_failure = Some(failure);
                Err(error)
            }
        }
    }

    async fn load_complete(&self) -> Result<AssetSnapshot, SnapshotRefreshError> {
        let data = self
            .store
            .load_snapshot()
            .await
            .map_err(|_| SnapshotRefreshError::Load)?;
        for asset in &data.assets {
            if asset.kind == AssetKind::Provider && !asset.disabled {
                let AssetDefinition::Provider(provider) = &asset.definition else {
                    return Err(SnapshotRefreshError::Validation);
                };
                self.target_validator
                    .validate(&provider.base_url)
                    .await
                    .map_err(|error| match error {
                        ChannelTargetError::Rejected | ChannelTargetError::Unavailable => {
                            SnapshotRefreshError::Target
                        }
                    })?;
            }
        }
        for rest_api in &data.mcp.rest_apis {
            if rest_api.disabled {
                continue;
            }
            let target = ProviderBaseUrl::parse(rest_api.base_url.as_str())
                .map_err(|_| SnapshotRefreshError::Validation)?;
            self.target_validator
                .validate(&target)
                .await
                .map_err(|error| match error {
                    ChannelTargetError::Rejected | ChannelTargetError::Unavailable => {
                        SnapshotRefreshError::Target
                    }
                })?;
        }
        AssetSnapshot::build(data).map_err(|_| SnapshotRefreshError::Validation)
    }

    pub(crate) fn current(&self) -> Result<Arc<AssetSnapshot>, SnapshotUseError> {
        self.current_at(OffsetDateTime::now_utc())
    }

    pub(crate) fn current_at(
        &self,
        now: OffsetDateTime,
    ) -> Result<Arc<AssetSnapshot>, SnapshotUseError> {
        let state = self
            .state
            .read()
            .map_err(|_| SnapshotUseError::Unavailable)?;
        let refreshed_at = state.refreshed_at.ok_or(SnapshotUseError::Unavailable)?;
        if is_stale(now, refreshed_at, self.max_staleness) {
            return Err(SnapshotUseError::Stale);
        }
        state.snapshot.clone().ok_or(SnapshotUseError::Unavailable)
    }

    /// Returns the active snapshot only when the requested tenant partition is
    /// present. Unknown tenants never fall back to default's partition.
    pub(crate) fn current_for_tenant(
        &self,
        tenant: &str,
    ) -> Result<Arc<AssetSnapshot>, SnapshotUseError> {
        self.current_for_tenant_at(tenant, OffsetDateTime::now_utc())
    }

    pub(crate) fn current_for_tenant_at(
        &self,
        tenant: &str,
        now: OffsetDateTime,
    ) -> Result<Arc<AssetSnapshot>, SnapshotUseError> {
        let snapshot = self.current_at(now)?;
        if snapshot.has_tenant(tenant) {
            Ok(snapshot)
        } else {
            Err(SnapshotUseError::Unavailable)
        }
    }

    pub(crate) fn status(&self) -> SnapshotStatusView {
        self.status_at(OffsetDateTime::now_utc())
    }

    pub(crate) fn status_at(&self, now: OffsetDateTime) -> SnapshotStatusView {
        let Ok(state) = self.state.read() else {
            return SnapshotStatusView {
                health: SnapshotHealth::Unavailable,
                revision: None,
                refreshed_at: None,
                max_staleness_seconds: self.max_staleness.as_secs(),
                last_failure: Some(SnapshotFailure::Validation),
            };
        };
        let health = match (state.snapshot.as_ref(), state.refreshed_at) {
            (None, _) => SnapshotHealth::Unavailable,
            (Some(_), Some(refreshed_at)) if is_stale(now, refreshed_at, self.max_staleness) => {
                SnapshotHealth::Stale
            }
            (Some(_), Some(_)) => SnapshotHealth::Ready,
            (Some(_), None) => SnapshotHealth::Unavailable,
        };
        SnapshotStatusView {
            health,
            revision: state.snapshot.as_ref().map(|snapshot| snapshot.revision()),
            refreshed_at: state.refreshed_at,
            max_staleness_seconds: self.max_staleness.as_secs(),
            last_failure: state.last_failure,
        }
    }

    pub(crate) fn is_ready(&self) -> bool {
        self.current().is_ok()
    }

    fn write_state(
        &self,
    ) -> Result<std::sync::RwLockWriteGuard<'_, SnapshotState>, SnapshotRefreshError> {
        self.state
            .write()
            .map_err(|_| SnapshotRefreshError::Validation)
    }
}

fn is_stale(now: OffsetDateTime, refreshed_at: OffsetDateTime, maximum: Duration) -> bool {
    let maximum = time::Duration::seconds(i64::try_from(maximum.as_secs()).unwrap_or(i64::MAX));
    now < refreshed_at || now - refreshed_at > maximum
}

pub(crate) struct LocalAssetChangeNotifier {
    sender: watch::Sender<()>,
}

impl LocalAssetChangeNotifier {
    pub(crate) fn new() -> (Self, watch::Receiver<()>) {
        let (sender, receiver) = watch::channel(());
        (Self { sender }, receiver)
    }
}

impl AssetChangeNotifier for LocalAssetChangeNotifier {
    fn notify(&self) -> Result<(), NotificationError> {
        self.sender.send(()).map_err(|_| NotificationError)
    }
}

pub(crate) async fn run_snapshot_worker(
    service: Arc<AssetSnapshotService>,
    mut notifications: watch::Receiver<()>,
    mut shutdown: watch::Receiver<bool>,
    refresh_interval: Duration,
) {
    let mut interval = tokio::time::interval(refresh_interval);
    interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    interval.tick().await;
    loop {
        tokio::select! {
            _ = interval.tick() => {
                if let Err(error) = service.refresh().await {
                    tracing::warn!(?error, "periodic asset snapshot reconciliation failed");
                }
            }
            changed = notifications.changed() => {
                if changed.is_err() {
                    break;
                }
                if let Err(error) = service.refresh().await {
                    tracing::warn!(?error, "notified asset snapshot refresh failed");
                }
            }
            changed = shutdown.changed() => {
                if changed.is_err() || *shutdown.borrow() {
                    break;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{
        Mutex,
        atomic::{AtomicBool, Ordering},
    };

    use async_trait::async_trait;
    use uuid::Uuid;

    use super::*;
    use crate::{
        application::asset::AssetApplicationError,
        domain::{
            asset::ModelDefinition,
            pricing::{Currency, ModelPricing},
            snapshot::{McpSnapshotData, SnapshotAsset, SnapshotData},
        },
    };

    struct FakeSnapshotStore {
        data: Mutex<SnapshotData>,
        fail: AtomicBool,
    }

    impl FakeSnapshotStore {
        fn replace(&self, data: SnapshotData) {
            *self.data.lock().expect("snapshot data") = data;
        }
    }

    #[async_trait]
    impl AssetSnapshotStore for FakeSnapshotStore {
        async fn load_snapshot(&self) -> Result<SnapshotData, AssetApplicationError> {
            if self.fail.load(Ordering::Acquire) {
                return Err(AssetApplicationError::StoreUnavailable);
            }
            Ok(self.data.lock().expect("snapshot data").clone())
        }
    }

    struct AllowTargets;

    #[async_trait]
    impl ChannelTargetValidator for AllowTargets {
        async fn validate(
            &self,
            _: &crate::domain::asset::ProviderBaseUrl,
        ) -> Result<(), ChannelTargetError> {
            Ok(())
        }
    }

    fn service(data: SnapshotData) -> (AssetSnapshotService, Arc<FakeSnapshotStore>) {
        let store = Arc::new(FakeSnapshotStore {
            data: Mutex::new(data),
            fail: AtomicBool::new(false),
        });
        (
            AssetSnapshotService::new(
                store.clone(),
                Arc::new(AllowTargets),
                Duration::from_secs(60),
            ),
            store,
        )
    }

    fn invalid_data(version: u64) -> SnapshotData {
        SnapshotData {
            tenants: Vec::new(),
            revision: version,
            assets: vec![SnapshotAsset {
                id: Uuid::new_v4(),
                tenant: "default".to_owned(),
                kind: AssetKind::Provider,
                name: "broken".to_owned(),
                disabled: false,
                definition: AssetDefinition::Model(ModelDefinition {
                    display_name: None,
                    max_context_tokens: 1000,
                    max_request_bytes: 1024,
                    pricing: ModelPricing {
                        currency: Currency::Cny,
                        input: 1_000_000,
                        output: 1_000_000,
                        cache_creation_input: 0,
                        cache_read_input: 0,
                    },
                }),
            }],
            mcp: McpSnapshotData::default(),
        }
    }

    #[tokio::test]
    async fn invalid_or_lost_refreshes_preserve_the_last_good_snapshot_until_stale() {
        let started = OffsetDateTime::from_unix_timestamp(1_800_000_000).expect("timestamp");
        let (service, store) = service(SnapshotData {
            tenants: Vec::new(),
            revision: 1,
            assets: Vec::new(),
            mcp: McpSnapshotData::default(),
        });
        service.refresh_at(started).await.expect("initial refresh");
        assert_eq!(service.current_at(started).expect("snapshot").revision(), 1);

        store.replace(invalid_data(2));
        assert_eq!(
            service
                .refresh_at(started + time::Duration::seconds(10))
                .await
                .err(),
            Some(SnapshotRefreshError::Validation)
        );
        assert_eq!(service.current_at(started).expect("retained").revision(), 1);
        assert_eq!(
            service.status_at(started).last_failure,
            Some(SnapshotFailure::Validation)
        );

        store.replace(SnapshotData {
            tenants: Vec::new(),
            revision: 2,
            assets: Vec::new(),
            mcp: McpSnapshotData::default(),
        });
        service
            .refresh_at(started + time::Duration::seconds(20))
            .await
            .expect("periodic reconciliation recovers without a notification");
        assert_eq!(
            service
                .current_at(started + time::Duration::seconds(20))
                .expect("new")
                .revision(),
            2
        );

        store.fail.store(true, Ordering::Release);
        assert_eq!(
            service
                .refresh_at(started + time::Duration::seconds(30))
                .await
                .err(),
            Some(SnapshotRefreshError::Load)
        );
        assert_eq!(
            service
                .current_at(started + time::Duration::seconds(30))
                .expect("warm")
                .revision(),
            2
        );
        assert_eq!(
            service
                .current_at(started + time::Duration::seconds(81))
                .err(),
            Some(SnapshotUseError::Stale)
        );
        assert_eq!(
            service
                .status_at(started + time::Duration::seconds(81))
                .health,
            SnapshotHealth::Stale
        );
    }

    #[tokio::test]
    async fn no_successful_load_means_no_available_snapshot() {
        let (service, _) = service(SnapshotData {
            tenants: Vec::new(),
            revision: 0,
            assets: Vec::new(),
            mcp: McpSnapshotData::default(),
        });
        assert_eq!(service.current().err(), Some(SnapshotUseError::Unavailable));
        assert_eq!(service.status().health, SnapshotHealth::Unavailable);
    }

    fn model_asset(id: Uuid, tenant: &str, name: &str) -> SnapshotAsset {
        SnapshotAsset {
            id,
            tenant: tenant.to_owned(),
            kind: AssetKind::Model,
            name: name.to_owned(),
            disabled: false,
            definition: AssetDefinition::Model(ModelDefinition {
                display_name: None,
                max_context_tokens: 32_000,
                max_request_bytes: 4096,
                pricing: ModelPricing {
                    currency: Currency::Cny,
                    input: 1_000_000,
                    output: 2_000_000,
                    cache_creation_input: 0,
                    cache_read_input: 0,
                },
            }),
        }
    }

    #[tokio::test]
    async fn current_for_tenant_partitions_by_slug_and_never_falls_back() {
        let started = OffsetDateTime::now_utc();
        let default_model_id = Uuid::from_u128(0x101);
        let tenant_b_model_id = Uuid::from_u128(0x202);
        let (service, store) = service(SnapshotData {
            tenants: vec!["tenant-empty".to_owned()],
            revision: 1,
            assets: vec![
                model_asset(default_model_id, "default", "chat-default"),
                model_asset(tenant_b_model_id, "tenant-b", "chat-default"),
            ],
            mcp: McpSnapshotData::default(),
        });

        assert_eq!(
            service.current_for_tenant("tenant-b").err(),
            Some(SnapshotUseError::Unavailable)
        );
        service.refresh_at(started).await.expect("initial refresh");

        let default_snapshot = service
            .current_for_tenant("default")
            .expect("default snapshot");
        assert!(Arc::ptr_eq(
            &default_snapshot,
            &service.current_at(started).expect("current")
        ));
        assert_eq!(
            default_snapshot
                .model_target_for_tenant("default", "chat-default")
                .map(|model| model.id),
            Some(default_model_id)
        );

        let tenant_b_snapshot = service
            .current_for_tenant_at("tenant-b", started)
            .expect("tenant-b snapshot");
        assert_eq!(
            tenant_b_snapshot
                .model_target_for_tenant("tenant-b", "chat-default")
                .map(|model| model.id),
            Some(tenant_b_model_id)
        );
        assert_eq!(
            service.current_for_tenant("unknown-tenant").err(),
            Some(SnapshotUseError::Unavailable)
        );
        assert_eq!(
            service.current_for_tenant("").err(),
            Some(SnapshotUseError::Unavailable)
        );
        assert!(service.is_ready());
        assert_eq!(service.status_at(started).health, SnapshotHealth::Ready);
        let empty_partition = service
            .current_for_tenant_at("tenant-empty", started)
            .expect("declared empty tenant has a materialized partition");
        assert!(empty_partition.has_tenant("tenant-empty"));
        assert!(
            empty_partition
                .model_target_for_tenant("tenant-empty", "chat-default")
                .is_none()
        );

        // A failed refresh keeps LKG for the tenant until the shared staleness limit.
        store.replace(invalid_data(2));
        assert_eq!(
            service
                .refresh_at(started + time::Duration::seconds(30))
                .await
                .err(),
            Some(SnapshotRefreshError::Validation)
        );
        assert!(
            service
                .current_for_tenant_at("tenant-b", started + time::Duration::seconds(30))
                .is_ok()
        );
        assert_eq!(
            service
                .current_for_tenant_at("tenant-b", started + time::Duration::seconds(61))
                .err(),
            Some(SnapshotUseError::Stale)
        );
        assert_eq!(
            service
                .current_for_tenant_at("default", started + time::Duration::seconds(61))
                .err(),
            Some(SnapshotUseError::Stale)
        );
    }
}
