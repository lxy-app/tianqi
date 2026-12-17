use std::{collections::BTreeMap, sync::Arc};

use time::OffsetDateTime;
use uuid::Uuid;

use super::{
    AssetApplicationError, AssetChangeNotifier, AssetListQuery, AssetMutation, AssetPage,
    AssetStore, AuditContext, CredentialCipherError, EncryptedProviderCredential,
    ProviderCredentialCipher, ProviderCredentialStatus, ProviderTargetError,
    ProviderTargetValidator, provider_origin, validate_page, validate_provider_api_key,
};
use crate::domain::{
    asset::{
        Asset, AssetDefinition, AssetError, AssetKind, ProviderDefinition, validate_asset_name,
        validate_route_definition,
    },
    identity::{ManagementRole, Principal},
};

#[derive(Clone)]
pub(crate) struct AssetService {
    store: Arc<dyn AssetStore>,
    notifier: Arc<dyn AssetChangeNotifier>,
    target_validator: Arc<dyn ProviderTargetValidator>,
    credential_cipher: Arc<dyn ProviderCredentialCipher>,
}

struct ProviderTargetPreflight {
    definition: ProviderDefinition,
}

impl AssetService {
    pub(crate) const fn new(
        store: Arc<dyn AssetStore>,
        notifier: Arc<dyn AssetChangeNotifier>,
        target_validator: Arc<dyn ProviderTargetValidator>,
        credential_cipher: Arc<dyn ProviderCredentialCipher>,
    ) -> Self {
        Self {
            store,
            notifier,
            target_validator,
            credential_cipher,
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
        provider_api_key: Option<String>,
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
        let sealed_credential =
            self.seal_provider_credential(&name, &definition, provider_api_key)?;
        let provider_targets = self
            .preflight_provider_targets_for_definition(&definition)
            .await?;
        let mut transaction = self.store.begin_asset_create(kind).await?;
        transaction.lock_change().await?;
        let context = audit_context(principal, request_id);
        let asset = transaction
            .create_asset(context.clone(), name, definition)
            .await?;
        if let Some(credential) = sealed_credential {
            transaction
                .set_provider_credential(context, asset.id, credential)
                .await?;
        }
        self.validate_references(&mut *transaction, &asset, &provider_targets)
            .await?;
        transaction.commit().await?;
        self.notify();
        Ok(AssetMutation {
            asset,
            changed: true,
        })
    }

    pub(crate) async fn update_asset(
        &self,
        principal: &Principal,
        kind: AssetKind,
        id: Uuid,
        mut definition: AssetDefinition,
        provider_api_key: Option<String>,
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
        normalize_provider_model_identities(&mut definition, Some(&preflight_asset))?;
        definition.validate()?;
        let mut preflight_candidate = preflight_asset.clone();
        let preflight_plan =
            preflight_candidate.update(definition.clone(), OffsetDateTime::now_utc())?;
        let provider_targets = self
            .preflight_provider_targets_for_definition(&preflight_plan.definition)
            .await?;
        let preflight_credential = self.seal_provider_credential(
            &preflight_asset.name,
            &preflight_plan.definition,
            provider_api_key,
        )?;

        let mut transaction = self.store.begin_asset_write(kind, id).await?;
        transaction.lock_change().await?;
        let mut asset = transaction
            .asset()
            .await?
            .ok_or(AssetApplicationError::NotFound)?;
        normalize_provider_model_identities(&mut definition, Some(&asset))?;
        let plan = asset.update(definition, OffsetDateTime::now_utc())?;
        if plan.definition != preflight_plan.definition {
            return Err(AssetApplicationError::Conflict);
        }
        let context = audit_context(principal, request_id);
        if let AssetDefinition::Provider(provider) = &plan.definition
            && preflight_credential.is_none()
            && let Some(existing) = transaction.provider_credential(id).await?
            && existing.credential.origin() != provider_origin(&provider.base_url)
        {
            return Err(AssetApplicationError::CredentialRequiredForOriginChange);
        }
        let definition_changed = plan.changed;
        let credential_changed = preflight_credential.is_some();
        if definition_changed {
            asset = transaction.apply_update(context.clone(), plan).await?;
        }
        if let Some(credential) = preflight_credential {
            transaction
                .set_provider_credential(context, id, credential)
                .await?;
        }
        self.validate_references(&mut *transaction, &asset, &provider_targets)
            .await?;
        transaction.commit().await?;
        if definition_changed || credential_changed {
            self.notify();
        }
        Ok(AssetMutation {
            asset,
            changed: definition_changed || credential_changed,
        })
    }

    pub(crate) async fn provider_credential_status(
        &self,
        principal: &Principal,
        provider_id: Uuid,
    ) -> Result<ProviderCredentialStatus, AssetApplicationError> {
        require_reader(principal)?;
        let stored = self.store.provider_credential(provider_id).await?;
        Ok(ProviderCredentialStatus::from_stored(stored.as_ref()))
    }

    pub(crate) async fn disable(
        &self,
        principal: &Principal,
        kind: AssetKind,
        id: Uuid,
        request_id: String,
    ) -> Result<AssetMutation, AssetApplicationError> {
        require_administrator(principal)?;
        let mut transaction = self.store.begin_asset_write(kind, id).await?;
        transaction.lock_change().await?;
        let mut asset = transaction
            .asset()
            .await?
            .ok_or(AssetApplicationError::NotFound)?;
        let plan = asset.disable(OffsetDateTime::now_utc());
        if !plan.changed {
            return Ok(unchanged(asset));
        }
        let asset = transaction
            .apply_disable(audit_context(principal, request_id), plan)
            .await?;
        transaction.commit().await?;
        self.notify();
        Ok(AssetMutation {
            asset,
            changed: true,
        })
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
                        provider.as_ref().map(|asset| &asset.definition)
                    {
                        self.validate_provider(definition).await?;
                        targets.insert(
                            candidate.provider_id,
                            ProviderTargetPreflight {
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

    async fn validate_references(
        &self,
        transaction: &mut dyn super::AssetWriteTransaction,
        asset: &Asset,
        provider_targets: &BTreeMap<Uuid, ProviderTargetPreflight>,
    ) -> Result<(), AssetApplicationError> {
        match &asset.definition {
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
                    .asset_by_id(AssetKind::Model, route.model_id)
                    .await?;
                let mut providers = Vec::with_capacity(route.candidates.len());
                for candidate in &route.candidates {
                    let provider = transaction
                        .asset_by_id(AssetKind::Provider, candidate.provider_id)
                        .await?;
                    let current_definition = provider.as_ref().map(|asset| &asset.definition);
                    match (
                        provider_targets.get(&candidate.provider_id),
                        current_definition,
                    ) {
                        (Some(expected), Some(AssetDefinition::Provider(actual)))
                            if &expected.definition == actual => {}
                        (None, None) => {}
                        _ => return Err(AssetApplicationError::Conflict),
                    }
                    providers.push(provider);
                }
                let provider_refs = providers.iter().map(Option::as_ref).collect::<Vec<_>>();
                let another_route = transaction
                    .another_enabled_route_exists(route.model_id, asset.id)
                    .await?;
                validate_route_definition(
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

    fn seal_provider_credential(
        &self,
        provider_name: &str,
        definition: &AssetDefinition,
        api_key: Option<String>,
    ) -> Result<Option<EncryptedProviderCredential>, AssetApplicationError> {
        let Some(api_key) = api_key else {
            return Ok(None);
        };
        let AssetDefinition::Provider(provider) = definition else {
            return Err(AssetApplicationError::InvalidDefinition(
                AssetError::DefinitionKindMismatch {
                    expected: AssetKind::Provider,
                    actual: definition.kind(),
                },
            ));
        };
        validate_provider_api_key(&api_key).map_err(AssetApplicationError::InvalidDefinition)?;
        let origin = provider_origin(&provider.base_url);
        self.credential_cipher
            .seal(provider_name, &origin, &api_key)
            .map(Some)
            .map_err(map_credential_cipher_error)
    }

    fn notify(&self) {
        if self.notifier.notify().is_err() {
            tracing::warn!("asset change committed but local refresh notification failed");
        }
    }
}

fn map_credential_cipher_error(error: CredentialCipherError) -> AssetApplicationError {
    match error {
        CredentialCipherError::Unavailable => AssetApplicationError::CredentialKeyUnavailable,
        CredentialCipherError::SealFailed | CredentialCipherError::OpenFailed => {
            AssetApplicationError::StoreUnavailable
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
        let AssetDefinition::Provider(existing) = &asset.definition else {
            return Err(AssetApplicationError::StoreUnavailable);
        };
        for model in &existing.models {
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

fn unchanged(asset: Asset) -> AssetMutation {
    AssetMutation {
        asset,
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
            StoredProviderCredential,
        },
        domain::asset::{
            AssetDefinition, AssetKind, DisablePlan, InputModality, ModelCapability,
            ModelDefinition, ProviderBaseUrl, ProviderModelDefinition, ProviderProtocol,
            UpdatePlan,
        },
    };

    type Events = Arc<Mutex<Vec<&'static str>>>;

    struct FakeStore {
        asset: Asset,
        events: Events,
        fail_commit: bool,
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
                Ok(Some(self.asset.clone()))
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

        async fn provider_credential(
            &self,
            _: Uuid,
        ) -> Result<Option<StoredProviderCredential>, AssetApplicationError> {
            Ok(None)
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
        async fn lock_change(&mut self) -> Result<(), AssetApplicationError> {
            self.log("lock");
            Ok(())
        }

        async fn asset(&mut self) -> Result<Option<Asset>, AssetApplicationError> {
            self.log("read");
            Ok(Some(self.asset.clone()))
        }

        async fn create_asset(
            &mut self,
            _: AuditContext,
            _: String,
            _: AssetDefinition,
        ) -> Result<Asset, AssetApplicationError> {
            Err(AssetApplicationError::StoreUnavailable)
        }

        async fn apply_update(
            &mut self,
            _: AuditContext,
            plan: UpdatePlan,
        ) -> Result<Asset, AssetApplicationError> {
            self.log("apply");
            self.asset
                .update(plan.definition, OffsetDateTime::now_utc())?;
            Ok(self.asset.clone())
        }

        async fn asset_by_id(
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

        async fn provider_credential(
            &mut self,
            _: Uuid,
        ) -> Result<Option<StoredProviderCredential>, AssetApplicationError> {
            Ok(None)
        }

        async fn set_provider_credential(
            &mut self,
            _: AuditContext,
            _: Uuid,
            _: EncryptedProviderCredential,
        ) -> Result<(), AssetApplicationError> {
            Ok(())
        }

        async fn apply_disable(
            &mut self,
            _: AuditContext,
            plan: DisablePlan,
        ) -> Result<Asset, AssetApplicationError> {
            self.log("apply");
            self.asset.disabled_at = Some(plan.disabled_at);
            self.asset.updated_at = plan.disabled_at;
            Ok(self.asset.clone())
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
        fn notify(&self) -> Result<(), NotificationError> {
            self.events.lock().expect("events").push("notify");
            Err(NotificationError)
        }
    }

    struct AllowTargets;

    struct TestCipher;

    impl ProviderCredentialCipher for TestCipher {
        fn seal(
            &self,
            _: &str,
            origin: &str,
            api_key: &str,
        ) -> Result<EncryptedProviderCredential, CredentialCipherError> {
            Ok(EncryptedProviderCredential::new(
                api_key.as_bytes().to_vec(),
                vec![0; 12],
                origin.to_owned(),
            ))
        }

        fn open(
            &self,
            _: &str,
            _: &str,
            credential: &EncryptedProviderCredential,
        ) -> Result<String, CredentialCipherError> {
            Ok(String::from_utf8_lossy(credential.ciphertext()).into_owned())
        }
    }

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

    fn model_asset(max_context_tokens: u32) -> Asset {
        asset_with_definition(
            AssetKind::Model,
            "chat-default",
            AssetDefinition::Model(ModelDefinition {
                capabilities: BTreeSet::from([ModelCapability::TextChat]),
                max_context_tokens,
                max_request_bytes: 1024,
            }),
        )
    }

    fn provider_asset(display_name: Option<&str>) -> Asset {
        asset_with_definition(
            AssetKind::Provider,
            "primary",
            AssetDefinition::Provider(ProviderDefinition {
                protocol: ProviderProtocol::AnthropicMessages,
                base_url: ProviderBaseUrl::parse("https://provider.example.com")
                    .expect("valid URL"),
                display_name: display_name.map(str::to_owned),
                models: Vec::new(),
            }),
        )
    }

    fn asset_with_definition(kind: AssetKind, name: &str, definition: AssetDefinition) -> Asset {
        Asset::create(
            Uuid::new_v4(),
            "default".to_owned(),
            kind,
            name.to_owned(),
            definition,
            OffsetDateTime::now_utc(),
        )
        .expect("asset")
    }

    fn model_definition(max_context_tokens: u32) -> AssetDefinition {
        AssetDefinition::Model(ModelDefinition {
            capabilities: BTreeSet::from([ModelCapability::TextChat]),
            max_context_tokens,
            max_request_bytes: 1024,
        })
    }

    fn provider_definition(display_name: Option<&str>) -> AssetDefinition {
        AssetDefinition::Provider(ProviderDefinition {
            protocol: ProviderProtocol::AnthropicMessages,
            base_url: ProviderBaseUrl::parse("https://provider.example.com").expect("valid URL"),
            display_name: display_name.map(str::to_owned),
            models: Vec::new(),
        })
    }

    #[tokio::test]
    async fn update_commits_before_a_best_effort_notification() {
        let events = Events::default();
        let asset = model_asset(32_000);
        let id = asset.id;
        let store = Arc::new(FakeStore {
            asset,
            events: events.clone(),
            fail_commit: false,
        });
        let service = AssetService::new(
            store,
            Arc::new(FailingNotifier {
                events: events.clone(),
            }),
            Arc::new(AllowTargets),
            Arc::new(TestCipher),
        );
        let result = service
            .update_asset(
                &principal(ManagementRole::PlatformAdmin),
                AssetKind::Model,
                id,
                model_definition(64_000),
                None,
                "req-update".to_owned(),
            )
            .await;
        assert!(
            result.is_ok(),
            "a committed update remains successful when notification fails"
        );
        assert_eq!(
            events.lock().expect("events").as_slice(),
            &["preflight", "lock", "read", "apply", "commit", "notify"]
        );
    }

    #[tokio::test]
    async fn provider_dns_validation_finishes_before_the_change_lock() {
        let events = Events::default();
        let asset = provider_asset(None);
        let id = asset.id;
        let store = Arc::new(FakeStore {
            asset,
            events: events.clone(),
            fail_commit: false,
        });
        let service = AssetService::new(
            store,
            Arc::new(FailingNotifier {
                events: events.clone(),
            }),
            Arc::new(RecordingValidator {
                events: events.clone(),
            }),
            Arc::new(TestCipher),
        );
        service
            .update_asset(
                &principal(ManagementRole::PlatformAdmin),
                AssetKind::Provider,
                id,
                provider_definition(Some("Updated")),
                None,
                "req-update".to_owned(),
            )
            .await
            .expect("update provider");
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
    async fn commit_failure_does_not_notify_and_forbidden_update_does_not_write() {
        let events = Events::default();
        let asset = model_asset(32_000);
        let id = asset.id;
        let store = Arc::new(FakeStore {
            asset,
            events: events.clone(),
            fail_commit: true,
        });
        let service = AssetService::new(
            store,
            Arc::new(FailingNotifier {
                events: events.clone(),
            }),
            Arc::new(AllowTargets),
            Arc::new(TestCipher),
        );
        assert_eq!(
            service
                .update_asset(
                    &principal(ManagementRole::PlatformAdmin),
                    AssetKind::Model,
                    id,
                    model_definition(64_000),
                    None,
                    "req-update".to_owned(),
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
            .update_asset(
                &principal(ManagementRole::Viewer),
                AssetKind::Model,
                id,
                model_definition(64_000),
                None,
                "req-forbidden".to_owned(),
            )
            .await;
        assert_eq!(result.err(), Some(AssetApplicationError::Forbidden));
        assert_eq!(events.lock().expect("events").len(), 5);
    }

    #[test]
    fn provider_model_identity_is_stable_and_conflicts_are_explicit() {
        fn provider_with(id: Uuid, upstream_model: &str) -> AssetDefinition {
            AssetDefinition::Provider(ProviderDefinition {
                protocol: ProviderProtocol::AnthropicMessages,
                base_url: ProviderBaseUrl::parse("https://provider.example.com")
                    .expect("valid URL"),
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
        let current = asset_with_definition(
            AssetKind::Provider,
            "primary",
            provider_with(existing_id, "existing-model"),
        );
        let mut reused = provider_with(Uuid::nil(), "existing-model");
        normalize_provider_model_identities(&mut reused, Some(&current))
            .expect("reuse existing identity");
        let AssetDefinition::Provider(reused) = reused else {
            unreachable!();
        };
        assert_eq!(reused.models[0].provider_model_id, existing_id);

        let mut added = provider_with(Uuid::nil(), "new-model");
        normalize_provider_model_identities(&mut added, Some(&current))
            .expect("assign a new identity");
        let AssetDefinition::Provider(added) = added else {
            unreachable!();
        };
        assert!(!added.models[0].provider_model_id.is_nil());
        assert_ne!(added.models[0].provider_model_id, existing_id);

        let mut conflicting = provider_with(existing_id, "different-model");
        assert!(matches!(
            normalize_provider_model_identities(&mut conflicting, Some(&current)),
            Err(AssetApplicationError::InvalidDefinition(
                AssetError::ProviderModelIdentityConflict { provider_model_id }
            )) if provider_model_id == existing_id
        ));
    }
}
