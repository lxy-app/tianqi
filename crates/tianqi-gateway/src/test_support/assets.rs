use std::{
    collections::{BTreeMap, BTreeSet},
    sync::{Arc, Mutex},
    time::Duration,
};

use async_trait::async_trait;
use time::OffsetDateTime;
use uuid::Uuid;

use crate::{
    adapter::outbound::credential::DatabaseCredentialResolver,
    application::asset::{
        AssetApplicationError, AssetChangeNotifier, AssetListQuery, AssetPage, AssetService,
        AssetSnapshotService, AssetSnapshotStore, AssetStatusFilter, AssetStore, AssetSummary,
        AssetWriteTransaction, AuditContext, ChannelApiKey, ChannelConnection,
        ChannelCredentialCipher, ChannelModelDiscovery, ChannelTargetError, ChannelTargetValidator,
        CredentialCipherError, DiscoverChannelModels, DiscoveredModel, DiscoveredModels,
        DiscoveryAudit, DiscoveryAuditStore, DiscoveryError, EncryptedChannelCredential,
        NotificationError, StoredChannelCredential,
    },
    domain::{
        asset::{
            Asset, AssetDefinition, AssetKind, DisablePlan, InputModality, ProviderBaseUrl,
            UpdatePlan,
        },
        snapshot::{McpSnapshotData, SnapshotAsset, SnapshotData},
    },
    state::AppState,
};

#[derive(Clone, Default)]
struct MemoryAssetState {
    assets: BTreeMap<Uuid, Asset>,
    groups: BTreeMap<Uuid, String>,
    credentials: BTreeMap<(Uuid, Uuid), StoredChannelCredential>,
    revision: u64,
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
    fn notify(&self) -> Result<(), NotificationError> {
        Ok(())
    }
}

struct AcceptTargets;

#[async_trait]
impl ChannelTargetValidator for AcceptTargets {
    async fn validate(&self, _: &ProviderBaseUrl) -> Result<(), ChannelTargetError> {
        Ok(())
    }
}

struct TestModelDiscovery;

struct TestCipher;

impl ChannelCredentialCipher for TestCipher {
    fn seal(
        &self,
        _: &str,
        _: &str,
        origin: &str,
        api_key: &str,
    ) -> Result<EncryptedChannelCredential, CredentialCipherError> {
        Ok(EncryptedChannelCredential::new(
            api_key.as_bytes().to_vec(),
            vec![0; 12],
            origin.to_owned(),
        ))
    }

    fn open(
        &self,
        _: &str,
        _: Option<&str>,
        _: &str,
        credential: &EncryptedChannelCredential,
    ) -> Result<String, CredentialCipherError> {
        Ok(String::from_utf8_lossy(credential.ciphertext()).into_owned())
    }
}

#[async_trait]
impl ChannelModelDiscovery for TestModelDiscovery {
    async fn discover(
        &self,
        connection: &ChannelConnection,
        _: &ChannelApiKey,
    ) -> Result<DiscoveredModels, DiscoveryError> {
        assert!(!connection.channel_name.is_empty());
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
    store
        .state
        .lock()
        .expect("memory asset groups")
        .groups
        .extend([
            (super::MCP_TEST_GROUP_ID, "mcp-test".to_owned()),
            (super::ROUTE_TEST_GROUP_ID, "route-test".to_owned()),
        ]);
    let snapshot = Arc::new(AssetSnapshotService::new(
        store.clone(),
        Arc::new(AcceptTargets),
        Duration::from_secs(120),
    ));
    snapshot.refresh().await.expect("empty test snapshot");
    let cipher: Arc<dyn ChannelCredentialCipher> = Arc::new(TestCipher);
    let discovery = DiscoverChannelModels::new(
        store.clone(),
        Arc::new(DatabaseCredentialResolver::new(
            store.clone(),
            cipher.clone(),
        )),
        Arc::new(TestModelDiscovery),
        Arc::new(AcceptTargets),
        Arc::new(TestDiscoveryAudit),
    );
    let assets = AssetService::new(
        store,
        Arc::new(AcceptNotifier),
        Arc::new(AcceptTargets),
        cipher,
    );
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
        .map(|selection| (selection.provider_id, snapshot.revision()))
}

fn memory_error() -> AssetApplicationError {
    AssetApplicationError::StoreUnavailable
}

fn page_usize(value: u64) -> Result<usize, AssetApplicationError> {
    usize::try_from(value).map_err(|_| AssetApplicationError::InvalidQuery)
}

#[async_trait]
impl AssetStore for MemoryAssetStore {
    async fn route_group_name(
        &self,
        group_id: Uuid,
    ) -> Result<Option<String>, AssetApplicationError> {
        Ok(self
            .state
            .lock()
            .map_err(|_| memory_error())?
            .groups
            .get(&group_id)
            .cloned())
    }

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
                query.status.is_none_or(|status| match status {
                    AssetStatusFilter::Disabled => asset.disabled_at.is_some(),
                    AssetStatusFilter::Enabled => asset.disabled_at.is_none(),
                })
            })
            .filter(|asset| {
                query.model_id.is_none_or(|model_id| {
                    matches!(&asset.definition, AssetDefinition::Route(route) if route.model_id == model_id)
                })
            })
            .filter(|asset| {
                query.group_id.is_none_or(|group_id| {
                    matches!(&asset.definition, AssetDefinition::Route(route) if route.group_id == Some(group_id))
                })
            })
            .map(|asset| AssetSummary {
                id: asset.id,
                kind: asset.kind,
                name: asset.name.clone(),
                display_name: match &asset.definition {
                    AssetDefinition::Model(model) => model.display_name.clone(),
                    AssetDefinition::Provider(provider) => provider.display_name.clone(),
                    AssetDefinition::Channel(channel) => channel.account_label.clone(),
                    _ => None,
                },
                model_id: match &asset.definition {
                    AssetDefinition::Route(route) => Some(route.model_id),
                    _ => None,
                },
                group_id: match &asset.definition {
                    AssetDefinition::Route(route) => route.group_id,
                    _ => None,
                },
                route_group_name: match &asset.definition {
                    AssetDefinition::Route(route) => route
                        .group_id
                        .and_then(|group_id| state.groups.get(&group_id).cloned()),
                    _ => None,
                },
                route_priority: match &asset.definition {
                    AssetDefinition::Route(route) => route.priority,
                    _ => None,
                },
                disabled_at: asset.disabled_at,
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

    async fn channel_credentials(
        &self,
        channel_id: Uuid,
    ) -> Result<Vec<StoredChannelCredential>, AssetApplicationError> {
        let state = self.state.lock().map_err(|_| memory_error())?;
        let mut credentials = state
            .credentials
            .values()
            .filter(|credential| credential.channel_id == channel_id)
            .cloned()
            .collect::<Vec<_>>();
        credentials.sort_by(|left, right| {
            left.created_at
                .cmp(&right.created_at)
                .then_with(|| left.id.cmp(&right.id))
        });
        Ok(credentials)
    }

    async fn channel_credential(
        &self,
        channel_id: Uuid,
        credential_id: Uuid,
    ) -> Result<Option<StoredChannelCredential>, AssetApplicationError> {
        Ok(self
            .state
            .lock()
            .map_err(|_| memory_error())?
            .credentials
            .get(&(channel_id, credential_id))
            .cloned())
    }
}

impl MemoryAssetTransaction {
    fn asset_mut(
        &mut self,
        asset_id: Uuid,
        kind: AssetKind,
    ) -> Result<&mut Asset, AssetApplicationError> {
        self.working
            .assets
            .get_mut(&asset_id)
            .filter(|asset| asset.kind == kind)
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

    fn advance_change(&mut self) {
        self.working.revision = self.working.revision.saturating_add(1);
    }

    fn require_channel(&self, channel_id: Uuid) -> Result<(), AssetApplicationError> {
        if self.kind == AssetKind::Channel && self.id == channel_id {
            Ok(())
        } else {
            Err(memory_error())
        }
    }
}

#[async_trait]
impl AssetWriteTransaction for MemoryAssetTransaction {
    async fn lock_change(&mut self) -> Result<(), AssetApplicationError> {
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

    async fn create_asset(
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
        let asset = Asset::create(
            Uuid::new_v4(),
            "default".to_owned(),
            self.kind,
            name,
            definition,
            OffsetDateTime::now_utc(),
        )?;
        self.id = asset.id;
        self.working.assets.insert(asset.id, asset.clone());
        self.advance_change();
        Ok(asset)
    }

    async fn apply_update(
        &mut self,
        asset_id: Uuid,
        _: AuditContext,
        plan: UpdatePlan,
    ) -> Result<Asset, AssetApplicationError> {
        let now = OffsetDateTime::now_utc();
        let kind = plan.definition.kind();
        if let Some(name) = &plan.name
            && self
                .working
                .assets
                .values()
                .any(|asset| asset.id != asset_id && asset.kind == kind && asset.name == *name)
        {
            return Err(AssetApplicationError::NameConflict);
        }
        let asset = self.asset_mut(asset_id, kind)?;
        asset.update(plan.name, plan.definition, now)?;
        self.advance_change();
        self.working
            .assets
            .get(&asset_id)
            .filter(|asset| asset.kind == kind)
            .cloned()
            .ok_or(AssetApplicationError::NotFound)
    }

    async fn asset_by_id(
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
        group_id: Option<Uuid>,
        excluded_route_id: Uuid,
    ) -> Result<bool, AssetApplicationError> {
        Ok(self.working.assets.values().any(|asset| {
            asset.kind == AssetKind::Route
                && asset.id != excluded_route_id
                && asset.disabled_at.is_none()
                && matches!(
                    &asset.definition,
                    AssetDefinition::Route(route) if route.model_id == model_id && route.group_id == group_id
                )
        }))
    }

    async fn another_enabled_route_priority_exists(
        &mut self,
        model_id: Uuid,
        priority: u32,
        excluded_route_id: Uuid,
    ) -> Result<bool, AssetApplicationError> {
        Ok(self.working.assets.values().any(|asset| {
            asset.kind == AssetKind::Route
                && asset.id != excluded_route_id
                && asset.disabled_at.is_none()
                && matches!(
                    &asset.definition,
                    AssetDefinition::Route(route) if route.model_id == model_id && route.priority == Some(priority)
                )
        }))
    }

    async fn user_group_exists(&mut self, group_id: Uuid) -> Result<bool, AssetApplicationError> {
        Ok(self.working.groups.contains_key(&group_id))
    }

    async fn provider_models_in_use(
        &mut self,
        provider_id: Uuid,
    ) -> Result<Vec<Uuid>, AssetApplicationError> {
        let mut models = Vec::new();
        for asset in self.working.assets.values() {
            if asset.kind != AssetKind::Channel {
                continue;
            }
            if let AssetDefinition::Channel(channel) = &asset.definition
                && channel.provider_id == provider_id
            {
                models.extend(channel.models.iter().map(|model| model.provider_model_id));
            }
        }
        models.sort_unstable();
        models.dedup();
        Ok(models)
    }

    async fn channel_models_in_use(
        &mut self,
        channel_id: Uuid,
    ) -> Result<Vec<Uuid>, AssetApplicationError> {
        let mut models = Vec::new();
        for asset in self.working.assets.values() {
            if asset.kind != AssetKind::Route || asset.disabled_at.is_some() {
                continue;
            }
            if let AssetDefinition::Route(route) = &asset.definition {
                models.extend(route.candidates.iter().filter_map(|candidate| {
                    (candidate.channel_id == channel_id)
                        .then_some(candidate.channel_model_id)
                        .flatten()
                }));
            }
        }
        models.sort_unstable();
        models.dedup();
        Ok(models)
    }

    async fn channel_has_enabled_credentials(
        &mut self,
        channel_id: Uuid,
    ) -> Result<bool, AssetApplicationError> {
        Ok(self
            .working
            .credentials
            .values()
            .any(|credential| credential.channel_id == channel_id && credential.enabled()))
    }

    async fn provider_has_enabled_credentials(
        &mut self,
        provider_id: Uuid,
    ) -> Result<bool, AssetApplicationError> {
        Ok(self.working.credentials.values().any(|credential| {
            credential.enabled()
                && self.working.assets.values().any(|asset| {
                    asset.id == credential.channel_id
                        && matches!(&asset.definition, AssetDefinition::Channel(channel) if channel.provider_id == provider_id)
                })
        }))
    }

    async fn channel_credential(
        &mut self,
        channel_id: Uuid,
        credential_id: Uuid,
    ) -> Result<Option<StoredChannelCredential>, AssetApplicationError> {
        Ok(self
            .working
            .credentials
            .get(&(channel_id, credential_id))
            .cloned())
    }

    async fn insert_channel_credential(
        &mut self,
        _: AuditContext,
        channel_id: Uuid,
        label: String,
        credential: EncryptedChannelCredential,
    ) -> Result<StoredChannelCredential, AssetApplicationError> {
        self.require_channel(channel_id)?;
        if self
            .working
            .credentials
            .values()
            .any(|credential| credential.channel_id == channel_id && credential.label == label)
        {
            return Err(AssetApplicationError::CredentialLabelConflict);
        }
        let now = OffsetDateTime::now_utc();
        let stored = StoredChannelCredential {
            id: Uuid::new_v4(),
            channel_id,
            label,
            disabled_at: None,
            aad_version: crate::application::asset::CHANNEL_LABEL_AAD_VERSION,
            credential,
            created_at: now,
            updated_at: now,
        };
        self.working
            .credentials
            .insert((channel_id, stored.id), stored.clone());
        self.advance_change();
        Ok(stored)
    }

    async fn rotate_channel_credential(
        &mut self,
        _: AuditContext,
        channel_id: Uuid,
        credential_id: Uuid,
        label: String,
        credential: EncryptedChannelCredential,
    ) -> Result<StoredChannelCredential, AssetApplicationError> {
        self.require_channel(channel_id)?;
        let stored = self
            .working
            .credentials
            .get_mut(&(channel_id, credential_id))
            .ok_or(AssetApplicationError::NotFound)?;
        if stored.label != label {
            return Err(AssetApplicationError::Conflict);
        }
        stored.credential = credential;
        stored.aad_version = crate::application::asset::CHANNEL_LABEL_AAD_VERSION;
        stored.updated_at = OffsetDateTime::now_utc();
        let stored = stored.clone();
        self.advance_change();
        Ok(stored)
    }

    async fn disable_channel_credential(
        &mut self,
        _: AuditContext,
        channel_id: Uuid,
        credential_id: Uuid,
    ) -> Result<StoredChannelCredential, AssetApplicationError> {
        self.require_channel(channel_id)?;
        let stored = self
            .working
            .credentials
            .get_mut(&(channel_id, credential_id))
            .ok_or(AssetApplicationError::NotFound)?;
        let now = OffsetDateTime::now_utc();
        stored.disabled_at = Some(now);
        stored.updated_at = now;
        let stored = stored.clone();
        self.advance_change();
        Ok(stored)
    }

    async fn apply_disable(
        &mut self,
        _: AuditContext,
        plan: DisablePlan,
    ) -> Result<Asset, AssetApplicationError> {
        let asset = self.asset_mut(self.id, self.kind)?;
        asset.disabled_at = Some(plan.disabled_at);
        asset.updated_at = plan.disabled_at;
        self.advance_change();
        self.current_asset()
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
        let assets = state
            .assets
            .values()
            .map(|asset| SnapshotAsset {
                id: asset.id,
                tenant: asset.tenant.clone(),
                kind: asset.kind,
                name: asset.name.clone(),
                disabled: asset.disabled_at.is_some(),
                definition: asset.definition.clone(),
            })
            .collect();
        Ok(SnapshotData {
            revision: state.revision,
            assets,
            mcp: McpSnapshotData::default(),
        })
    }
}
