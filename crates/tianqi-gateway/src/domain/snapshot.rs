use std::collections::{BTreeMap, BTreeSet};

use uuid::Uuid;

use super::asset::{
    AssetDefinition, AssetError, AssetKind, ChannelDefinition, InputModality, ModelDefinition,
    ProviderBaseUrl, ProviderProtocol, validate_asset_name,
};
use super::pricing::ModelPricing;
use super::{
    mcp::{
        McpRestBaseUrl, McpRestOperationDefinition, McpToolVersionDefinition, validate_mcp_name,
    },
    policy::{McpPolicyRelease, validate_policy_rules},
};

#[derive(Clone, Debug)]
pub(crate) struct SnapshotAsset {
    pub(crate) id: Uuid,
    pub(crate) tenant: String,
    pub(crate) kind: AssetKind,
    pub(crate) name: String,
    pub(crate) disabled: bool,
    pub(crate) definition: AssetDefinition,
}

#[derive(Clone, Debug)]
pub(crate) struct SnapshotData {
    pub(crate) revision: u64,
    pub(crate) assets: Vec<SnapshotAsset>,
    pub(crate) mcp: McpSnapshotData,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct McpSnapshotData {
    pub(crate) rest_apis: Vec<McpSnapshotRestApi>,
    pub(crate) operations: Vec<McpSnapshotOperation>,
    pub(crate) tools: Vec<McpSnapshotTool>,
    pub(crate) tool_versions: Vec<McpSnapshotToolVersion>,
    pub(crate) services: Vec<McpSnapshotService>,
    pub(crate) policy: Option<McpPolicyRelease>,
}

#[derive(Clone, Debug)]
pub(crate) struct McpSnapshotRestApi {
    pub(crate) id: Uuid,
    pub(crate) tenant: String,
    pub(crate) name: String,
    pub(crate) base_url: McpRestBaseUrl,
    pub(crate) disabled: bool,
}

#[derive(Clone, Debug)]
pub(crate) struct McpSnapshotOperation {
    pub(crate) id: Uuid,
    pub(crate) rest_api_id: Uuid,
    pub(crate) definition: McpRestOperationDefinition,
    pub(crate) disabled: bool,
}

#[derive(Clone, Debug)]
pub(crate) struct McpSnapshotTool {
    pub(crate) id: Uuid,
    pub(crate) tenant: String,
    pub(crate) name: String,
    pub(crate) disabled: bool,
}

#[derive(Clone, Debug)]
pub(crate) struct McpSnapshotToolVersion {
    pub(crate) id: Uuid,
    pub(crate) tool_id: Uuid,
    pub(crate) version: u32,
    pub(crate) definition: McpToolVersionDefinition,
    pub(crate) published: bool,
}

#[derive(Clone, Debug)]
pub(crate) struct McpSnapshotExposure {
    pub(crate) public_name: String,
    pub(crate) tool_id: Uuid,
    pub(crate) tool_version_id: Uuid,
}

#[derive(Clone, Debug)]
pub(crate) struct McpSnapshotServiceRelease {
    pub(crate) id: Uuid,
    pub(crate) version: u32,
    pub(crate) published: bool,
    pub(crate) exposures: Vec<McpSnapshotExposure>,
}

#[derive(Clone, Debug)]
pub(crate) struct McpSnapshotService {
    pub(crate) id: Uuid,
    pub(crate) tenant: String,
    pub(crate) name: String,
    pub(crate) disabled: bool,
    pub(crate) current_release: Option<McpSnapshotServiceRelease>,
}

#[derive(Clone, Debug)]
pub(crate) struct SnapshotModel {
    pub(crate) id: Uuid,
    pub(crate) definition: ModelDefinition,
}

#[derive(Clone, Debug)]
pub(crate) struct SnapshotChannel {
    pub(crate) id: Uuid,
    pub(crate) name: String,
    pub(crate) provider_id: Uuid,
    pub(crate) protocol: ProviderProtocol,
    pub(crate) base_url: ProviderBaseUrl,
    pub(crate) definition: ChannelDefinition,
}

#[derive(Clone, Debug)]
pub(crate) struct WeightedChannel {
    pub(crate) channel: SnapshotChannel,
    pub(crate) channel_model_id: Uuid,
    pub(crate) upstream_model: String,
    pub(crate) max_output_tokens: u32,
    pub(crate) max_context_tokens: u32,
    pub(crate) input_modalities: BTreeSet<InputModality>,
    pub(crate) weight: u32,
}

#[derive(Clone, Debug)]
pub(crate) struct SnapshotRoute {
    pub(crate) id: Uuid,
    pub(crate) model_id: Uuid,
    pub(crate) candidates: Vec<WeightedChannel>,
}

#[derive(Clone, Debug)]
pub(crate) struct AssetSnapshot {
    revision: u64,
    models: BTreeMap<String, SnapshotModel>,
    routes: BTreeMap<Uuid, SnapshotRoute>,
    mcp: McpSnapshot,
}

impl AssetSnapshot {
    pub(crate) fn build(data: SnapshotData) -> Result<Self, AssetError> {
        let SnapshotData {
            revision,
            assets: snapshot_assets,
            mcp,
        } = data;
        let mcp = McpSnapshot::build(mcp)?;
        let mut ids = BTreeSet::new();
        let mut assets = BTreeMap::new();
        for asset in &snapshot_assets {
            if asset.id.is_nil()
                || asset.tenant != "default"
                || asset.kind != asset.definition.kind()
                || !ids.insert(asset.id)
            {
                return Err(AssetError::SnapshotCorruption);
            }
            validate_asset_name(asset.kind, &asset.name)
                .and_then(|_| asset.definition.validate())
                .map_err(|_| AssetError::SnapshotCorruption)?;
            assets.insert(asset.id, asset);
        }

        let mut channels = BTreeMap::new();
        for asset in &snapshot_assets {
            if asset.disabled {
                continue;
            }
            match &asset.definition {
                AssetDefinition::Channel(definition) => {
                    let provider = assets
                        .get(&definition.provider_id)
                        .ok_or(AssetError::SnapshotCorruption)?;
                    if provider.kind != AssetKind::Provider || provider.tenant != asset.tenant {
                        return Err(AssetError::SnapshotCorruption);
                    }
                    let AssetDefinition::Provider(provider_definition) = &provider.definition
                    else {
                        return Err(AssetError::SnapshotCorruption);
                    };
                    for model in &definition.models {
                        if provider_definition.model(model.provider_model_id).is_none() {
                            return Err(AssetError::SnapshotCorruption);
                        }
                    }
                    if provider.disabled {
                        continue;
                    }
                    channels.insert(
                        asset.id,
                        SnapshotChannel {
                            id: asset.id,
                            name: asset.name.clone(),
                            provider_id: definition.provider_id,
                            protocol: provider_definition.protocol,
                            base_url: provider_definition.base_url.clone(),
                            definition: definition.clone(),
                        },
                    );
                }
                AssetDefinition::Provider(definition) => {
                    definition
                        .validate()
                        .map_err(|_| AssetError::SnapshotCorruption)?;
                }
                AssetDefinition::Model(_) | AssetDefinition::Route(_) => {}
            }
        }

        let mut models = BTreeMap::new();
        for asset in &snapshot_assets {
            if asset.disabled {
                continue;
            }
            if let AssetDefinition::Model(definition) = &asset.definition {
                let model = SnapshotModel {
                    id: asset.id,
                    definition: definition.clone(),
                };
                if models.insert(asset.name.clone(), model).is_some() {
                    return Err(AssetError::SnapshotCorruption);
                }
            }
        }

        let mut routes = BTreeMap::new();
        for asset in &snapshot_assets {
            let AssetDefinition::Route(route) = &asset.definition else {
                continue;
            };
            if asset.disabled {
                continue;
            }
            let model = assets
                .get(&route.model_id)
                .ok_or(AssetError::SnapshotCorruption)?;
            if model.kind != AssetKind::Model || model.tenant != asset.tenant {
                return Err(AssetError::SnapshotCorruption);
            }
            let mut resolved_candidates = Vec::new();
            for candidate in &route.candidates {
                let channel_asset = assets
                    .get(&candidate.channel_id)
                    .ok_or(AssetError::SnapshotCorruption)?;
                if channel_asset.kind != AssetKind::Channel || channel_asset.tenant != asset.tenant
                {
                    return Err(AssetError::SnapshotCorruption);
                }
                let AssetDefinition::Channel(channel_definition) = &channel_asset.definition else {
                    return Err(AssetError::SnapshotCorruption);
                };
                let provider = assets
                    .get(&channel_definition.provider_id)
                    .ok_or(AssetError::SnapshotCorruption)?;
                if provider.kind != AssetKind::Provider || provider.tenant != asset.tenant {
                    return Err(AssetError::SnapshotCorruption);
                }
                let AssetDefinition::Provider(provider_definition) = &provider.definition else {
                    return Err(AssetError::SnapshotCorruption);
                };
                if channel_asset.disabled || provider.disabled {
                    continue;
                }
                let Some(channel_model_id) = candidate.channel_model_id else {
                    // Legacy routes remain readable but have no usable upstream
                    // binding. Excluding the candidate fails closed without
                    // taking the entire snapshot offline.
                    continue;
                };
                let channel_model = channel_definition
                    .model(channel_model_id)
                    .ok_or(AssetError::SnapshotCorruption)?;
                if channel_model.disabled {
                    continue;
                }
                let provider_model = provider_definition
                    .model(channel_model.provider_model_id)
                    .ok_or(AssetError::SnapshotCorruption)?;
                let channel = channels
                    .get(&candidate.channel_id)
                    .ok_or(AssetError::SnapshotCorruption)?;
                resolved_candidates.push(WeightedChannel {
                    channel: channel.clone(),
                    channel_model_id,
                    upstream_model: channel_model.upstream_model.clone(),
                    max_output_tokens: provider_model.max_output_tokens,
                    max_context_tokens: provider_model.max_context_tokens,
                    input_modalities: provider_model.input_modalities.clone(),
                    weight: candidate.weight,
                });
            }
            if model.disabled || resolved_candidates.is_empty() {
                continue;
            }
            if route.model_id != model.id {
                return Err(AssetError::SnapshotCorruption);
            }
            let snapshot_route = SnapshotRoute {
                id: asset.id,
                model_id: route.model_id,
                candidates: resolved_candidates,
            };
            if routes.insert(route.model_id, snapshot_route).is_some() {
                return Err(AssetError::SnapshotCorruption);
            }
        }
        let snapshot = Self {
            revision,
            models,
            routes,
            mcp,
        };
        snapshot.validate_complete()?;
        Ok(snapshot)
    }

    fn validate_complete(&self) -> Result<(), AssetError> {
        for (name, model) in &self.models {
            if name.is_empty() || model.id.is_nil() {
                return Err(AssetError::SnapshotCorruption);
            }
            model
                .definition
                .validate()
                .map_err(|_| AssetError::SnapshotCorruption)?;
            if let Some(route) = self.routes.get(&model.id) {
                let selection = self
                    .select_route(name, 0)
                    .map_err(|_| AssetError::SnapshotCorruption)?;
                if selection.route_id != route.id
                    || selection.model_id != model.id
                    || !route
                        .candidates
                        .iter()
                        .any(|candidate| candidate.channel.id == selection.channel_id)
                {
                    return Err(AssetError::SnapshotCorruption);
                }
            }
        }
        for (model_id, route) in &self.routes {
            if route.model_id != *model_id || route.id.is_nil() {
                return Err(AssetError::SnapshotCorruption);
            }
            for candidate in &route.candidates {
                candidate
                    .channel
                    .definition
                    .validate()
                    .map_err(|_| AssetError::SnapshotCorruption)?;
                if candidate.weight == 0
                    || candidate
                        .channel
                        .definition
                        .model(candidate.channel_model_id)
                        .is_none()
                {
                    return Err(AssetError::SnapshotCorruption);
                }
            }
        }
        Ok(())
    }

    pub(crate) const fn revision(&self) -> u64 {
        self.revision
    }

    pub(crate) const fn mcp(&self) -> &McpSnapshot {
        &self.mcp
    }

    pub(crate) fn model_target(&self, logical_model: &str) -> Option<ModelTarget> {
        self.models.get(logical_model).map(|model| ModelTarget {
            id: model.id,
            max_context_tokens: model.definition.max_context_tokens,
            max_request_bytes: model.definition.max_request_bytes,
            pricing: model.definition.pricing,
        })
    }

    pub(crate) fn select_route(
        &self,
        logical_model: &str,
        ticket: u64,
    ) -> Result<RouteSelection, SnapshotResolveError> {
        self.select_route_with_modalities(logical_model, ticket, &BTreeSet::new())
    }

    pub(crate) fn select_route_with_modalities(
        &self,
        logical_model: &str,
        ticket: u64,
        required_modalities: &BTreeSet<InputModality>,
    ) -> Result<RouteSelection, SnapshotResolveError> {
        let model = self
            .models
            .get(logical_model)
            .ok_or(SnapshotResolveError::ModelNotFound)?;
        let route = self
            .routes
            .get(&model.id)
            .ok_or(SnapshotResolveError::RouteUnavailable)?;
        let total_weight = route
            .candidates
            .iter()
            .filter(|candidate| candidate.input_modalities.is_superset(required_modalities))
            .try_fold(0_u64, |total, candidate| {
                total.checked_add(u64::from(candidate.weight))
            });
        let total_weight = total_weight.ok_or(SnapshotResolveError::RouteUnavailable)?;
        if total_weight == 0 {
            return Err(if route.candidates.is_empty() {
                SnapshotResolveError::RouteUnavailable
            } else {
                SnapshotResolveError::InputModalityUnavailable
            });
        }
        let selected = ticket % total_weight;
        let mut upper_bound = 0_u64;
        for candidate in route
            .candidates
            .iter()
            .filter(|candidate| candidate.input_modalities.is_superset(required_modalities))
        {
            upper_bound = upper_bound
                .checked_add(u64::from(candidate.weight))
                .ok_or(SnapshotResolveError::RouteUnavailable)?;
            if selected < upper_bound {
                return Ok(RouteSelection {
                    route_id: route.id,
                    model_id: model.id,
                    provider_id: candidate.channel.provider_id,
                    channel_id: candidate.channel.id,
                    channel_name: candidate.channel.name.clone(),
                    channel_model_id: candidate.channel_model_id,
                    protocol: candidate.channel.protocol,
                    base_url: candidate.channel.base_url.clone(),
                    upstream_model: candidate.upstream_model.clone(),
                    max_output_tokens: candidate.max_output_tokens,
                    max_context_tokens: model
                        .definition
                        .max_context_tokens
                        .min(candidate.max_context_tokens),
                });
            }
        }
        Err(SnapshotResolveError::RouteUnavailable)
    }
}

#[derive(Clone, Debug, Default)]
pub(crate) struct McpSnapshot {
    rest_apis: BTreeMap<Uuid, McpSnapshotRestApi>,
    operations: BTreeMap<Uuid, McpSnapshotOperation>,
    tools: BTreeMap<Uuid, McpSnapshotTool>,
    tool_versions: BTreeMap<Uuid, McpSnapshotToolVersion>,
    services: BTreeMap<Uuid, McpSnapshotService>,
    services_by_name: BTreeMap<String, Uuid>,
    policy: Option<McpPolicyRelease>,
}

impl McpSnapshot {
    fn build(data: McpSnapshotData) -> Result<Self, AssetError> {
        let mut rest_apis = BTreeMap::new();
        for api in data.rest_apis {
            if api.id.is_nil()
                || api.tenant != "default"
                || validate_mcp_name(&api.name).is_err()
                || rest_apis.contains_key(&api.id)
            {
                return Err(AssetError::SnapshotCorruption);
            }
            rest_apis.insert(api.id, api);
        }

        let mut operations = BTreeMap::new();
        for operation in data.operations {
            if operation.id.is_nil()
                || operation.definition.validate().is_err()
                || operations.contains_key(&operation.id)
            {
                return Err(AssetError::SnapshotCorruption);
            }
            let api = rest_apis
                .get(&operation.rest_api_id)
                .ok_or(AssetError::SnapshotCorruption)?;
            if api.tenant != "default" {
                return Err(AssetError::SnapshotCorruption);
            }
            operations.insert(operation.id, operation);
        }

        let mut tools = BTreeMap::new();
        for tool in data.tools {
            if tool.id.is_nil()
                || tool.tenant != "default"
                || validate_mcp_name(&tool.name).is_err()
                || tools.contains_key(&tool.id)
            {
                return Err(AssetError::SnapshotCorruption);
            }
            tools.insert(tool.id, tool);
        }

        let mut tool_versions = BTreeMap::new();
        let mut version_keys = BTreeSet::new();
        for version in data.tool_versions {
            if version.id.is_nil()
                || version.version == 0
                || !version_keys.insert((version.tool_id, version.version))
                || version.definition.validate().is_err()
                || !version.definition.effect.is_read_only()
                || tool_versions.contains_key(&version.id)
            {
                return Err(AssetError::SnapshotCorruption);
            }
            if !tools.contains_key(&version.tool_id) {
                return Err(AssetError::SnapshotCorruption);
            }
            let operation = operations
                .get(&version.definition.rest_operation_id)
                .ok_or(AssetError::SnapshotCorruption)?;
            operation
                .definition
                .validate_binding(&version.definition.input_schema)
                .map_err(|_| AssetError::SnapshotCorruption)?;
            tool_versions.insert(version.id, version);
        }

        let mut services = BTreeMap::new();
        let mut services_by_name = BTreeMap::new();
        for service in data.services {
            if service.id.is_nil()
                || service.tenant != "default"
                || validate_mcp_name(&service.name).is_err()
                || services.contains_key(&service.id)
            {
                return Err(AssetError::SnapshotCorruption);
            }
            if let Some(release) = &service.current_release {
                if release.id.is_nil()
                    || release.version == 0
                    || !release.published
                    || release.exposures.is_empty()
                {
                    return Err(AssetError::SnapshotCorruption);
                }
                let mut public_names = BTreeSet::new();
                let mut exposed_tools = BTreeSet::new();
                for exposure in &release.exposures {
                    if validate_mcp_name(&exposure.public_name).is_err()
                        || !public_names.insert(exposure.public_name.clone())
                        || !exposed_tools.insert(exposure.tool_id)
                    {
                        return Err(AssetError::SnapshotCorruption);
                    }
                    let version = tool_versions
                        .get(&exposure.tool_version_id)
                        .ok_or(AssetError::SnapshotCorruption)?;
                    if version.tool_id != exposure.tool_id
                        || !version.published
                        || !tools.contains_key(&exposure.tool_id)
                    {
                        return Err(AssetError::SnapshotCorruption);
                    }
                }
            }
            if services_by_name
                .insert(service.name.clone(), service.id)
                .is_some()
            {
                return Err(AssetError::SnapshotCorruption);
            }
            services.insert(service.id, service);
        }

        if let Some(policy) = &data.policy {
            policy
                .validate()
                .map_err(|_| AssetError::SnapshotCorruption)?;
            validate_policy_rules(&policy.rules).map_err(|_| AssetError::SnapshotCorruption)?;
            for rule in &policy.rules {
                if !services.contains_key(&rule.service_id) {
                    return Err(AssetError::SnapshotCorruption);
                }
                if let Some(tool_version_id) = rule.tool_version_id
                    && !tool_versions.contains_key(&tool_version_id)
                {
                    return Err(AssetError::SnapshotCorruption);
                }
            }
        }

        Ok(Self {
            rest_apis,
            operations,
            tools,
            tool_versions,
            services,
            services_by_name,
            policy: data.policy,
        })
    }

    pub(crate) fn service_by_name(&self, name: &str) -> Option<&McpSnapshotService> {
        self.services_by_name
            .get(name)
            .and_then(|id| self.services.get(id))
    }

    pub(crate) fn tool(&self, id: Uuid) -> Option<&McpSnapshotTool> {
        self.tools.get(&id)
    }

    pub(crate) fn tool_version(&self, id: Uuid) -> Option<&McpSnapshotToolVersion> {
        self.tool_versions.get(&id)
    }

    pub(crate) fn operation(&self, id: Uuid) -> Option<&McpSnapshotOperation> {
        self.operations.get(&id)
    }

    pub(crate) fn rest_api(&self, id: Uuid) -> Option<&McpSnapshotRestApi> {
        self.rest_apis.get(&id)
    }

    pub(crate) fn policy(&self) -> Option<&McpPolicyRelease> {
        self.policy.as_ref()
    }
}

#[derive(Clone, Debug)]
pub(crate) struct RouteSelection {
    pub(crate) route_id: Uuid,
    pub(crate) model_id: Uuid,
    pub(crate) provider_id: Uuid,
    pub(crate) channel_id: Uuid,
    pub(crate) channel_name: String,
    pub(crate) channel_model_id: Uuid,
    pub(crate) protocol: super::asset::ProviderProtocol,
    pub(crate) base_url: ProviderBaseUrl,
    pub(crate) upstream_model: String,
    pub(crate) max_output_tokens: u32,
    pub(crate) max_context_tokens: u32,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct ModelTarget {
    pub(crate) id: Uuid,
    pub(crate) max_context_tokens: u32,
    pub(crate) max_request_bytes: u32,
    pub(crate) pricing: ModelPricing,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, thiserror::Error)]
pub(crate) enum SnapshotResolveError {
    #[error("the logical model is not present in the active snapshot")]
    ModelNotFound,
    #[error("the logical model has no active route candidates")]
    RouteUnavailable,
    #[error("no active route candidate supports the required input modalities")]
    InputModalityUnavailable,
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;
    use crate::domain::asset::{
        AssetDefinition, ChannelModelDefinition, InputModality, ProviderBaseUrl,
        ProviderDefinition, ProviderModelDefinition, ProviderProtocol, RouteCandidate,
        RouteDefinition,
    };

    fn asset(id: Uuid, kind: AssetKind, name: &str, definition: AssetDefinition) -> SnapshotAsset {
        SnapshotAsset {
            id,
            tenant: "default".to_owned(),
            kind,
            name: name.to_owned(),
            disabled: false,
            definition,
        }
    }

    fn model(id: Uuid) -> SnapshotAsset {
        asset(
            id,
            AssetKind::Model,
            "chat-default",
            AssetDefinition::Model(ModelDefinition {
                display_name: None,
                max_context_tokens: 32_000,
                max_request_bytes: 1024,
                pricing: ModelPricing {
                    currency: super::super::pricing::Currency::Cny,
                    input: 1_000_000,
                    output: 1_000_000,
                    cache_creation_input: 0,
                    cache_read_input: 0,
                },
            }),
        )
    }

    fn provider(id: Uuid, model_id: Uuid) -> SnapshotAsset {
        provider_with_modalities(id, model_id, BTreeSet::from([InputModality::Text]))
    }

    fn provider_with_modalities(
        id: Uuid,
        model_id: Uuid,
        input_modalities: BTreeSet<InputModality>,
    ) -> SnapshotAsset {
        asset(
            id,
            AssetKind::Provider,
            "provider",
            AssetDefinition::Provider(ProviderDefinition {
                display_name: None,
                protocol: ProviderProtocol::AnthropicMessages,
                base_url: ProviderBaseUrl::parse("https://provider.example.com")
                    .expect("valid URL"),
                models: vec![ProviderModelDefinition {
                    provider_model_id: model_id,
                    upstream_model: "upstream-chat".to_owned(),
                    display_name: None,
                    max_context_tokens: 32_000,
                    max_output_tokens: 8_000,
                    input_modalities,
                    reasoning: None,
                    position: 0,
                }],
            }),
        )
    }

    fn channel(
        id: Uuid,
        provider_id: Uuid,
        provider_model_id: Uuid,
        channel_model_id: Uuid,
    ) -> SnapshotAsset {
        asset(
            id,
            AssetKind::Channel,
            "primary-channel",
            AssetDefinition::Channel(ChannelDefinition {
                provider_id,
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
        )
    }

    #[test]
    fn weighted_selection_is_deterministic_and_image_requests_use_capable_candidates() {
        let model_id = Uuid::new_v4();
        let first_provider = Uuid::new_v4();
        let second_provider = Uuid::new_v4();
        let first_channel = Uuid::new_v4();
        let second_channel = Uuid::new_v4();
        let first_provider_model = Uuid::new_v4();
        let second_provider_model = Uuid::new_v4();
        let first_channel_model = Uuid::new_v4();
        let second_channel_model = Uuid::new_v4();
        let route = asset(
            Uuid::new_v4(),
            AssetKind::Route,
            "chat-route",
            AssetDefinition::Route(RouteDefinition {
                model_id,
                candidates: vec![
                    RouteCandidate {
                        channel_id: first_channel,
                        channel_model_id: Some(first_channel_model),
                        weight: 1,
                    },
                    RouteCandidate {
                        channel_id: second_channel,
                        channel_model_id: Some(second_channel_model),
                        weight: 2,
                    },
                ],
            }),
        );
        let snapshot = AssetSnapshot::build(SnapshotData {
            revision: 7,
            assets: vec![
                model(model_id),
                provider(first_provider, first_provider_model),
                provider_with_modalities(
                    second_provider,
                    second_provider_model,
                    BTreeSet::from([InputModality::Text, InputModality::Image]),
                ),
                channel(
                    first_channel,
                    first_provider,
                    first_provider_model,
                    first_channel_model,
                ),
                channel(
                    second_channel,
                    second_provider,
                    second_provider_model,
                    second_channel_model,
                ),
                route,
            ],
            mcp: McpSnapshotData::default(),
        })
        .expect("valid snapshot");
        assert_eq!(snapshot.revision(), 7);
        let first = snapshot.select_route("chat-default", 0).expect("route");
        assert_eq!(first.channel_id, first_channel);
        assert_eq!(first.channel_model_id, first_channel_model);
        assert_eq!(first.upstream_model, "upstream-chat");
        let second = snapshot.select_route("chat-default", 1).expect("route");
        assert_eq!(second.channel_id, second_channel);
        assert_eq!(second.channel_model_id, second_channel_model);
        assert_eq!(
            snapshot
                .select_route("chat-default", 2)
                .expect("route")
                .channel_id,
            second_channel
        );
        for ticket in 0..3 {
            let selected = snapshot
                .select_route_with_modalities(
                    "chat-default",
                    ticket,
                    &BTreeSet::from([InputModality::Image]),
                )
                .expect("image-capable route");
            assert_eq!(selected.channel_id, second_channel);
            assert_eq!(selected.channel_model_id, second_channel_model);
        }
    }

    #[test]
    fn modality_mismatch_is_distinct_from_a_missing_route() {
        let model_id = Uuid::new_v4();
        let provider_id = Uuid::new_v4();
        let provider_model_id = Uuid::new_v4();
        let channel_id = Uuid::new_v4();
        let channel_model_id = Uuid::new_v4();
        let route = asset(
            Uuid::new_v4(),
            AssetKind::Route,
            "chat-route",
            AssetDefinition::Route(RouteDefinition {
                model_id,
                candidates: vec![RouteCandidate {
                    channel_id,
                    channel_model_id: Some(channel_model_id),
                    weight: 1,
                }],
            }),
        );
        let snapshot = AssetSnapshot::build(SnapshotData {
            revision: 8,
            assets: vec![
                model(model_id),
                provider(provider_id, provider_model_id),
                channel(channel_id, provider_id, provider_model_id, channel_model_id),
                route,
            ],
            mcp: McpSnapshotData::default(),
        })
        .expect("valid text-only snapshot");
        assert_eq!(
            snapshot
                .select_route_with_modalities(
                    "chat-default",
                    0,
                    &BTreeSet::from([InputModality::Image]),
                )
                .err(),
            Some(SnapshotResolveError::InputModalityUnavailable)
        );
        assert!(
            snapshot
                .select_route_with_modalities(
                    "chat-default",
                    0,
                    &BTreeSet::from([InputModality::Text]),
                )
                .is_ok()
        );
    }

    #[test]
    fn unbound_legacy_route_candidates_are_unavailable_without_corrupting_the_snapshot() {
        let model_id = Uuid::new_v4();
        let provider_id = Uuid::new_v4();
        let provider_model_id = Uuid::new_v4();
        let channel_id = Uuid::new_v4();
        let channel_model_id = Uuid::new_v4();
        let route = asset(
            Uuid::new_v4(),
            AssetKind::Route,
            "legacy-route",
            AssetDefinition::Route(RouteDefinition {
                model_id,
                candidates: vec![RouteCandidate {
                    channel_id,
                    channel_model_id: None,
                    weight: 1,
                }],
            }),
        );
        let mut disabled = channel(channel_id, provider_id, provider_model_id, channel_model_id);
        disabled.disabled = false;
        let snapshot = AssetSnapshot::build(SnapshotData {
            revision: 10,
            assets: vec![
                model(model_id),
                provider(provider_id, provider_model_id),
                disabled,
                route,
            ],
            mcp: McpSnapshotData::default(),
        })
        .expect("legacy route does not take the whole snapshot offline");
        assert_eq!(
            snapshot.select_route("chat-default", 0).err(),
            Some(SnapshotResolveError::RouteUnavailable)
        );
    }

    #[test]
    fn dangling_references_reject_the_whole_snapshot() {
        let model_id = Uuid::new_v4();
        let route = asset(
            Uuid::new_v4(),
            AssetKind::Route,
            "broken-route",
            AssetDefinition::Route(RouteDefinition {
                model_id,
                candidates: vec![RouteCandidate {
                    channel_id: Uuid::new_v4(),
                    channel_model_id: None,
                    weight: 1,
                }],
            }),
        );
        assert_eq!(
            AssetSnapshot::build(SnapshotData {
                revision: 9,
                assets: vec![model(model_id), route],
                mcp: McpSnapshotData::default(),
            })
            .err(),
            Some(AssetError::SnapshotCorruption)
        );
    }

    #[test]
    fn disabled_channels_are_excluded_without_taking_the_snapshot_offline() {
        let model_id = Uuid::new_v4();
        let provider_id = Uuid::new_v4();
        let provider_model_id = Uuid::new_v4();
        let channel_id = Uuid::new_v4();
        let channel_model_id = Uuid::new_v4();
        let mut disabled_channel =
            channel(channel_id, provider_id, provider_model_id, channel_model_id);
        disabled_channel.disabled = true;
        let route = asset(
            Uuid::new_v4(),
            AssetKind::Route,
            "chat-route",
            AssetDefinition::Route(RouteDefinition {
                model_id,
                candidates: vec![RouteCandidate {
                    channel_id,
                    channel_model_id: Some(channel_model_id),
                    weight: 1,
                }],
            }),
        );
        let snapshot = AssetSnapshot::build(SnapshotData {
            revision: 11,
            assets: vec![
                model(model_id),
                provider(provider_id, provider_model_id),
                disabled_channel,
                route,
            ],
            mcp: McpSnapshotData::default(),
        })
        .expect("a disabled channel must not take the snapshot offline");
        assert_eq!(
            snapshot.select_route("chat-default", 0).err(),
            Some(SnapshotResolveError::RouteUnavailable)
        );
    }
}
