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

const DEFAULT_ASSET_TENANT_ID: Uuid = Uuid::from_u128(1);

#[derive(Clone)]
struct MemoryTenant {
    slug: String,
    active: bool,
}

#[derive(Clone)]
struct MemoryGroup {
    tenant_id: Uuid,
    name: String,
}

#[derive(Clone)]
struct MemoryAssetState {
    tenants: BTreeMap<Uuid, MemoryTenant>,
    assets: BTreeMap<Uuid, Asset>,
    groups: BTreeMap<Uuid, MemoryGroup>,
    credentials: BTreeMap<(Uuid, Uuid), StoredChannelCredential>,
    revision: u64,
}

impl Default for MemoryAssetState {
    fn default() -> Self {
        Self {
            tenants: BTreeMap::from([(
                DEFAULT_ASSET_TENANT_ID,
                MemoryTenant {
                    slug: "default".to_owned(),
                    active: true,
                },
            )]),
            assets: BTreeMap::new(),
            groups: BTreeMap::new(),
            credentials: BTreeMap::new(),
            revision: 0,
        }
    }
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
    authenticated_asset_state_with_tenants(roles, &[], &[]).await
}

fn seed_memory_store(
    tenants: &[(Uuid, &str, bool)],
    groups: &[(Uuid, Uuid, &str)],
) -> Arc<MemoryAssetStore> {
    let store = Arc::new(MemoryAssetStore::default());
    {
        let mut memory = store.state.lock().expect("memory asset groups");
        memory.groups.extend([
            (
                super::MCP_TEST_GROUP_ID,
                MemoryGroup {
                    tenant_id: DEFAULT_ASSET_TENANT_ID,
                    name: "mcp-test".to_owned(),
                },
            ),
            (
                super::ROUTE_TEST_GROUP_ID,
                MemoryGroup {
                    tenant_id: DEFAULT_ASSET_TENANT_ID,
                    name: "route-test".to_owned(),
                },
            ),
        ]);
        for (tenant_id, slug, active) in tenants {
            memory.tenants.insert(
                *tenant_id,
                MemoryTenant {
                    slug: (*slug).to_owned(),
                    active: *active,
                },
            );
        }
        for (group_id, tenant_id, name) in groups {
            memory.groups.insert(
                *group_id,
                MemoryGroup {
                    tenant_id: *tenant_id,
                    name: (*name).to_owned(),
                },
            );
        }
    }
    store
}

/// Creates an asset test state pre-populated with extra tenants and groups.
/// Each tenant tuple is `(tenant_id, slug, active)` and each group tuple is
/// `(group_id, tenant_id, name)`. The `default` tenant and standard test groups
/// are always seeded first and can be overridden by explicit tuples.
#[doc(hidden)]
pub async fn authenticated_asset_state_with_tenants(
    roles: &[&str],
    tenants: &[(Uuid, &str, bool)],
    groups: &[(Uuid, Uuid, &str)],
) -> (AppState, String) {
    let (state, token) = super::authenticated_state(roles);
    let store = seed_memory_store(tenants, groups);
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
            .map(|group| group.name.clone()))
    }

    async fn list_assets(
        &self,
        kind: AssetKind,
        query: AssetListQuery,
    ) -> Result<AssetPage, AssetApplicationError> {
        let state = self.state.lock().map_err(|_| memory_error())?;
        let tenant_slug = match query.tenant_id {
            Some(tenant_id) => state
                .tenants
                .get(&tenant_id)
                .map(|tenant| tenant.slug.clone()),
            None => state
                .tenants
                .values()
                .find(|tenant| tenant.slug == "default")
                .map(|tenant| tenant.slug.clone()),
        };
        let mut items = state
            .assets
            .values()
            .filter(|asset| asset.kind == kind)
            .filter(|asset| {
                tenant_slug
                    .as_ref()
                    .is_some_and(|slug| asset.tenant == *slug)
            })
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
                tenant: asset.tenant.clone(),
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
                        .and_then(|group_id| {
                            state.groups.get(&group_id).map(|group| group.name.clone())
                        }),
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
        tenant_id: Option<Uuid>,
        name: String,
        definition: AssetDefinition,
    ) -> Result<Asset, AssetApplicationError> {
        if !self.id.is_nil() {
            return Err(memory_error());
        }
        let tenant = match tenant_id {
            Some(tenant_id) => self.working.tenants.get(&tenant_id),
            None => self
                .working
                .tenants
                .values()
                .find(|tenant| tenant.slug == "default"),
        };
        let Some(tenant) = tenant.filter(|tenant| tenant.active) else {
            return Err(AssetApplicationError::NotFound);
        };
        let tenant_slug = tenant.slug.clone();
        if self.working.assets.values().any(|asset| {
            asset.kind == self.kind && asset.tenant == tenant_slug && asset.name == name
        }) {
            return Err(AssetApplicationError::NameConflict);
        }
        let asset = Asset::create(
            Uuid::new_v4(),
            tenant_slug,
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
        let tenant = self
            .working
            .assets
            .get(&asset_id)
            .map(|asset| asset.tenant.clone())
            .ok_or(AssetApplicationError::NotFound)?;
        if let Some(name) = &plan.name
            && self.working.assets.values().any(|asset| {
                asset.id != asset_id
                    && asset.kind == kind
                    && asset.tenant == tenant
                    && asset.name == *name
            })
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

    async fn user_group_exists(
        &mut self,
        group_id: Uuid,
        tenant: &str,
    ) -> Result<bool, AssetApplicationError> {
        Ok(self.working.groups.get(&group_id).is_some_and(|group| {
            self.working
                .tenants
                .get(&group.tenant_id)
                .is_some_and(|owner| owner.slug == tenant)
        }))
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
        let mut tenants = state
            .tenants
            .values()
            .map(|tenant| tenant.slug.clone())
            .collect::<Vec<_>>();
        tenants.sort_unstable();
        Ok(SnapshotData {
            revision: state.revision,
            tenants,
            assets,
            mcp: McpSnapshotData::default(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::application::asset::RouteScopeUpdate;
    use crate::domain::{
        asset::{
            AssetError, ChannelDefinition, ChannelModelDefinition, ModelDefinition,
            ProviderDefinition, ProviderModelDefinition, ProviderProtocol, RouteCandidate,
            RouteDefinition,
        },
        identity::{ManagementRole, Principal},
        pricing::{Currency, ModelPricing},
    };
    use std::collections::BTreeSet;

    const TENANT_A: Uuid = Uuid::from_u128(0xA100);
    const TENANT_B: Uuid = Uuid::from_u128(0xB100);
    const TENANT_DISABLED: Uuid = Uuid::from_u128(0xD100);
    const GROUP_A: Uuid = Uuid::from_u128(0xA200);
    const GROUP_B: Uuid = Uuid::from_u128(0xB200);

    fn model_definition() -> AssetDefinition {
        AssetDefinition::Model(ModelDefinition {
            display_name: Some("Model".to_owned()),
            max_context_tokens: 32_000,
            max_request_bytes: 1_048_576,
            pricing: ModelPricing {
                currency: Currency::Cny,
                input: 1_000_000,
                output: 2_000_000,
                cache_creation_input: 0,
                cache_read_input: 0,
            },
        })
    }

    fn provider_definition() -> (AssetDefinition, Uuid) {
        let provider_model_id = Uuid::new_v4();
        (
            AssetDefinition::Provider(ProviderDefinition {
                display_name: None,
                protocol: ProviderProtocol::AnthropicMessages,
                base_url: ProviderBaseUrl::parse("https://provider.example.com")
                    .expect("valid base url"),
                models: vec![ProviderModelDefinition {
                    provider_model_id,
                    upstream_model: "upstream-model".to_owned(),
                    display_name: None,
                    max_context_tokens: 32_000,
                    max_output_tokens: 8_000,
                    input_modalities: BTreeSet::from([InputModality::Text]),
                    reasoning: None,
                    position: 0,
                }],
            }),
            provider_model_id,
        )
    }

    fn channel_definition(provider_id: Uuid, provider_model_id: Uuid) -> AssetDefinition {
        AssetDefinition::Channel(ChannelDefinition {
            provider_id,
            account_label: None,
            plan_label: None,
            models: vec![ChannelModelDefinition {
                channel_model_id: Uuid::nil(),
                provider_model_id,
                upstream_model: "upstream-model".to_owned(),
                disabled: false,
                position: 0,
            }],
        })
    }

    fn channel_model_id(channel: &Asset) -> Uuid {
        match &channel.definition {
            AssetDefinition::Channel(channel) => channel.models[0].channel_model_id,
            _ => unreachable!("channel asset"),
        }
    }

    fn route_definition(
        model_id: Uuid,
        group_id: Option<Uuid>,
        priority: Option<u32>,
        channel_id: Uuid,
        channel_model_id: Uuid,
    ) -> AssetDefinition {
        AssetDefinition::Route(RouteDefinition {
            model_id,
            group_id,
            priority,
            candidates: vec![RouteCandidate {
                channel_id,
                channel_model_id: Some(channel_model_id),
                weight: 1,
            }],
        })
    }

    fn principal(roles: &[ManagementRole], tenant: &str) -> Principal {
        Principal {
            user_id: Uuid::new_v4(),
            subject: "asset-tenant-test".to_owned(),
            tenant: tenant.to_owned(),
            roles: roles.iter().copied().collect(),
        }
    }

    fn memory_service(
        tenants: &[(Uuid, &str, bool)],
        groups: &[(Uuid, Uuid, &str)],
    ) -> AssetService {
        AssetService::new(
            seed_memory_store(tenants, groups),
            Arc::new(AcceptNotifier),
            Arc::new(AcceptTargets),
            Arc::new(TestCipher),
        )
    }

    fn list_query(tenant_id: Option<Uuid>) -> AssetListQuery {
        AssetListQuery {
            page: 1,
            page_size: 50,
            query: None,
            status: None,
            model_id: None,
            group_id: None,
            tenant_id,
        }
    }

    #[tokio::test]
    async fn tenant_selection_defaults_to_default_and_isolates_lists_and_names() {
        let service = memory_service(
            &[
                (TENANT_A, "tenant-a", true),
                (TENANT_DISABLED, "tenant-disabled", false),
            ],
            &[],
        );
        let admin = principal(&[ManagementRole::PlatformAdmin], "tenant-a");

        let default_model = service
            .create_asset(
                &admin,
                AssetKind::Model,
                "shared-model".to_owned(),
                model_definition(),
                None,
                "req-default".to_owned(),
            )
            .await
            .expect("default model")
            .asset;
        assert_eq!(default_model.tenant, "default");

        let tenant_model = service
            .create_asset(
                &admin,
                AssetKind::Model,
                "shared-model".to_owned(),
                model_definition(),
                Some(TENANT_A),
                "req-tenant-a".to_owned(),
            )
            .await
            .expect("tenant-a model with same name")
            .asset;
        assert_eq!(tenant_model.tenant, "tenant-a");

        // Even when the admin's own tenant slug is non-default, omitting tenant_id targets default.
        let another_default = service
            .create_asset(
                &admin,
                AssetKind::Model,
                "admin-omits-tenant".to_owned(),
                model_definition(),
                None,
                "req-omit".to_owned(),
            )
            .await
            .expect("omitted tenant creates in default")
            .asset;
        assert_eq!(another_default.tenant, "default");

        assert_eq!(
            service
                .create_asset(
                    &admin,
                    AssetKind::Model,
                    "shared-model".to_owned(),
                    model_definition(),
                    Some(TENANT_A),
                    "req-dup-a".to_owned(),
                )
                .await
                .expect_err("expected rejection"),
            AssetApplicationError::NameConflict,
        );
        assert_eq!(
            service
                .create_asset(
                    &admin,
                    AssetKind::Model,
                    "shared-model".to_owned(),
                    model_definition(),
                    None,
                    "req-dup-default".to_owned(),
                )
                .await
                .expect_err("expected rejection"),
            AssetApplicationError::NameConflict,
        );
        assert_eq!(
            service
                .create_asset(
                    &admin,
                    AssetKind::Model,
                    "missing-tenant-model".to_owned(),
                    model_definition(),
                    Some(Uuid::new_v4()),
                    "req-missing-tenant".to_owned(),
                )
                .await
                .expect_err("expected rejection"),
            AssetApplicationError::NotFound,
        );
        assert_eq!(
            service
                .create_asset(
                    &admin,
                    AssetKind::Model,
                    "disabled-tenant-model".to_owned(),
                    model_definition(),
                    Some(TENANT_DISABLED),
                    "req-disabled-tenant".to_owned(),
                )
                .await
                .expect_err("expected rejection"),
            AssetApplicationError::NotFound,
        );

        let default_page = service
            .list_assets(&admin, AssetKind::Model, list_query(None))
            .await
            .expect("default list");
        assert_eq!(default_page.total, 2);
        assert!(
            default_page
                .items
                .iter()
                .all(|item| item.tenant == "default")
        );

        let tenant_page = service
            .list_assets(&admin, AssetKind::Model, list_query(Some(TENANT_A)))
            .await
            .expect("tenant-a list");
        assert_eq!(tenant_page.total, 1);
        assert_eq!(tenant_page.items[0].id, tenant_model.id);
        assert_eq!(tenant_page.items[0].tenant, "tenant-a");

        let explicit_default = service
            .list_assets(
                &admin,
                AssetKind::Model,
                list_query(Some(DEFAULT_ASSET_TENANT_ID)),
            )
            .await
            .expect("explicit default list");
        assert_eq!(explicit_default.total, 2);

        let unknown_page = service
            .list_assets(&admin, AssetKind::Model, list_query(Some(Uuid::new_v4())))
            .await
            .expect("unknown tenant list");
        assert_eq!(unknown_page.total, 0);

        let viewer = principal(&[ManagementRole::Viewer], "default");
        let read = service
            .asset_detail(&viewer, AssetKind::Model, tenant_model.id)
            .await
            .expect("platform role reads non-default detail by uuid");
        assert_eq!(read.tenant, "tenant-a");
        assert!(
            service
                .list_assets(&viewer, AssetKind::Model, list_query(Some(TENANT_A)))
                .await
                .is_ok()
        );
        assert_eq!(
            service
                .create_asset(
                    &viewer,
                    AssetKind::Model,
                    "viewer-model".to_owned(),
                    model_definition(),
                    Some(TENANT_A),
                    "req-viewer".to_owned(),
                )
                .await
                .expect_err("expected rejection"),
            AssetApplicationError::Forbidden,
        );

        let renamed = service
            .update_asset(
                &admin,
                AssetKind::Model,
                tenant_model.id,
                Some("renamed-in-tenant-a".to_owned()),
                model_definition(),
                "req-rename-a".to_owned(),
            )
            .await
            .expect("rename keeps tenant")
            .asset;
        assert_eq!(renamed.tenant, "tenant-a");
        assert_eq!(renamed.name, "renamed-in-tenant-a");
        assert_eq!(
            service
                .asset_detail(&admin, AssetKind::Model, default_model.id)
                .await
                .expect("default model detail")
                .name,
            "shared-model"
        );
    }

    #[tokio::test]
    async fn cross_tenant_route_group_channel_provider_and_model_references_are_rejected() {
        let group_c_default = Uuid::from_u128(0xC200);
        let service = memory_service(
            &[(TENANT_A, "tenant-a", true), (TENANT_B, "tenant-b", true)],
            &[
                (GROUP_A, TENANT_A, "group-a"),
                (GROUP_B, TENANT_B, "group-b"),
                (group_c_default, DEFAULT_ASSET_TENANT_ID, "default-group"),
            ],
        );
        let admin = principal(&[ManagementRole::PlatformAdmin], "default");

        let model_a = service
            .create_asset(
                &admin,
                AssetKind::Model,
                "chat-model".to_owned(),
                model_definition(),
                Some(TENANT_A),
                "req-model-a".to_owned(),
            )
            .await
            .expect("model a")
            .asset;
        let model_b = service
            .create_asset(
                &admin,
                AssetKind::Model,
                "chat-model".to_owned(),
                model_definition(),
                Some(TENANT_B),
                "req-model-b".to_owned(),
            )
            .await
            .expect("model b same name in another tenant")
            .asset;
        assert_ne!(model_a.id, model_b.id);

        let (provider_def_a, provider_model_a) = provider_definition();
        let provider_a = service
            .create_asset(
                &admin,
                AssetKind::Provider,
                "shared-provider".to_owned(),
                provider_def_a,
                Some(TENANT_A),
                "req-provider-a".to_owned(),
            )
            .await
            .expect("provider a")
            .asset;
        let (provider_def_b, provider_model_b) = provider_definition();
        let provider_b = service
            .create_asset(
                &admin,
                AssetKind::Provider,
                "shared-provider".to_owned(),
                provider_def_b,
                Some(TENANT_B),
                "req-provider-b".to_owned(),
            )
            .await
            .expect("provider b same name")
            .asset;

        let channel_a = service
            .create_asset(
                &admin,
                AssetKind::Channel,
                "shared-channel".to_owned(),
                channel_definition(provider_a.id, provider_model_a),
                Some(TENANT_A),
                "req-channel-a".to_owned(),
            )
            .await
            .expect("channel a")
            .asset;
        let channel_b = service
            .create_asset(
                &admin,
                AssetKind::Channel,
                "shared-channel".to_owned(),
                channel_definition(provider_b.id, provider_model_b),
                Some(TENANT_B),
                "req-channel-b".to_owned(),
            )
            .await
            .expect("channel b")
            .asset;

        // Cross-tenant Channel -> Provider.
        let err = service
            .create_asset(
                &admin,
                AssetKind::Channel,
                "cross-channel".to_owned(),
                channel_definition(provider_b.id, provider_model_b),
                Some(TENANT_A),
                "req-cross-channel".to_owned(),
            )
            .await
            .expect_err("cross-tenant channel provider rejected");
        assert!(matches!(
            err,
            AssetApplicationError::InvalidDefinition(AssetError::AssetTenantMismatch {
                asset_id
            }) if asset_id == provider_b.id
        ));

        // Cross-tenant Route -> Channel (and its Provider).
        let err = service
            .create_asset(
                &admin,
                AssetKind::Route,
                "cross-channel-route".to_owned(),
                route_definition(
                    model_a.id,
                    None,
                    None,
                    channel_b.id,
                    channel_model_id(&channel_b),
                ),
                Some(TENANT_A),
                "req-cross-route-channel".to_owned(),
            )
            .await
            .expect_err("cross-tenant route channel rejected");
        assert!(matches!(
            err,
            AssetApplicationError::InvalidDefinition(AssetError::AssetTenantMismatch { .. })
        ));

        // Cross-tenant Route -> Model.
        let err = service
            .create_asset(
                &admin,
                AssetKind::Route,
                "cross-model-route".to_owned(),
                route_definition(
                    model_b.id,
                    None,
                    None,
                    channel_a.id,
                    channel_model_id(&channel_a),
                ),
                Some(TENANT_A),
                "req-cross-route-model".to_owned(),
            )
            .await
            .expect_err("cross-tenant route model rejected");
        assert!(matches!(
            err,
            AssetApplicationError::InvalidDefinition(AssetError::AssetTenantMismatch { .. })
        ));

        // Cross-tenant Route -> Group.
        assert_eq!(
            service
                .create_asset(
                    &admin,
                    AssetKind::Route,
                    "cross-group-route".to_owned(),
                    route_definition(
                        model_a.id,
                        Some(GROUP_B),
                        Some(10),
                        channel_a.id,
                        channel_model_id(&channel_a),
                    ),
                    Some(TENANT_A),
                    "req-cross-route-group".to_owned(),
                )
                .await
                .expect_err("cross-tenant route group rejected"),
            AssetApplicationError::InvalidDefinition(AssetError::MissingRouteGroup {
                group_id: GROUP_B
            }),
        );
        assert_eq!(
            service
                .create_asset(
                    &admin,
                    AssetKind::Route,
                    "default-group-in-tenant-a".to_owned(),
                    route_definition(
                        model_a.id,
                        Some(group_c_default),
                        Some(10),
                        channel_a.id,
                        channel_model_id(&channel_a),
                    ),
                    Some(TENANT_A),
                    "req-default-group-in-a".to_owned(),
                )
                .await
                .expect_err("default tenant group rejected in tenant-a"),
            AssetApplicationError::InvalidDefinition(AssetError::MissingRouteGroup {
                group_id: group_c_default
            }),
        );

        // Same-tenant Route -> Group / Model / Channel / Provider succeeds.
        let valid_route = service
            .create_asset(
                &admin,
                AssetKind::Route,
                "tenant-route".to_owned(),
                route_definition(
                    model_a.id,
                    Some(GROUP_A),
                    Some(10),
                    channel_a.id,
                    channel_model_id(&channel_a),
                ),
                Some(TENANT_A),
                "req-valid-route".to_owned(),
            )
            .await
            .expect("same-tenant route succeeds")
            .asset;
        assert_eq!(valid_route.tenant, "tenant-a");

        // Updating a route to a group from another tenant is also rejected.
        assert_eq!(
            service
                .update_route(
                    &admin,
                    valid_route.id,
                    route_definition(
                        model_a.id,
                        Some(GROUP_B),
                        Some(20),
                        channel_a.id,
                        channel_model_id(&channel_a),
                    ),
                    RouteScopeUpdate::Explicit {
                        group_id: Some(GROUP_B),
                        priority: Some(20),
                    },
                    "req-update-cross-group".to_owned(),
                )
                .await
                .expect_err("expected rejection"),
            AssetApplicationError::InvalidDefinition(AssetError::MissingRouteGroup {
                group_id: GROUP_B
            }),
        );

        let routes_a = service
            .list_assets(&admin, AssetKind::Route, list_query(Some(TENANT_A)))
            .await
            .expect("list tenant-a routes");
        assert_eq!(routes_a.total, 1);
        assert_eq!(routes_a.items[0].id, valid_route.id);
        assert_eq!(
            routes_a.items[0].route_group_name.as_deref(),
            Some("group-a")
        );
        let default_routes = service
            .list_assets(&admin, AssetKind::Route, list_query(None))
            .await
            .expect("list default routes");
        assert_eq!(default_routes.total, 0);
    }
}
