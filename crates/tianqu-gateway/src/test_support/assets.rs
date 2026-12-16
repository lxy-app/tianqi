use std::{
    collections::{BTreeMap, BTreeSet},
    sync::{Arc, Mutex},
    time::Duration,
};

use async_trait::async_trait;
use time::OffsetDateTime;
use uuid::Uuid;

use crate::{
    application::asset::{
        AssetApplicationError, AssetChangeNotifier, AssetListQuery, AssetPage, AssetService,
        AssetSnapshotService, AssetSnapshotStore, AssetStatusFilter, AssetStore, AssetSummary,
        AssetWriteTransaction, AuditContext, CredentialResolver, DiscoverProviderModels,
        DiscoveredModel, DiscoveredModels, DiscoveryAudit, DiscoveryAuditStore, DiscoveryError,
        NotificationError, ProviderApiKey, ProviderConnection, ProviderModelDiscovery,
        ProviderTargetError, ProviderTargetValidator,
    },
    domain::{
        asset::{
            Asset, AssetDefinition, AssetKind, AssetVersion, DisablePlan, DraftPlan, InputModality,
            ProviderBaseUrl, PublishPlan, ReviewState,
        },
        snapshot::{SnapshotAsset, SnapshotData},
    },
    state::AppState,
};

#[derive(Clone, Default)]
struct MemoryAssetState {
    assets: BTreeMap<Uuid, Asset>,
    release_version: u64,
}

#[derive(Default)]
struct MemoryAssetStore {
    state: Arc<Mutex<MemoryAssetState>>,
}

struct MemoryAssetTransaction {
    shared: Arc<Mutex<MemoryAssetState>>,
    working: MemoryAssetState,
    kind: AssetKind,
    id: Uuid,
}

struct AcceptNotifier;

impl AssetChangeNotifier for AcceptNotifier {
    fn notify(&self, _: u64) -> Result<(), NotificationError> {
        Ok(())
    }
}

struct AcceptTargets;

#[async_trait]
impl ProviderTargetValidator for AcceptTargets {
    async fn validate(&self, _: &ProviderBaseUrl) -> Result<(), ProviderTargetError> {
        Ok(())
    }
}

struct TestCredentials;

#[async_trait]
impl CredentialResolver for TestCredentials {
    async fn resolve(
        &self,
        connection: &ProviderConnection,
    ) -> Result<ProviderApiKey, DiscoveryError> {
        assert!(!connection.provider_name.is_empty());
        Ok(ProviderApiKey::new("test-only-key".to_owned()))
    }
}

struct TestModelDiscovery;

#[async_trait]
impl ProviderModelDiscovery for TestModelDiscovery {
    async fn discover(
        &self,
        connection: &ProviderConnection,
        _: &ProviderApiKey,
    ) -> Result<DiscoveredModels, DiscoveryError> {
        assert!(!connection.credential_ref.is_empty());
        Ok(DiscoveredModels {
            items: vec![DiscoveredModel {
                upstream_model: "deepseek-flash".to_owned(),
                display_name: Some("DeepSeek Flash".to_owned()),
                max_context_tokens: Some(64_000),
                max_output_tokens: Some(8_000),
                input_modalities: BTreeSet::from([InputModality::Text]),
                reasoning_levels: Vec::new(),
            }],
            truncated: false,
        })
    }
}

struct TestDiscoveryAudit;

#[async_trait]
impl DiscoveryAuditStore for TestDiscoveryAudit {
    async fn record(&self, _: DiscoveryAudit) -> Result<(), DiscoveryError> {
        Ok(())
    }
}

/// Creates an authenticated state with an independent transactional asset fake.
#[doc(hidden)]
pub async fn authenticated_asset_state(roles: &[&str]) -> (AppState, String) {
    let (state, token) = super::authenticated_state(roles);
    let store = Arc::new(MemoryAssetStore::default());
    let snapshot = Arc::new(AssetSnapshotService::new(
        store.clone(),
        Arc::new(AcceptTargets),
        Duration::from_secs(120),
    ));
    snapshot.refresh().await.expect("empty test snapshot");
    let discovery = DiscoverProviderModels::new(
        store.clone(),
        Arc::new(TestCredentials),
        Arc::new(TestModelDiscovery),
        Arc::new(AcceptTargets),
        Arc::new(TestDiscoveryAudit),
    );
    let assets = AssetService::new(store, Arc::new(AcceptNotifier), Arc::new(AcceptTargets));
    (
        state
            .with_asset_services(assets, snapshot)
            .with_model_discovery(discovery),
        token,
    )
}

#[doc(hidden)]
pub async fn refresh_asset_snapshot(state: &AppState) {
    state
        .asset_snapshot()
        .expect("asset snapshot service")
        .refresh()
        .await
        .expect("valid test snapshot");
}

#[doc(hidden)]
pub fn snapshot_provider(state: &AppState, logical_model: &str) -> Option<(Uuid, u64)> {
    let snapshot = state.asset_snapshot().ok()?.current().ok()?;
    snapshot
        .select_route(logical_model, 0)
        .ok()
        .map(|selection| (selection.provider_id, snapshot.release_version()))
}

fn memory_error() -> AssetApplicationError {
    AssetApplicationError::StoreUnavailable
}

fn page_usize(value: u64) -> Result<usize, AssetApplicationError> {
    usize::try_from(value).map_err(|_| AssetApplicationError::InvalidQuery)
}

#[async_trait]
impl AssetStore for MemoryAssetStore {
    async fn list_assets(
        &self,
        kind: AssetKind,
        query: AssetListQuery,
    ) -> Result<AssetPage, AssetApplicationError> {
        let state = self.state.lock().map_err(|_| memory_error())?;
        let mut items = state
            .assets
            .values()
            .filter(|asset| asset.kind == kind)
            .filter(|asset| {
                query.query.as_ref().is_none_or(|search| {
                    asset
                        .name
                        .to_ascii_lowercase()
                        .contains(&search.to_ascii_lowercase())
                })
            })
            .filter(|asset| {
                let open = asset.open_version();
                query.status.is_none_or(|status| match status {
                    AssetStatusFilter::Disabled => asset.disabled_at.is_some(),
                    AssetStatusFilter::Draft => {
                        asset.disabled_at.is_none()
                            && open.is_some_and(|open| open.state == ReviewState::Draft)
                    }
                    AssetStatusFilter::Published => {
                        asset.disabled_at.is_none()
                            && asset.current_version.is_some()
                            && open.is_none()
                    }
                })
            })
            .map(|asset| AssetSummary {
                id: asset.id,
                kind: asset.kind,
                name: asset.name.clone(),
                display_name: asset
                    .open_version()
                    .or_else(|| asset.current_version())
                    .and_then(|version| match &version.definition {
                        AssetDefinition::Provider(provider) => provider.display_name.clone(),
                        _ => None,
                    }),
                disabled_at: asset.disabled_at,
                current_version: asset.current_version,
                open_version: asset.open_version().map(|version| version.version),
                open_state: asset.open_version().map(|version| version.state),
                created_at: asset.created_at,
                updated_at: asset.updated_at,
            })
            .collect::<Vec<_>>();
        items.sort_by(|left, right| {
            right
                .updated_at
                .cmp(&left.updated_at)
                .then_with(|| right.id.cmp(&left.id))
        });
        let total = items.len();
        let page = page_usize(query.page)?;
        let page_size = page_usize(query.page_size)?;
        let offset = (page - 1)
            .checked_mul(page_size)
            .ok_or(AssetApplicationError::InvalidQuery)?;
        let items = items
            .into_iter()
            .skip(offset)
            .take(page_size)
            .collect::<Vec<_>>();
        Ok(AssetPage {
            items,
            page: query.page,
            page_size: query.page_size,
            total: u64::try_from(total).map_err(|_| memory_error())?,
        })
    }

    async fn asset_detail(
        &self,
        kind: AssetKind,
        id: Uuid,
    ) -> Result<Option<Asset>, AssetApplicationError> {
        Ok(self
            .state
            .lock()
            .map_err(|_| memory_error())?
            .assets
            .get(&id)
            .filter(|asset| asset.kind == kind)
            .cloned())
    }

    async fn begin_asset_create(
        &self,
        kind: AssetKind,
    ) -> Result<Box<dyn AssetWriteTransaction>, AssetApplicationError> {
        let working = self.state.lock().map_err(|_| memory_error())?.clone();
        Ok(Box::new(MemoryAssetTransaction {
            shared: self.state.clone(),
            working,
            kind,
            id: Uuid::nil(),
        }))
    }

    async fn begin_asset_write(
        &self,
        kind: AssetKind,
        id: Uuid,
    ) -> Result<Box<dyn AssetWriteTransaction>, AssetApplicationError> {
        let working = self.state.lock().map_err(|_| memory_error())?.clone();
        Ok(Box::new(MemoryAssetTransaction {
            shared: self.state.clone(),
            working,
            kind,
            id,
        }))
    }
}

impl MemoryAssetTransaction {
    fn asset_mut(&mut self) -> Result<&mut Asset, AssetApplicationError> {
        self.working
            .assets
            .get_mut(&self.id)
            .filter(|asset| asset.kind == self.kind)
            .ok_or(AssetApplicationError::NotFound)
    }

    fn current_asset(&self) -> Result<Asset, AssetApplicationError> {
        self.working
            .assets
            .get(&self.id)
            .filter(|asset| asset.kind == self.kind)
            .cloned()
            .ok_or(AssetApplicationError::NotFound)
    }

    fn advance_release(&mut self) -> u64 {
        self.working.release_version = self.working.release_version.saturating_add(1);
        self.working.release_version
    }
}

#[async_trait]
impl AssetWriteTransaction for MemoryAssetTransaction {
    async fn create_draft(
        &mut self,
        _: AuditContext,
        name: String,
        definition: AssetDefinition,
    ) -> Result<Asset, AssetApplicationError> {
        if !self.id.is_nil() {
            return Err(memory_error());
        }
        if self
            .working
            .assets
            .values()
            .any(|asset| asset.kind == self.kind && asset.name == name)
        {
            return Err(AssetApplicationError::NameConflict);
        }
        let (asset, _) = Asset::create(
            Uuid::new_v4(),
            "default".to_owned(),
            self.kind,
            name,
            definition,
            OffsetDateTime::now_utc(),
        )?;
        self.id = asset.id;
        self.working.assets.insert(asset.id, asset.clone());
        Ok(asset)
    }

    async fn lock_release(&mut self) -> Result<(), AssetApplicationError> {
        Ok(())
    }

    async fn asset(&mut self) -> Result<Option<Asset>, AssetApplicationError> {
        Ok(self
            .working
            .assets
            .get(&self.id)
            .filter(|asset| asset.kind == self.kind)
            .cloned())
    }

    async fn apply_draft(
        &mut self,
        _: AuditContext,
        plan: DraftPlan,
    ) -> Result<Asset, AssetApplicationError> {
        let now = OffsetDateTime::now_utc();
        let asset = self.asset_mut()?;
        if plan.new_version {
            let version = AssetVersion::new_draft(plan.version, plan.definition)?;
            asset.versions.insert(plan.version, version);
        } else {
            let draft = asset
                .versions
                .get_mut(&plan.version)
                .filter(|version| version.state == ReviewState::Draft)
                .ok_or(AssetApplicationError::VersionConflict)?;
            draft.definition = plan.definition;
            draft.reviewed_by = None;
            draft.reviewed_at = None;
        }
        asset.updated_at = now;
        self.current_asset()
    }

    async fn publication_asset(
        &mut self,
        kind: AssetKind,
        id: Uuid,
    ) -> Result<Option<Asset>, AssetApplicationError> {
        Ok(self
            .working
            .assets
            .get(&id)
            .filter(|asset| asset.kind == kind)
            .cloned())
    }

    async fn another_enabled_route_exists(
        &mut self,
        model_id: Uuid,
        excluded_route_id: Uuid,
    ) -> Result<bool, AssetApplicationError> {
        Ok(self.working.assets.values().any(|asset| {
            asset.kind == AssetKind::Route
                && asset.id != excluded_route_id
                && asset.disabled_at.is_none()
                && matches!(
                    asset.current_definition(),
                    Some(AssetDefinition::Route(route)) if route.model_id == model_id
                )
        }))
    }

    async fn provider_models_in_use(
        &mut self,
        provider_id: Uuid,
    ) -> Result<Vec<Uuid>, AssetApplicationError> {
        let mut models = Vec::new();
        for asset in self.working.assets.values() {
            if asset.kind != AssetKind::Route
                || asset.disabled_at.is_some()
                || asset.current_version.is_none()
            {
                continue;
            }
            if let Some(AssetDefinition::Route(route)) = asset.current_definition() {
                models.extend(route.candidates.iter().filter_map(|candidate| {
                    (candidate.provider_id == provider_id)
                        .then_some(candidate.provider_model_id)
                        .flatten()
                }));
            }
        }
        models.sort_unstable();
        models.dedup();
        Ok(models)
    }

    async fn apply_publish(
        &mut self,
        _: AuditContext,
        plan: PublishPlan,
    ) -> Result<(Asset, u64), AssetApplicationError> {
        {
            let asset = self.asset_mut()?;
            let version = asset
                .versions
                .get_mut(&plan.version)
                .filter(|version| version.state == ReviewState::Draft)
                .ok_or(AssetApplicationError::VersionConflict)?;
            version.state = ReviewState::Published;
            version.published_by = Some(plan.published_by);
            version.published_at = Some(plan.published_at);
            asset.current_version = Some(plan.version);
            asset.disabled_at = None;
            asset.updated_at = plan.published_at;
        }
        let release = self.advance_release();
        Ok((self.current_asset()?, release))
    }

    async fn apply_disable(
        &mut self,
        _: AuditContext,
        plan: DisablePlan,
    ) -> Result<(Asset, u64), AssetApplicationError> {
        self.asset_mut()?.disabled_at = Some(plan.disabled_at);
        let release = self.advance_release();
        Ok((self.current_asset()?, release))
    }

    async fn commit(self: Box<Self>) -> Result<(), AssetApplicationError> {
        let mut shared = self.shared.lock().map_err(|_| memory_error())?;
        *shared = self.working;
        Ok(())
    }
}

#[async_trait]
impl AssetSnapshotStore for MemoryAssetStore {
    async fn load_snapshot(&self) -> Result<SnapshotData, AssetApplicationError> {
        let state = self.state.lock().map_err(|_| memory_error())?;
        let mut assets = Vec::new();
        for asset in state.assets.values() {
            let Some(current) = asset.current_version() else {
                continue;
            };
            if current.state != ReviewState::Published {
                return Err(memory_error());
            }
            assets.push(SnapshotAsset {
                id: asset.id,
                tenant: asset.tenant.clone(),
                kind: asset.kind,
                name: asset.name.clone(),
                version: current.version,
                disabled: asset.disabled_at.is_some(),
                definition: current.definition.clone(),
            });
        }
        Ok(SnapshotData {
            release_version: state.release_version,
            assets,
        })
    }
}
