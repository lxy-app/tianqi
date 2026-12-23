use std::{collections::BTreeMap, sync::Arc};

use time::OffsetDateTime;
use uuid::Uuid;

use super::{
    AssetApplicationError, AssetChangeNotifier, AssetListQuery, AssetMutation, AssetPage,
    AssetStore, AssetWriteTransaction, AuditContext, ChannelCredentialCipher,
    ChannelCredentialMutation, ChannelCredentialStatus, ChannelTargetError, ChannelTargetValidator,
    CredentialCipherError, RouteScopeUpdate, StoredChannelCredential, channel_origin,
    validate_channel_api_key, validate_credential_label, validate_page,
};
use crate::domain::{
    asset::{
        Asset, AssetDefinition, AssetError, AssetKind, ProviderBaseUrl, ProviderModelDefinition,
        validate_asset_name, validate_channel_definition, validate_route_definition,
    },
    identity::{ManagementRole, Principal},
};

#[derive(Clone)]
pub(crate) struct AssetService {
    store: Arc<dyn AssetStore>,
    notifier: Arc<dyn AssetChangeNotifier>,
    target_validator: Arc<dyn ChannelTargetValidator>,
    credential_cipher: Arc<dyn ChannelCredentialCipher>,
}

struct ChannelPreflight {
    channel: Asset,
    provider: Asset,
}

impl AssetService {
    pub(crate) const fn new(
        store: Arc<dyn AssetStore>,
        notifier: Arc<dyn AssetChangeNotifier>,
        target_validator: Arc<dyn ChannelTargetValidator>,
        credential_cipher: Arc<dyn ChannelCredentialCipher>,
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
        if kind != AssetKind::Route && (query.model_id.is_some() || query.group_id.is_some()) {
            return Err(AssetApplicationError::InvalidQuery);
        }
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

    pub(crate) async fn route_group_name(
        &self,
        principal: &Principal,
        group_id: Uuid,
    ) -> Result<Option<String>, AssetApplicationError> {
        require_reader(principal)?;
        self.store.route_group_name(group_id).await
    }

    pub(crate) async fn create_asset(
        &self,
        principal: &Principal,
        kind: AssetKind,
        name: String,
        mut definition: AssetDefinition,
        tenant_id: Option<Uuid>,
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
        normalize_channel_model_identities(&mut definition, None)?;
        definition.validate()?;
        let targets = self.preflight_targets(&definition).await?;
        let mut transaction = self.store.begin_asset_create(kind).await?;
        transaction.lock_change().await?;
        let context = audit_context(principal, request_id);
        let asset = transaction
            .create_asset(context, tenant_id, name, definition)
            .await?;
        self.validate_references(&mut *transaction, &asset, &targets)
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
        name: Option<String>,
        definition: AssetDefinition,
        request_id: String,
    ) -> Result<AssetMutation, AssetApplicationError> {
        self.update_asset_inner(
            principal,
            kind,
            id,
            name,
            definition,
            Vec::new(),
            RouteScopeUpdate::Unspecified { priority: None },
            request_id,
        )
        .await
    }

    pub(crate) async fn update_route(
        &self,
        principal: &Principal,
        id: Uuid,
        definition: AssetDefinition,
        scope: RouteScopeUpdate,
        request_id: String,
    ) -> Result<AssetMutation, AssetApplicationError> {
        self.update_asset_inner(
            principal,
            AssetKind::Route,
            id,
            None,
            definition,
            Vec::new(),
            scope,
            request_id,
        )
        .await
    }

    pub(crate) async fn update_channel(
        &self,
        principal: &Principal,
        id: Uuid,
        definition: AssetDefinition,
        provider_model_additions: Vec<ProviderModelDefinition>,
        request_id: String,
    ) -> Result<AssetMutation, AssetApplicationError> {
        self.update_asset_inner(
            principal,
            AssetKind::Channel,
            id,
            None,
            definition,
            provider_model_additions,
            RouteScopeUpdate::Unspecified { priority: None },
            request_id,
        )
        .await
    }

    #[allow(clippy::too_many_arguments)]
    async fn update_asset_inner(
        &self,
        principal: &Principal,
        kind: AssetKind,
        id: Uuid,
        name: Option<String>,
        mut definition: AssetDefinition,
        provider_model_additions: Vec<ProviderModelDefinition>,
        route_scope: RouteScopeUpdate,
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
        if let (AssetDefinition::Route(route), AssetDefinition::Route(existing)) =
            (&mut definition, &preflight_asset.definition)
        {
            match route_scope {
                RouteScopeUpdate::Unspecified { priority: Some(_) } => {
                    return Err(AssetError::InvalidRouteScope.into());
                }
                RouteScopeUpdate::Unspecified { .. } if existing.group_id.is_some() => {
                    return Err(AssetError::InvalidRouteScope.into());
                }
                RouteScopeUpdate::Unspecified { .. } => {
                    route.group_id = None;
                    route.priority = None;
                }
                RouteScopeUpdate::Explicit { group_id, priority } => {
                    route.group_id = group_id;
                    route.priority = priority;
                }
            }
        }
        normalize_provider_model_identities(&mut definition, Some(&preflight_asset))?;
        normalize_channel_model_identities(&mut definition, Some(&preflight_asset))?;
        definition.validate()?;
        let provider_preflight = if provider_model_additions.is_empty() {
            None
        } else {
            let AssetDefinition::Channel(channel) = &definition else {
                return Err(AssetError::DefinitionKindMismatch {
                    expected: AssetKind::Channel,
                    actual: definition.kind(),
                }
                .into());
            };
            let provider = self
                .store
                .asset_detail(AssetKind::Provider, channel.provider_id)
                .await?
                .ok_or(AssetApplicationError::NotFound)?;
            if provider.tenant != preflight_asset.tenant {
                return Err(AssetError::AssetTenantMismatch {
                    asset_id: provider.id,
                }
                .into());
            }
            let (provider_definition, addition_ids) =
                provider_with_additions(&provider, provider_model_additions)?;
            if let Some(provider_model_id) = addition_ids.into_iter().find(|provider_model_id| {
                !channel
                    .models
                    .iter()
                    .any(|model| model.provider_model_id == *provider_model_id)
            }) {
                return Err(
                    AssetError::ProviderModelAdditionNotReferenced { provider_model_id }.into(),
                );
            }
            let mut candidate = provider.clone();
            let plan = candidate.update(None, provider_definition, OffsetDateTime::now_utc())?;
            Some((provider, plan))
        };
        let mut preflight_candidate = preflight_asset.clone();
        let preflight_plan = preflight_candidate.update(
            name.clone(),
            definition.clone(),
            OffsetDateTime::now_utc(),
        )?;
        let targets = self.preflight_targets(&preflight_plan.definition).await?;

        let mut transaction = self.store.begin_asset_write(kind, id).await?;
        transaction.lock_change().await?;
        let mut asset = transaction
            .asset()
            .await?
            .ok_or(AssetApplicationError::NotFound)?;
        if asset.definition != preflight_asset.definition || asset.name != preflight_asset.name {
            return Err(AssetApplicationError::Conflict);
        }
        let plan = asset.update(name, definition, OffsetDateTime::now_utc())?;
        if plan.definition != preflight_plan.definition {
            return Err(AssetApplicationError::Conflict);
        }
        match (&preflight_asset.definition, &plan.definition) {
            (AssetDefinition::Provider(previous), AssetDefinition::Provider(current))
                if channel_origin(&previous.base_url) != channel_origin(&current.base_url)
                    && transaction.provider_has_enabled_credentials(id).await? =>
            {
                return Err(AssetApplicationError::CredentialRequiredForOriginChange);
            }
            (AssetDefinition::Channel(previous), AssetDefinition::Channel(current))
                if previous.provider_id != current.provider_id =>
            {
                let previous_provider = transaction
                    .asset_by_id(AssetKind::Provider, previous.provider_id)
                    .await?
                    .ok_or(AssetApplicationError::NotFound)?;
                let current_provider = transaction
                    .asset_by_id(AssetKind::Provider, current.provider_id)
                    .await?
                    .ok_or(AssetApplicationError::NotFound)?;
                if provider_origin_value(&previous_provider)?
                    != provider_origin_value(&current_provider)?
                    && transaction.channel_has_enabled_credentials(id).await?
                {
                    return Err(AssetApplicationError::CredentialRequiredForOriginChange);
                }
            }
            _ => {}
        }
        let context = audit_context(principal, request_id);
        let changed = plan.changed;
        let mut provider_changed = false;
        if let Some((preflight_provider, preflight_provider_plan)) = provider_preflight {
            let mut provider = transaction
                .asset_by_id(AssetKind::Provider, preflight_provider.id)
                .await?
                .ok_or(AssetApplicationError::NotFound)?;
            if provider.definition != preflight_provider.definition
                || provider.name != preflight_provider.name
                || provider.disabled_at != preflight_provider.disabled_at
            {
                return Err(AssetApplicationError::Conflict);
            }
            if provider.disabled_at.is_some() {
                return Err(AssetError::DisabledAssetReference {
                    asset_id: provider.id,
                }
                .into());
            }
            let provider_plan = provider.update(
                None,
                preflight_provider_plan.definition.clone(),
                OffsetDateTime::now_utc(),
            )?;
            if provider_plan.definition != preflight_provider_plan.definition {
                return Err(AssetApplicationError::Conflict);
            }
            provider_changed = provider_plan.changed;
            if provider_changed {
                transaction
                    .apply_update(provider.id, context.clone(), provider_plan)
                    .await?;
            }
        }
        if changed {
            asset = transaction.apply_update(asset.id, context, plan).await?;
        }
        self.validate_references(&mut *transaction, &asset, &targets)
            .await?;
        transaction.commit().await?;
        if changed || provider_changed {
            self.notify();
        }
        Ok(AssetMutation {
            asset,
            changed: changed || provider_changed,
        })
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

    pub(crate) async fn channel_credentials(
        &self,
        principal: &Principal,
        channel_id: Uuid,
    ) -> Result<Vec<ChannelCredentialStatus>, AssetApplicationError> {
        require_reader(principal)?;
        self.store
            .asset_detail(AssetKind::Channel, channel_id)
            .await?
            .ok_or(AssetApplicationError::NotFound)?;
        let credentials = self.store.channel_credentials(channel_id).await?;
        Ok(credentials
            .iter()
            .map(StoredChannelCredential::status)
            .collect())
    }

    pub(crate) async fn create_channel_credential(
        &self,
        principal: &Principal,
        channel_id: Uuid,
        label: String,
        api_key: String,
        request_id: String,
    ) -> Result<ChannelCredentialMutation, AssetApplicationError> {
        require_administrator(principal)?;
        validate_credential_label(&label).map_err(AssetApplicationError::InvalidDefinition)?;
        validate_channel_api_key(&api_key).map_err(AssetApplicationError::InvalidDefinition)?;
        let channel = self
            .store
            .asset_detail(AssetKind::Channel, channel_id)
            .await?
            .ok_or(AssetApplicationError::NotFound)?;
        let provider_id = channel_provider_id(&channel)?;
        let provider = self
            .store
            .asset_detail(AssetKind::Provider, provider_id)
            .await?
            .ok_or(AssetApplicationError::NotFound)?;
        let origin = provider_origin_value(&provider)?;
        let credential = self
            .credential_cipher
            .seal(&channel.name, &label, &origin, &api_key)
            .map_err(map_credential_cipher_error)?;

        let mut transaction = self
            .store
            .begin_asset_write(AssetKind::Channel, channel_id)
            .await?;
        transaction.lock_change().await?;
        let current = transaction
            .asset()
            .await?
            .ok_or(AssetApplicationError::NotFound)?;
        if current.definition != channel.definition {
            return Err(AssetApplicationError::Conflict);
        }
        let current_provider = transaction
            .asset_by_id(AssetKind::Provider, provider_id)
            .await?
            .ok_or(AssetApplicationError::NotFound)?;
        if current_provider.definition != provider.definition {
            return Err(AssetApplicationError::Conflict);
        }
        let stored = transaction
            .insert_channel_credential(
                audit_context(principal, request_id),
                channel_id,
                label,
                credential,
            )
            .await?;
        transaction.commit().await?;
        self.notify();
        Ok(ChannelCredentialMutation {
            credential: stored.status(),
            changed: true,
        })
    }

    pub(crate) async fn rotate_channel_credential(
        &self,
        principal: &Principal,
        channel_id: Uuid,
        credential_id: Uuid,
        api_key: String,
        request_id: String,
    ) -> Result<ChannelCredentialMutation, AssetApplicationError> {
        require_administrator(principal)?;
        validate_channel_api_key(&api_key).map_err(AssetApplicationError::InvalidDefinition)?;
        let channel = self
            .store
            .asset_detail(AssetKind::Channel, channel_id)
            .await?
            .ok_or(AssetApplicationError::NotFound)?;
        let provider_id = channel_provider_id(&channel)?;
        let provider = self
            .store
            .asset_detail(AssetKind::Provider, provider_id)
            .await?
            .ok_or(AssetApplicationError::NotFound)?;
        let origin = provider_origin_value(&provider)?;
        let existing = self
            .store
            .channel_credential(channel_id, credential_id)
            .await?
            .ok_or(AssetApplicationError::NotFound)?;
        let label = existing.label;
        let credential = self
            .credential_cipher
            .seal(&channel.name, &label, &origin, &api_key)
            .map_err(map_credential_cipher_error)?;

        let mut transaction = self
            .store
            .begin_asset_write(AssetKind::Channel, channel_id)
            .await?;
        transaction.lock_change().await?;
        let current = transaction
            .asset()
            .await?
            .ok_or(AssetApplicationError::NotFound)?;
        if current.definition != channel.definition {
            return Err(AssetApplicationError::Conflict);
        }
        let current_provider = transaction
            .asset_by_id(AssetKind::Provider, provider_id)
            .await?
            .ok_or(AssetApplicationError::NotFound)?;
        if current_provider.definition != provider.definition {
            return Err(AssetApplicationError::Conflict);
        }
        let stored = transaction
            .rotate_channel_credential(
                audit_context(principal, request_id),
                channel_id,
                credential_id,
                label,
                credential,
            )
            .await?;
        transaction.commit().await?;
        self.notify();
        Ok(ChannelCredentialMutation {
            credential: stored.status(),
            changed: true,
        })
    }

    pub(crate) async fn disable_channel_credential(
        &self,
        principal: &Principal,
        channel_id: Uuid,
        credential_id: Uuid,
        request_id: String,
    ) -> Result<ChannelCredentialMutation, AssetApplicationError> {
        require_administrator(principal)?;
        let mut transaction = self
            .store
            .begin_asset_write(AssetKind::Channel, channel_id)
            .await?;
        transaction.lock_change().await?;
        transaction
            .asset()
            .await?
            .ok_or(AssetApplicationError::NotFound)?;
        let existing = transaction
            .channel_credential(channel_id, credential_id)
            .await?
            .ok_or(AssetApplicationError::NotFound)?;
        if !existing.enabled() {
            return Ok(ChannelCredentialMutation {
                credential: existing.status(),
                changed: false,
            });
        }
        let stored = transaction
            .disable_channel_credential(
                audit_context(principal, request_id),
                channel_id,
                credential_id,
            )
            .await?;
        transaction.commit().await?;
        self.notify();
        Ok(ChannelCredentialMutation {
            credential: stored.status(),
            changed: true,
        })
    }

    async fn preflight_targets(
        &self,
        definition: &AssetDefinition,
    ) -> Result<BTreeMap<Uuid, ChannelPreflight>, AssetApplicationError> {
        let mut targets = BTreeMap::new();
        match definition {
            AssetDefinition::Provider(provider) => {
                self.validate_target(&provider.base_url).await?;
            }
            AssetDefinition::Channel(channel) => {
                if let Some(provider) = self
                    .store
                    .asset_detail(AssetKind::Provider, channel.provider_id)
                    .await?
                {
                    let AssetDefinition::Provider(provider) = &provider.definition else {
                        return Err(AssetApplicationError::StoreUnavailable);
                    };
                    self.validate_target(&provider.base_url).await?;
                }
            }
            AssetDefinition::Route(route) => {
                for candidate in &route.candidates {
                    let channel = self
                        .store
                        .asset_detail(AssetKind::Channel, candidate.channel_id)
                        .await?;
                    let Some(channel) = channel else {
                        continue;
                    };
                    let AssetDefinition::Channel(channel_definition) = &channel.definition else {
                        return Err(AssetApplicationError::StoreUnavailable);
                    };
                    let provider = self
                        .store
                        .asset_detail(AssetKind::Provider, channel_definition.provider_id)
                        .await?;
                    if let Some(provider) = &provider {
                        let AssetDefinition::Provider(provider_definition) = &provider.definition
                        else {
                            return Err(AssetApplicationError::StoreUnavailable);
                        };
                        self.validate_target(&provider_definition.base_url).await?;
                        targets.insert(
                            candidate.channel_id,
                            ChannelPreflight {
                                channel,
                                provider: provider.clone(),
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
        transaction: &mut dyn AssetWriteTransaction,
        asset: &Asset,
        targets: &BTreeMap<Uuid, ChannelPreflight>,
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
            AssetDefinition::Channel(channel) => {
                let provider = transaction
                    .asset_by_id(AssetKind::Provider, channel.provider_id)
                    .await?;
                validate_channel_definition(&asset.tenant, asset, provider.as_ref())?;
                let in_use = transaction.channel_models_in_use(asset.id).await?;
                if let Some(channel_model_id) = in_use.into_iter().find(|channel_model_id| {
                    channel
                        .model(*channel_model_id)
                        .is_none_or(|model| model.disabled)
                }) {
                    return Err(AssetError::ChannelModelInUse {
                        channel_id: asset.id,
                        channel_model_id,
                    }
                    .into());
                }
            }
            AssetDefinition::Route(route) => {
                if let Some(group_id) = route.group_id
                    && !transaction
                        .user_group_exists(group_id, &asset.tenant)
                        .await?
                {
                    return Err(AssetError::MissingRouteGroup { group_id }.into());
                }
                let model = transaction
                    .asset_by_id(AssetKind::Model, route.model_id)
                    .await?;
                let mut channels = Vec::with_capacity(route.candidates.len());
                let mut providers = Vec::with_capacity(route.candidates.len());
                for candidate in &route.candidates {
                    let channel = transaction
                        .asset_by_id(AssetKind::Channel, candidate.channel_id)
                        .await?;
                    let provider_id = channel.as_ref().and_then(|channel| {
                        if let AssetDefinition::Channel(definition) = &channel.definition {
                            Some(definition.provider_id)
                        } else {
                            None
                        }
                    });
                    let provider = match provider_id {
                        Some(provider_id) => {
                            transaction
                                .asset_by_id(AssetKind::Provider, provider_id)
                                .await?
                        }
                        None => None,
                    };
                    if let Some(expected) = targets.get(&candidate.channel_id) {
                        let current_channel = channel.as_ref().map(|asset| &asset.definition);
                        let current_provider = provider.as_ref().map(|asset| &asset.definition);
                        if current_channel != Some(&expected.channel.definition)
                            || current_provider != Some(&expected.provider.definition)
                        {
                            return Err(AssetApplicationError::Conflict);
                        }
                    }
                    channels.push(channel);
                    providers.push(provider);
                }
                let another_route = transaction
                    .another_enabled_route_exists(route.model_id, route.group_id, asset.id)
                    .await?;
                let another_priority = match route.priority {
                    Some(priority) => {
                        transaction
                            .another_enabled_route_priority_exists(
                                route.model_id,
                                priority,
                                asset.id,
                            )
                            .await?
                    }
                    None => false,
                };
                let channel_refs = channels.iter().map(Option::as_ref).collect::<Vec<_>>();
                let provider_refs = providers.iter().map(Option::as_ref).collect::<Vec<_>>();
                validate_route_definition(
                    &asset.tenant,
                    asset,
                    model.as_ref(),
                    &channel_refs,
                    &provider_refs,
                    another_route,
                    another_priority,
                )?;
            }
            AssetDefinition::Model(_) => {}
        }
        Ok(())
    }

    async fn validate_target(&self, target: &ProviderBaseUrl) -> Result<(), AssetApplicationError> {
        self.target_validator
            .validate(target)
            .await
            .map_err(|error| match error {
                ChannelTargetError::Rejected => AssetApplicationError::TargetRejected,
                ChannelTargetError::Unavailable => {
                    AssetApplicationError::TargetValidationUnavailable
                }
            })
    }

    fn notify(&self) {
        if self.notifier.notify().is_err() {
            tracing::warn!("asset change committed but local refresh notification failed");
        }
    }
}

fn provider_with_additions(
    provider: &Asset,
    additions: Vec<ProviderModelDefinition>,
) -> Result<(AssetDefinition, Vec<Uuid>), AssetApplicationError> {
    let AssetDefinition::Provider(existing) = &provider.definition else {
        return Err(AssetApplicationError::StoreUnavailable);
    };
    let existing_count = existing.models.len();
    let mut definition = existing.clone();
    definition.models.extend(additions);
    let mut definition = AssetDefinition::Provider(definition);
    normalize_provider_model_identities(&mut definition, Some(provider))?;
    let AssetDefinition::Provider(mut normalized) = definition else {
        return Err(AssetApplicationError::StoreUnavailable);
    };
    let requested = normalized.models.split_off(existing_count);
    let addition_ids = requested
        .iter()
        .map(|model| model.provider_model_id)
        .collect();
    for addition in requested {
        if let Some(current) = normalized.models.iter().find(|current| {
            current.provider_model_id == addition.provider_model_id
                || current.upstream_model == addition.upstream_model
        }) {
            let equivalent = ProviderModelDefinition {
                position: current.position,
                ..addition
            };
            if current == &equivalent {
                continue;
            }
            return Err(AssetError::ProviderModelIdentityConflict {
                provider_model_id: equivalent.provider_model_id,
            }
            .into());
        }
        normalized.models.push(addition);
    }
    for (index, model) in normalized.models.iter_mut().enumerate() {
        model.position = u32::try_from(index).map_err(|_| {
            AssetApplicationError::InvalidDefinition(AssetError::TooManyProviderModels)
        })?;
    }
    let definition = AssetDefinition::Provider(normalized);
    definition.validate()?;
    Ok((definition, addition_ids))
}

fn channel_provider_id(channel: &Asset) -> Result<Uuid, AssetApplicationError> {
    let AssetDefinition::Channel(channel) = &channel.definition else {
        return Err(AssetApplicationError::StoreUnavailable);
    };
    Ok(channel.provider_id)
}

fn provider_origin_value(provider: &Asset) -> Result<String, AssetApplicationError> {
    let AssetDefinition::Provider(provider) = &provider.definition else {
        return Err(AssetApplicationError::StoreUnavailable);
    };
    Ok(channel_origin(&provider.base_url))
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

fn normalize_channel_model_identities(
    definition: &mut AssetDefinition,
    asset: Option<&Asset>,
) -> Result<(), AssetApplicationError> {
    let AssetDefinition::Channel(channel) = definition else {
        return Ok(());
    };
    let mut existing_ids = BTreeMap::new();
    let mut existing_provider_models = BTreeMap::new();
    if let Some(asset) = asset {
        let AssetDefinition::Channel(existing) = &asset.definition else {
            return Err(AssetApplicationError::StoreUnavailable);
        };
        for model in &existing.models {
            existing_ids.insert(model.channel_model_id, model.provider_model_id);
            existing_provider_models.insert(model.provider_model_id, model.channel_model_id);
        }
    }
    let provider_changed = asset.is_some_and(|asset| {
        matches!(&asset.definition, AssetDefinition::Channel(existing) if existing.provider_id != channel.provider_id)
    });
    for model in &mut channel.models {
        if model.channel_model_id.is_nil() {
            model.channel_model_id = existing_provider_models
                .get(&model.provider_model_id)
                .copied()
                .unwrap_or_else(Uuid::new_v4);
        } else if let Some(existing_provider_model) = existing_ids.get(&model.channel_model_id) {
            if *existing_provider_model != model.provider_model_id && !provider_changed {
                return Err(AssetError::ChannelModelProviderModelImmutable {
                    channel_model_id: model.channel_model_id,
                }
                .into());
            }
        } else {
            return Err(AssetError::ChannelModelIdentityConflict {
                channel_model_id: model.channel_model_id,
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
    use super::*;
    use crate::domain::asset::{ChannelDefinition, ChannelModelDefinition};

    fn channel_asset(provider_model_id: Uuid, channel_model_id: Uuid) -> Asset {
        Asset::create(
            Uuid::new_v4(),
            "default".to_owned(),
            AssetKind::Channel,
            "primary-channel".to_owned(),
            AssetDefinition::Channel(ChannelDefinition {
                provider_id: Uuid::new_v4(),
                account_label: None,
                plan_label: None,
                models: vec![ChannelModelDefinition {
                    channel_model_id,
                    provider_model_id,
                    upstream_model: "upstream-chat".to_owned(),
                    disabled: false,
                    position: 0,
                }],
            }),
            OffsetDateTime::UNIX_EPOCH,
        )
        .expect("channel asset")
    }

    #[test]
    fn channel_model_identity_is_stable_and_provider_model_binding_is_immutable() {
        let provider_model_id = Uuid::new_v4();
        let channel_model_id = Uuid::new_v4();
        let existing = channel_asset(provider_model_id, channel_model_id);
        let AssetDefinition::Channel(existing_definition) = &existing.definition else {
            unreachable!()
        };

        let mut reused = existing_definition.clone();
        reused.models[0].channel_model_id = Uuid::nil();
        let mut wrapped = AssetDefinition::Channel(reused);
        normalize_channel_model_identities(&mut wrapped, Some(&existing))
            .expect("reuse identity for the same provider model");
        let AssetDefinition::Channel(reused) = wrapped else {
            unreachable!()
        };
        assert_eq!(reused.models[0].channel_model_id, channel_model_id);

        let mut changed_binding = existing_definition.clone();
        changed_binding.models[0].provider_model_id = Uuid::new_v4();
        let mut wrapped = AssetDefinition::Channel(changed_binding);
        assert!(matches!(
            normalize_channel_model_identities(&mut wrapped, Some(&existing)),
            Err(AssetApplicationError::InvalidDefinition(
                AssetError::ChannelModelProviderModelImmutable { channel_model_id }
            )) if channel_model_id == existing_definition.models[0].channel_model_id
        ));

        let mut unknown_identity = existing_definition.clone();
        unknown_identity.models[0].channel_model_id = Uuid::new_v4();
        let mut wrapped = AssetDefinition::Channel(unknown_identity);
        assert!(matches!(
            normalize_channel_model_identities(&mut wrapped, Some(&existing)),
            Err(AssetApplicationError::InvalidDefinition(
                AssetError::ChannelModelIdentityConflict { .. }
            ))
        ));

        let mut fresh = existing_definition.clone();
        fresh.models[0].channel_model_id = Uuid::nil();
        fresh.models[0].provider_model_id = Uuid::new_v4();
        let mut wrapped = AssetDefinition::Channel(fresh);
        normalize_channel_model_identities(&mut wrapped, Some(&existing))
            .expect("assign a new identity for a different provider model");
        let AssetDefinition::Channel(fresh) = wrapped else {
            unreachable!()
        };
        assert_ne!(fresh.models[0].channel_model_id, channel_model_id);
        assert!(!fresh.models[0].channel_model_id.is_nil());
    }

    #[test]
    fn switching_provider_preserves_channel_model_identity_and_allows_rebinding() {
        let existing = channel_asset(Uuid::new_v4(), Uuid::new_v4());
        let AssetDefinition::Channel(existing_definition) = &existing.definition else {
            unreachable!()
        };
        let channel_model_id = existing_definition.models[0].channel_model_id;
        let replacement_provider_model = Uuid::new_v4();
        let mut changed = existing_definition.clone();
        changed.provider_id = Uuid::new_v4();
        changed.models[0].provider_model_id = replacement_provider_model;
        let mut wrapped = AssetDefinition::Channel(changed);

        normalize_channel_model_identities(&mut wrapped, Some(&existing))
            .expect("provider switch allows an atomic model rebind");

        let AssetDefinition::Channel(changed) = wrapped else {
            unreachable!()
        };
        assert_eq!(changed.models[0].channel_model_id, channel_model_id);
        assert_eq!(
            changed.models[0].provider_model_id,
            replacement_provider_model
        );
    }
}
