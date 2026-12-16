use std::{collections::BTreeMap, sync::Arc};

use time::OffsetDateTime;
use uuid::Uuid;

use super::{
    AssetApplicationError, AssetChangeNotifier, AssetDiffQuery, AssetDiffView, AssetListQuery,
    AssetMutation, AssetPage, AssetStore, AuditContext, DraftUpdateOptions, ProviderTargetError,
    ProviderTargetValidator, validate_page,
};
use crate::domain::{
    asset::{
        Asset, AssetDefinition, AssetError, AssetKind, ProviderDefinition, ReviewState,
        validate_asset_name, validate_route_publication,
    },
    identity::{ManagementRole, Principal},
};

#[derive(Clone)]
pub(crate) struct AssetService {
    store: Arc<dyn AssetStore>,
    notifier: Arc<dyn AssetChangeNotifier>,
    target_validator: Arc<dyn ProviderTargetValidator>,
}

struct ProviderTargetPreflight {
    version: u64,
    definition: ProviderDefinition,
}

impl AssetService {
    pub(crate) const fn new(
        store: Arc<dyn AssetStore>,
        notifier: Arc<dyn AssetChangeNotifier>,
        target_validator: Arc<dyn ProviderTargetValidator>,
    ) -> Self {
        Self {
            store,
            notifier,
            target_validator,
        }
    }

    pub(crate) async fn list_assets(
        &self,
        principal: &Principal,
        kind: AssetKind,
        query: AssetListQuery,
    ) -> Result<AssetPage, AssetApplicationError> {
        require_reader(principal)?;
        validate_page(query.page, query.page_size)?;
        self.store.list_assets(kind, query).await
    }

    pub(crate) async fn asset_detail(
        &self,
        principal: &Principal,
        kind: AssetKind,
        id: Uuid,
    ) -> Result<Asset, AssetApplicationError> {
        require_reader(principal)?;
        self.store
            .asset_detail(kind, id)
            .await?
            .ok_or(AssetApplicationError::NotFound)
    }

    pub(crate) async fn create_asset(
        &self,
        principal: &Principal,
        kind: AssetKind,
        name: String,
        mut definition: AssetDefinition,
        request_id: String,
    ) -> Result<AssetMutation, AssetApplicationError> {
        require_administrator(principal)?;
        validate_asset_name(kind, &name)?;
        if definition.kind() != kind {
            return Err(AssetError::DefinitionKindMismatch {
                expected: kind,
                actual: definition.kind(),
            }
            .into());
        }
        normalize_provider_model_identities(&mut definition, None)?;
        definition.validate()?;
        let provider_targets = self
            .preflight_provider_targets_for_definition(&definition)
            .await?;
        let mut transaction = self.store.begin_asset_create(kind).await?;
        transaction.lock_release().await?;
        let context = audit_context(principal, request_id);
        let mut asset = transaction
            .create_draft(context.clone(), name, definition)
            .await?;
        self.validate_publication(&mut *transaction, &asset, &provider_targets)
            .await?;
        let plan = asset.prepare_publish(1, principal.user_id, OffsetDateTime::now_utc())?;
        let (asset, release_version) = transaction.apply_publish(context, plan).await?;
        transaction.commit().await?;
        self.notify(release_version);
        Ok(AssetMutation {
            asset,
            release_version: Some(release_version),
            changed: true,
        })
    }

    pub(crate) async fn update_draft(
        &self,
        principal: &Principal,
        kind: AssetKind,
        id: Uuid,
        definition: AssetDefinition,
        options: DraftUpdateOptions,
        request_id: String,
    ) -> Result<AssetMutation, AssetApplicationError> {
        require_administrator(principal)?;
        if definition.kind() != kind {
            return Err(AssetError::DefinitionKindMismatch {
                expected: kind,
                actual: definition.kind(),
            }
            .into());
        }
        let preflight_asset = self
            .store
            .asset_detail(kind, id)
            .await?
            .ok_or(AssetApplicationError::NotFound)?;
        let expected_source_version = options
            .expected_open_version
            .ok_or(AssetApplicationError::InvalidQuery)?;
        let expected_open_version = resolve_expected_open_version(
            &preflight_asset,
            expected_source_version,
            options.expected_source_state,
        )?;
        let mut preflight_definition = merge_provider_catalog(
            &preflight_asset,
            kind,
            definition,
            options.preserve_provider_catalog,
        );
        normalize_provider_model_identities(&mut preflight_definition, Some(&preflight_asset))?;
        let mut preflight_candidate = preflight_asset.clone();
        let preflight_plan = preflight_candidate.prepare_draft(
            expected_open_version,
            preflight_definition,
            OffsetDateTime::now_utc(),
        )?;
        let provider_targets = self
            .preflight_provider_targets_for_definition(&preflight_plan.definition)
            .await?;

        let mut transaction = self.store.begin_asset_write(kind, id).await?;
        transaction.lock_release().await?;
        let mut asset = transaction
            .asset()
            .await?
            .ok_or(AssetApplicationError::NotFound)?;
        let expected_open_version = resolve_expected_open_version(
            &asset,
            expected_source_version,
            options.expected_source_state,
        )?;
        let mut definition = merge_provider_catalog(
            &asset,
            kind,
            preflight_plan.definition.clone(),
            options.preserve_provider_catalog,
        );
        normalize_provider_model_identities(&mut definition, Some(&asset))?;
        let plan =
            asset.prepare_draft(expected_open_version, definition, OffsetDateTime::now_utc())?;
        if plan.version != preflight_plan.version || plan.definition != preflight_plan.definition {
            return Err(AssetApplicationError::VersionConflict);
        }
        let context = audit_context(principal, request_id);
        if plan.changed {
            asset = transaction.apply_draft(context.clone(), plan).await?;
        }
        self.validate_publication(&mut *transaction, &asset, &provider_targets)
            .await?;
        let version = asset
            .open_version()
            .map(|version| version.version)
            .ok_or(AssetApplicationError::VersionConflict)?;
        let plan = asset.prepare_publish(version, principal.user_id, OffsetDateTime::now_utc())?;
        let (asset, release_version) = transaction.apply_publish(context, plan).await?;
        transaction.commit().await?;
        self.notify(release_version);
        Ok(AssetMutation {
            asset,
            release_version: Some(release_version),
            changed: true,
        })
    }

    pub(crate) async fn publish(
        &self,
        principal: &Principal,
        kind: AssetKind,
        id: Uuid,
        version: u64,
        request_id: String,
    ) -> Result<AssetMutation, AssetApplicationError> {
        require_administrator(principal)?;
        // DNS never runs while the global release row or an asset row is locked.
        // The locked transaction below proves that the checked versions did not change.
        let preflight_asset = self
            .store
            .asset_detail(kind, id)
            .await?
            .ok_or(AssetApplicationError::NotFound)?;
        let preflight_version = preflight_asset
            .version(version)
            .map(|version| (version.state, version.definition.clone()));
        let provider_targets = match preflight_version.as_ref() {
            Some((ReviewState::Draft, definition)) => {
                self.preflight_provider_targets_for_definition(definition)
                    .await?
            }
            _ => BTreeMap::new(),
        };

        let mut transaction = self.store.begin_asset_write(kind, id).await?;
        transaction.lock_release().await?;
        let mut asset = transaction
            .asset()
            .await?
            .ok_or(AssetApplicationError::NotFound)?;
        let is_current = asset.current_version_number() == Some(version);
        if !is_current {
            let Some((state, definition)) = preflight_version else {
                return Err(AssetApplicationError::VersionConflict);
            };
            let current = asset
                .version(version)
                .ok_or(AssetApplicationError::VersionConflict)?;
            if current.state != state || current.definition != definition {
                return Err(AssetApplicationError::VersionConflict);
            }
        }

        if !is_current {
            self.validate_publication(&mut *transaction, &asset, &provider_targets)
                .await?;
        }

        let plan = asset.prepare_publish(version, principal.user_id, OffsetDateTime::now_utc())?;
        if !plan.changed {
            return Ok(unchanged(asset));
        }
        let (asset, release_version) = transaction
            .apply_publish(audit_context(principal, request_id), plan)
            .await?;
        transaction.commit().await?;
        self.notify(release_version);
        Ok(AssetMutation {
            asset,
            release_version: Some(release_version),
            changed: true,
        })
    }

    pub(crate) async fn disable(
        &self,
        principal: &Principal,
        kind: AssetKind,
        id: Uuid,
        version: u64,
        request_id: String,
    ) -> Result<AssetMutation, AssetApplicationError> {
        require_administrator(principal)?;
        let mut transaction = self.store.begin_asset_write(kind, id).await?;
        transaction.lock_release().await?;
        let mut asset = transaction
            .asset()
            .await?
            .ok_or(AssetApplicationError::NotFound)?;
        let plan = asset.prepare_disable(version, OffsetDateTime::now_utc())?;
        if !plan.changed {
            return Ok(unchanged(asset));
        }
        let (asset, release_version) = transaction
            .apply_disable(audit_context(principal, request_id), plan)
            .await?;
        transaction.commit().await?;
        self.notify(release_version);
        Ok(AssetMutation {
            asset,
            release_version: Some(release_version),
            changed: true,
        })
    }

    pub(crate) async fn diff(
        &self,
        principal: &Principal,
        kind: AssetKind,
        id: Uuid,
        query: AssetDiffQuery,
    ) -> Result<AssetDiffView, AssetApplicationError> {
        require_reader(principal)?;
        let asset = self
            .store
            .asset_detail(kind, id)
            .await?
            .ok_or(AssetApplicationError::NotFound)?;
        let to_version = query
            .to_version
            .or_else(|| asset.open_version().map(|version| version.version))
            .or(asset.current_version_number())
            .ok_or(AssetApplicationError::VersionConflict)?;
        let from_version = query.from_version.or(asset.current_version_number());
        let diff = asset.diff(from_version, to_version)?;
        Ok(AssetDiffView { asset_id: id, diff })
    }

    async fn preflight_provider_targets_for_definition(
        &self,
        definition: &AssetDefinition,
    ) -> Result<BTreeMap<Uuid, ProviderTargetPreflight>, AssetApplicationError> {
        let mut targets = BTreeMap::new();
        match definition {
            AssetDefinition::Provider(provider) => self.validate_provider(provider).await?,
            AssetDefinition::Route(route) => {
                for candidate in &route.candidates {
                    let provider = self
                        .store
                        .asset_detail(AssetKind::Provider, candidate.provider_id)
                        .await?;
                    if let Some(AssetDefinition::Provider(definition)) =
                        provider.as_ref().and_then(Asset::current_definition)
                    {
                        self.validate_provider(definition).await?;
                        let version = provider
                            .as_ref()
                            .and_then(Asset::current_version_number)
                            .ok_or(AssetApplicationError::StoreUnavailable)?;
                        targets.insert(
                            candidate.provider_id,
                            ProviderTargetPreflight {
                                version,
                                definition: definition.clone(),
                            },
                        );
                    }
                }
            }
            AssetDefinition::Model(_) => {}
        }
        Ok(targets)
    }

    async fn validate_publication(
        &self,
        transaction: &mut dyn super::AssetWriteTransaction,
        asset: &Asset,
        provider_targets: &BTreeMap<Uuid, ProviderTargetPreflight>,
    ) -> Result<(), AssetApplicationError> {
        let Some(open) = asset.open_version() else {
            return Ok(());
        };
        match &open.definition {
            AssetDefinition::Provider(provider) => {
                let in_use = transaction.provider_models_in_use(asset.id).await?;
                if let Some(provider_model_id) = in_use
                    .into_iter()
                    .find(|provider_model_id| provider.model(*provider_model_id).is_none())
                {
                    return Err(AssetError::ProviderModelInUse {
                        provider_id: asset.id,
                        provider_model_id,
                    }
                    .into());
                }
            }
            AssetDefinition::Route(route) => {
                let model = transaction
                    .publication_asset(AssetKind::Model, route.model_id)
                    .await?;
                let mut providers = Vec::with_capacity(route.candidates.len());
                for candidate in &route.candidates {
                    let provider = transaction
                        .publication_asset(AssetKind::Provider, candidate.provider_id)
                        .await?;
                    let current_definition = provider.as_ref().and_then(Asset::current_definition);
                    match (
                        provider_targets.get(&candidate.provider_id),
                        current_definition,
                    ) {
                        (Some(expected), Some(AssetDefinition::Provider(actual)))
                            if provider.as_ref().and_then(Asset::current_version_number)
                                == Some(expected.version)
                                && actual == &expected.definition => {}
                        (None, None) => {}
                        _ => return Err(AssetApplicationError::VersionConflict),
                    }
                    providers.push(provider);
                }
                let provider_refs = providers.iter().map(Option::as_ref).collect::<Vec<_>>();
                let another_route = transaction
                    .another_enabled_route_exists(route.model_id, asset.id)
                    .await?;
                validate_route_publication(
                    &asset.tenant,
                    asset,
                    model.as_ref(),
                    &provider_refs,
                    another_route,
                )?;
            }
            AssetDefinition::Model(_) => {}
        }
        Ok(())
    }

    async fn validate_provider(
        &self,
        provider: &ProviderDefinition,
    ) -> Result<(), AssetApplicationError> {
        self.target_validator
            .validate(&provider.base_url)
            .await
            .map_err(|error| match error {
                ProviderTargetError::Rejected => AssetApplicationError::TargetRejected,
                ProviderTargetError::Unavailable => {
                    AssetApplicationError::TargetValidationUnavailable
                }
            })
    }

    fn notify(&self, release_version: u64) {
        if self.notifier.notify(release_version).is_err() {
            tracing::warn!(
                release_version,
                "asset release committed but local refresh notification failed"
            );
        }
    }
}

fn normalize_provider_model_identities(
    definition: &mut AssetDefinition,
    asset: Option<&Asset>,
) -> Result<(), AssetApplicationError> {
    let AssetDefinition::Provider(provider) = definition else {
        return Ok(());
    };
    let mut upstream_ids = BTreeMap::<String, Uuid>::new();
    let mut id_upstreams = BTreeMap::<Uuid, String>::new();
    if let Some(asset) = asset {
        for version in asset.versions.values() {
            let AssetDefinition::Provider(historical) = &version.definition else {
                return Err(AssetApplicationError::StoreUnavailable);
            };
            for model in &historical.models {
                if upstream_ids
                    .insert(model.upstream_model.clone(), model.provider_model_id)
                    .is_some_and(|existing| existing != model.provider_model_id)
                    || id_upstreams
                        .insert(model.provider_model_id, model.upstream_model.clone())
                        .is_some_and(|existing| existing != model.upstream_model)
                {
                    return Err(AssetApplicationError::StoreUnavailable);
                }
            }
        }
    }

    for model in &mut provider.models {
        if model.provider_model_id.is_nil() {
            model.provider_model_id = upstream_ids
                .get(&model.upstream_model)
                .copied()
                .unwrap_or_else(Uuid::new_v4);
        }
        if id_upstreams
            .get(&model.provider_model_id)
            .is_some_and(|upstream| upstream != &model.upstream_model)
            || upstream_ids
                .get(&model.upstream_model)
                .is_some_and(|id| id != &model.provider_model_id)
        {
            return Err(AssetError::ProviderModelIdentityConflict {
                provider_model_id: model.provider_model_id,
            }
            .into());
        }
    }
    Ok(())
}

fn resolve_expected_open_version(
    asset: &Asset,
    expected_source_version: u64,
    expected_source_state: ReviewState,
) -> Result<Option<u64>, AssetApplicationError> {
    match (expected_source_state, asset.open_version()) {
        (ReviewState::Draft, Some(open))
            if open.version == expected_source_version && open.state == ReviewState::Draft =>
        {
            Ok(Some(open.version))
        }
        (ReviewState::Published, None)
            if asset.current_version_number() == Some(expected_source_version)
                && asset
                    .current_version()
                    .is_some_and(|current| current.state == ReviewState::Published) =>
        {
            Ok(None)
        }
        _ => Err(AssetApplicationError::VersionConflict),
    }
}

fn merge_provider_catalog(
    asset: &Asset,
    kind: AssetKind,
    mut definition: AssetDefinition,
    preserve_provider_catalog: bool,
) -> AssetDefinition {
    if preserve_provider_catalog && kind == AssetKind::Provider {
        let existing = asset
            .open_version()
            .or_else(|| asset.current_version())
            .map(|version| version.definition.clone());
        if let (AssetDefinition::Provider(provider), Some(AssetDefinition::Provider(existing))) =
            (&mut definition, existing)
        {
            provider.models = existing.models;
            if provider.display_name.is_none() {
                provider.display_name = existing.display_name;
            }
        }
    }
    definition
}

fn unchanged(asset: Asset) -> AssetMutation {
    AssetMutation {
        asset,
        release_version: None,
        changed: false,
    }
}

fn audit_context(principal: &Principal, request_id: String) -> AuditContext {
    AuditContext {
        actor_user_id: principal.user_id,
        request_id,
    }
}

fn require_reader(principal: &Principal) -> Result<(), AssetApplicationError> {
    if principal.has_management_access() {
        Ok(())
    } else {
        Err(AssetApplicationError::Forbidden)
    }
}

fn require_administrator(principal: &Principal) -> Result<(), AssetApplicationError> {
    if principal.has_role(ManagementRole::PlatformAdmin) {
        Ok(())
    } else {
        Err(AssetApplicationError::Forbidden)
    }
}

#[cfg(test)]
mod tests {
    use std::{collections::BTreeSet, sync::Mutex};

    use async_trait::async_trait;

    use super::*;
    use crate::{
        application::asset::{
            AssetListQuery, AssetPage, AssetWriteTransaction, AuditContext, NotificationError,
        },
        domain::asset::{
            AssetDefinition, AssetKind, DisablePlan, DraftPlan, InputModality, ModelCapability,
            ModelDefinition, ProviderBaseUrl, ProviderModelDefinition, ProviderProtocol,
            PublishPlan, ReviewState,
        },
    };

    type Events = Arc<Mutex<Vec<&'static str>>>;

    struct FakeStore {
        asset: Asset,
        events: Events,
        fail_commit: bool,
        hide_version_in_preflight: bool,
    }

    #[async_trait]
    impl AssetStore for FakeStore {
        async fn list_assets(
            &self,
            _: AssetKind,
            _: AssetListQuery,
        ) -> Result<AssetPage, AssetApplicationError> {
            Err(AssetApplicationError::StoreUnavailable)
        }

        async fn asset_detail(
            &self,
            kind: AssetKind,
            id: Uuid,
        ) -> Result<Option<Asset>, AssetApplicationError> {
            self.events.lock().expect("events").push("preflight");
            if kind == self.asset.kind && id == self.asset.id {
                let mut asset = self.asset.clone();
                if self.hide_version_in_preflight {
                    asset.versions.clear();
                    asset.current_version = None;
                }
                Ok(Some(asset))
            } else {
                Ok(None)
            }
        }

        async fn begin_asset_create(
            &self,
            _: AssetKind,
        ) -> Result<Box<dyn AssetWriteTransaction>, AssetApplicationError> {
            Err(AssetApplicationError::StoreUnavailable)
        }

        async fn begin_asset_write(
            &self,
            kind: AssetKind,
            id: Uuid,
        ) -> Result<Box<dyn AssetWriteTransaction>, AssetApplicationError> {
            assert_eq!((kind, id), (self.asset.kind, self.asset.id));
            Ok(Box::new(FakeTransaction {
                asset: self.asset.clone(),
                events: self.events.clone(),
                fail_commit: self.fail_commit,
            }))
        }
    }

    struct FakeTransaction {
        asset: Asset,
        events: Events,
        fail_commit: bool,
    }

    impl FakeTransaction {
        fn log(&self, event: &'static str) {
            self.events.lock().expect("events").push(event);
        }
    }

    #[async_trait]
    impl AssetWriteTransaction for FakeTransaction {
        async fn lock_release(&mut self) -> Result<(), AssetApplicationError> {
            self.log("lock");
            Ok(())
        }

        async fn asset(&mut self) -> Result<Option<Asset>, AssetApplicationError> {
            self.log("read");
            Ok(Some(self.asset.clone()))
        }

        async fn create_draft(
            &mut self,
            _: AuditContext,
            _: String,
            _: AssetDefinition,
        ) -> Result<Asset, AssetApplicationError> {
            Err(AssetApplicationError::StoreUnavailable)
        }

        async fn apply_draft(
            &mut self,
            _: AuditContext,
            _: DraftPlan,
        ) -> Result<Asset, AssetApplicationError> {
            Err(AssetApplicationError::StoreUnavailable)
        }

        async fn publication_asset(
            &mut self,
            _: AssetKind,
            _: Uuid,
        ) -> Result<Option<Asset>, AssetApplicationError> {
            Err(AssetApplicationError::StoreUnavailable)
        }

        async fn another_enabled_route_exists(
            &mut self,
            _: Uuid,
            _: Uuid,
        ) -> Result<bool, AssetApplicationError> {
            Err(AssetApplicationError::StoreUnavailable)
        }

        async fn provider_models_in_use(
            &mut self,
            _: Uuid,
        ) -> Result<Vec<Uuid>, AssetApplicationError> {
            Ok(Vec::new())
        }

        async fn apply_publish(
            &mut self,
            _: AuditContext,
            _: PublishPlan,
        ) -> Result<(Asset, u64), AssetApplicationError> {
            self.log("apply");
            Ok((self.asset.clone(), 1))
        }

        async fn apply_disable(
            &mut self,
            _: AuditContext,
            _: DisablePlan,
        ) -> Result<(Asset, u64), AssetApplicationError> {
            Err(AssetApplicationError::StoreUnavailable)
        }

        async fn commit(self: Box<Self>) -> Result<(), AssetApplicationError> {
            self.log("commit");
            if self.fail_commit {
                Err(AssetApplicationError::StoreUnavailable)
            } else {
                Ok(())
            }
        }
    }

    struct FailingNotifier {
        events: Events,
    }

    impl AssetChangeNotifier for FailingNotifier {
        fn notify(&self, _: u64) -> Result<(), NotificationError> {
            self.events.lock().expect("events").push("notify");
            Err(NotificationError)
        }
    }

    struct AllowTargets;

    #[async_trait]
    impl ProviderTargetValidator for AllowTargets {
        async fn validate(
            &self,
            _: &crate::domain::asset::ProviderBaseUrl,
        ) -> Result<(), ProviderTargetError> {
            Ok(())
        }
    }

    struct RecordingValidator {
        events: Events,
    }

    #[async_trait]
    impl ProviderTargetValidator for RecordingValidator {
        async fn validate(
            &self,
            _: &crate::domain::asset::ProviderBaseUrl,
        ) -> Result<(), ProviderTargetError> {
            self.events.lock().expect("events").push("dns");
            Ok(())
        }
    }

    fn principal(role: ManagementRole) -> Principal {
        Principal {
            user_id: Uuid::new_v4(),
            subject: "admin".to_owned(),
            tenant: "default".to_owned(),
            roles: BTreeSet::from([role]),
        }
    }

    fn draft_asset() -> Asset {
        draft_asset_with_definition(
            AssetKind::Model,
            "chat-default",
            AssetDefinition::Model(ModelDefinition {
                capabilities: BTreeSet::from([ModelCapability::TextChat]),
                max_context_tokens: 32_000,
                max_request_bytes: 1024,
            }),
        )
    }

    fn draft_provider_asset() -> Asset {
        draft_asset_with_definition(
            AssetKind::Provider,
            "primary",
            AssetDefinition::Provider(ProviderDefinition {
                protocol: ProviderProtocol::AnthropicMessages,
                base_url: ProviderBaseUrl::parse("https://provider.example.com")
                    .expect("valid URL"),
                credential_ref: "providers/primary".to_owned(),
                display_name: None,
                models: Vec::new(),
            }),
        )
    }

    fn draft_asset_with_definition(
        kind: AssetKind,
        name: &str,
        definition: AssetDefinition,
    ) -> Asset {
        let now = OffsetDateTime::now_utc();
        let (asset, _) = Asset::create(
            Uuid::new_v4(),
            "default".to_owned(),
            kind,
            name.to_owned(),
            definition,
            now,
        )
        .expect("asset");
        assert_eq!(
            asset.open_version().map(|version| version.state),
            Some(ReviewState::Draft)
        );
        asset
    }

    #[tokio::test]
    async fn publish_commits_before_a_best_effort_notification() {
        let events = Events::default();
        let asset = draft_asset();
        let id = asset.id;
        let store = Arc::new(FakeStore {
            asset,
            events: events.clone(),
            fail_commit: false,
            hide_version_in_preflight: false,
        });
        let service = AssetService::new(
            store,
            Arc::new(FailingNotifier {
                events: events.clone(),
            }),
            Arc::new(AllowTargets),
        );
        let result = service
            .publish(
                &principal(ManagementRole::PlatformAdmin),
                AssetKind::Model,
                id,
                1,
                "req-publish".to_owned(),
            )
            .await;
        assert!(
            result.is_ok(),
            "a committed publication remains successful when notification fails"
        );
        assert_eq!(
            events.lock().expect("events").as_slice(),
            &["preflight", "lock", "read", "apply", "commit", "notify"]
        );
    }

    #[tokio::test]
    async fn provider_dns_validation_finishes_before_the_release_lock() {
        let events = Events::default();
        let asset = draft_provider_asset();
        let id = asset.id;
        let store = Arc::new(FakeStore {
            asset,
            events: events.clone(),
            fail_commit: false,
            hide_version_in_preflight: false,
        });
        let service = AssetService::new(
            store,
            Arc::new(FailingNotifier {
                events: events.clone(),
            }),
            Arc::new(RecordingValidator {
                events: events.clone(),
            }),
        );
        service
            .publish(
                &principal(ManagementRole::PlatformAdmin),
                AssetKind::Provider,
                id,
                1,
                "req-publish".to_owned(),
            )
            .await
            .expect("publish provider");
        assert_eq!(
            events.lock().expect("events").as_slice(),
            &[
                "preflight",
                "dns",
                "lock",
                "read",
                "apply",
                "commit",
                "notify"
            ]
        );
    }

    #[tokio::test]
    async fn missing_preflight_version_cannot_bypass_dns_validation() {
        let events = Events::default();
        let asset = draft_provider_asset();
        let id = asset.id;
        let store = Arc::new(FakeStore {
            asset,
            events: events.clone(),
            fail_commit: false,
            hide_version_in_preflight: true,
        });
        let service = AssetService::new(
            store,
            Arc::new(FailingNotifier {
                events: events.clone(),
            }),
            Arc::new(RecordingValidator {
                events: events.clone(),
            }),
        );
        assert_eq!(
            service
                .publish(
                    &principal(ManagementRole::PlatformAdmin),
                    AssetKind::Provider,
                    id,
                    1,
                    "req-publish".to_owned(),
                )
                .await
                .err(),
            Some(AssetApplicationError::VersionConflict)
        );
        assert_eq!(
            events.lock().expect("events").as_slice(),
            &["preflight", "lock", "read"]
        );
    }

    #[tokio::test]
    async fn commit_failure_does_not_notify_and_forbidden_publish_does_not_write() {
        let events = Events::default();
        let asset = draft_asset();
        let id = asset.id;
        let store = Arc::new(FakeStore {
            asset,
            events: events.clone(),
            fail_commit: true,
            hide_version_in_preflight: false,
        });
        let service = AssetService::new(
            store,
            Arc::new(FailingNotifier {
                events: events.clone(),
            }),
            Arc::new(AllowTargets),
        );
        assert_eq!(
            service
                .publish(
                    &principal(ManagementRole::PlatformAdmin),
                    AssetKind::Model,
                    id,
                    1,
                    "req-publish".to_owned(),
                )
                .await
                .err(),
            Some(AssetApplicationError::StoreUnavailable)
        );
        assert_eq!(
            events.lock().expect("events").as_slice(),
            &["preflight", "lock", "read", "apply", "commit"]
        );

        let result = service
            .publish(
                &principal(ManagementRole::Viewer),
                AssetKind::Model,
                id,
                1,
                "req-forbidden".to_owned(),
            )
            .await;
        assert_eq!(result.err(), Some(AssetApplicationError::Forbidden));
        assert_eq!(events.lock().expect("events").len(), 5);
    }

    #[test]
    fn a_draft_source_cannot_be_reinterpreted_after_same_version_publication() {
        let mut asset = draft_asset();
        asset
            .prepare_publish(1, Uuid::new_v4(), OffsetDateTime::now_utc())
            .expect("publish legacy draft");

        assert_eq!(
            resolve_expected_open_version(&asset, 1, ReviewState::Draft),
            Err(AssetApplicationError::VersionConflict)
        );
        assert_eq!(
            resolve_expected_open_version(&asset, 1, ReviewState::Published),
            Ok(None)
        );
    }

    #[test]
    fn provider_model_identity_is_stable_and_conflicts_are_explicit() {
        fn provider_with(id: Uuid, upstream_model: &str) -> AssetDefinition {
            AssetDefinition::Provider(ProviderDefinition {
                protocol: ProviderProtocol::AnthropicMessages,
                base_url: ProviderBaseUrl::parse("https://provider.example.com")
                    .expect("valid URL"),
                credential_ref: "providers/primary".to_owned(),
                display_name: None,
                models: vec![ProviderModelDefinition {
                    provider_model_id: id,
                    upstream_model: upstream_model.to_owned(),
                    display_name: None,
                    max_context_tokens: 32_000,
                    max_output_tokens: 8_000,
                    input_modalities: BTreeSet::from([InputModality::Text]),
                    reasoning: None,
                    position: 0,
                }],
            })
        }

        let existing_id = Uuid::new_v4();
        let historical = draft_asset_with_definition(
            AssetKind::Provider,
            "primary",
            provider_with(existing_id, "historic-model"),
        );
        let mut reused = provider_with(Uuid::nil(), "historic-model");
        normalize_provider_model_identities(&mut reused, Some(&historical))
            .expect("reuse historical identity");
        let AssetDefinition::Provider(reused) = reused else {
            unreachable!();
        };
        assert_eq!(reused.models[0].provider_model_id, existing_id);

        let mut added = provider_with(Uuid::nil(), "new-model");
        normalize_provider_model_identities(&mut added, Some(&historical))
            .expect("assign a new identity");
        let AssetDefinition::Provider(added) = added else {
            unreachable!();
        };
        assert!(!added.models[0].provider_model_id.is_nil());
        assert_ne!(added.models[0].provider_model_id, existing_id);

        let mut conflicting = provider_with(existing_id, "different-model");
        assert!(matches!(
            normalize_provider_model_identities(&mut conflicting, Some(&historical)),
            Err(AssetApplicationError::InvalidDefinition(
                AssetError::ProviderModelIdentityConflict { provider_model_id }
            )) if provider_model_id == existing_id
        ));
    }
}
