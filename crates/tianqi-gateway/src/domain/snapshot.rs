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

#[derive(Clone, Debug, Default)]
pub(crate) struct SnapshotData {
    pub(crate) revision: u64,
    /// Tenant slugs materialized as partitions even when they have zero asset
    /// or MCP rows. Blank or duplicate slugs are snapshot corruption.
    pub(crate) tenants: Vec<String>,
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
    /// Current policy release per tenant slug. A tenant without an entry has no
    /// active policy and must not inherit default's release.
    pub(crate) policies: BTreeMap<String, McpPolicyRelease>,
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
    pub(crate) group_id: Option<Uuid>,
    pub(crate) priority: Option<u32>,
    pub(crate) candidates: Vec<WeightedChannel>,
}

#[derive(Clone, Debug, Default)]
struct TenantAssets {
    models: BTreeMap<String, SnapshotModel>,
    default_routes: BTreeMap<Uuid, SnapshotRoute>,
    group_routes: BTreeMap<Uuid, BTreeMap<Uuid, SnapshotRoute>>,
    mcp: McpSnapshot,
}

struct McpTenantData {
    rest_apis: Vec<McpSnapshotRestApi>,
    operations: Vec<McpSnapshotOperation>,
    tools: Vec<McpSnapshotTool>,
    tool_versions: Vec<McpSnapshotToolVersion>,
    services: Vec<McpSnapshotService>,
    policy: Option<McpPolicyRelease>,
}

#[derive(Clone, Debug)]
pub(crate) struct AssetSnapshot {
    revision: u64,
    default_tenant: TenantAssets,
    tenants: BTreeMap<String, TenantAssets>,
}

impl AssetSnapshot {
    pub(crate) fn build(data: SnapshotData) -> Result<Self, AssetError> {
        let SnapshotData {
            revision,
            tenants: declared_tenants,
            assets: snapshot_assets,
            mcp,
        } = data;
        let McpSnapshotData {
            rest_apis,
            operations,
            tools,
            tool_versions,
            services,
            mut policies,
        } = mcp;

        let mut asset_ids = BTreeSet::new();
        let mut assets_by_tenant: BTreeMap<String, Vec<SnapshotAsset>> = BTreeMap::new();
        for asset in snapshot_assets {
            if asset.id.is_nil() || asset.tenant.trim().is_empty() || !asset_ids.insert(asset.id) {
                return Err(AssetError::SnapshotCorruption);
            }
            assets_by_tenant
                .entry(asset.tenant.clone())
                .or_default()
                .push(asset);
        }

        let mut rest_api_tenants = BTreeMap::new();
        let mut rest_apis_by_tenant: BTreeMap<String, Vec<McpSnapshotRestApi>> = BTreeMap::new();
        for api in rest_apis {
            if api.tenant.trim().is_empty()
                || rest_api_tenants
                    .insert(api.id, api.tenant.clone())
                    .is_some()
            {
                return Err(AssetError::SnapshotCorruption);
            }
            rest_apis_by_tenant
                .entry(api.tenant.clone())
                .or_default()
                .push(api);
        }

        let mut operation_ids = BTreeSet::new();
        let mut operations_by_tenant: BTreeMap<String, Vec<McpSnapshotOperation>> = BTreeMap::new();
        for operation in operations {
            if operation.id.is_nil() || !operation_ids.insert(operation.id) {
                return Err(AssetError::SnapshotCorruption);
            }
            let tenant = rest_api_tenants
                .get(&operation.rest_api_id)
                .ok_or(AssetError::SnapshotCorruption)?;
            operations_by_tenant
                .entry(tenant.clone())
                .or_default()
                .push(operation);
        }

        let mut tool_tenants = BTreeMap::new();
        let mut tools_by_tenant: BTreeMap<String, Vec<McpSnapshotTool>> = BTreeMap::new();
        for tool in tools {
            if tool.tenant.trim().is_empty()
                || tool_tenants.insert(tool.id, tool.tenant.clone()).is_some()
            {
                return Err(AssetError::SnapshotCorruption);
            }
            tools_by_tenant
                .entry(tool.tenant.clone())
                .or_default()
                .push(tool);
        }

        let mut version_ids = BTreeSet::new();
        let mut tool_versions_by_tenant: BTreeMap<String, Vec<McpSnapshotToolVersion>> =
            BTreeMap::new();
        for version in tool_versions {
            if version.id.is_nil() || !version_ids.insert(version.id) {
                return Err(AssetError::SnapshotCorruption);
            }
            let tenant = tool_tenants
                .get(&version.tool_id)
                .ok_or(AssetError::SnapshotCorruption)?;
            tool_versions_by_tenant
                .entry(tenant.clone())
                .or_default()
                .push(version);
        }

        let mut service_ids = BTreeSet::new();
        let mut services_by_tenant: BTreeMap<String, Vec<McpSnapshotService>> = BTreeMap::new();
        for service in services {
            if service.tenant.trim().is_empty() || !service_ids.insert(service.id) {
                return Err(AssetError::SnapshotCorruption);
            }
            services_by_tenant
                .entry(service.tenant.clone())
                .or_default()
                .push(service);
        }

        let mut tenant_slugs = BTreeSet::new();
        for tenant_slug in declared_tenants {
            if tenant_slug.trim().is_empty() || !tenant_slugs.insert(tenant_slug) {
                return Err(AssetError::SnapshotCorruption);
            }
        }
        tenant_slugs.insert("default".to_owned());
        tenant_slugs.extend(assets_by_tenant.keys().cloned());
        tenant_slugs.extend(rest_apis_by_tenant.keys().cloned());
        tenant_slugs.extend(tools_by_tenant.keys().cloned());
        tenant_slugs.extend(services_by_tenant.keys().cloned());
        for tenant_slug in policies.keys() {
            if tenant_slug.trim().is_empty() {
                return Err(AssetError::SnapshotCorruption);
            }
            tenant_slugs.insert(tenant_slug.clone());
        }

        let mut default_tenant = TenantAssets::default();
        let mut tenants = BTreeMap::new();
        for tenant_slug in tenant_slugs {
            let mcp = McpSnapshot::build(
                McpTenantData {
                    rest_apis: rest_apis_by_tenant.remove(&tenant_slug).unwrap_or_default(),
                    operations: operations_by_tenant
                        .remove(&tenant_slug)
                        .unwrap_or_default(),
                    tools: tools_by_tenant.remove(&tenant_slug).unwrap_or_default(),
                    tool_versions: tool_versions_by_tenant
                        .remove(&tenant_slug)
                        .unwrap_or_default(),
                    services: services_by_tenant.remove(&tenant_slug).unwrap_or_default(),
                    policy: policies.remove(&tenant_slug),
                },
                &tenant_slug,
            )?;
            let partition = Self::build_tenant_assets(
                &tenant_slug,
                assets_by_tenant.remove(&tenant_slug).unwrap_or_default(),
                mcp,
            )?;
            if tenant_slug == "default" {
                default_tenant = partition;
            } else {
                tenants.insert(tenant_slug, partition);
            }
        }

        Ok(Self {
            revision,
            default_tenant,
            tenants,
        })
    }

    fn build_tenant_assets(
        tenant: &str,
        snapshot_assets: Vec<SnapshotAsset>,
        mcp: McpSnapshot,
    ) -> Result<TenantAssets, AssetError> {
        let mut ids = BTreeSet::new();
        let mut assets = BTreeMap::new();
        for asset in &snapshot_assets {
            if asset.id.is_nil()
                || asset.tenant != tenant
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

        let mut default_routes = BTreeMap::new();
        let mut group_routes: BTreeMap<Uuid, BTreeMap<Uuid, SnapshotRoute>> = BTreeMap::new();
        let mut group_priorities = BTreeSet::new();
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
            if model.disabled {
                continue;
            }
            if route.model_id != model.id {
                return Err(AssetError::SnapshotCorruption);
            }
            let snapshot_route = SnapshotRoute {
                id: asset.id,
                model_id: route.model_id,
                group_id: route.group_id,
                priority: route.priority,
                candidates: resolved_candidates,
            };
            match (route.group_id, route.priority) {
                (None, None) => {
                    if default_routes
                        .insert(route.model_id, snapshot_route)
                        .is_some()
                    {
                        return Err(AssetError::SnapshotCorruption);
                    }
                }
                (Some(group_id), Some(priority)) => {
                    if !group_priorities.insert((route.model_id, priority)) {
                        return Err(AssetError::SnapshotCorruption);
                    }
                    if group_routes
                        .entry(route.model_id)
                        .or_default()
                        .insert(group_id, snapshot_route)
                        .is_some()
                    {
                        return Err(AssetError::SnapshotCorruption);
                    }
                }
                _ => return Err(AssetError::SnapshotCorruption),
            }
        }
        let partition = TenantAssets {
            models,
            default_routes,
            group_routes,
            mcp,
        };
        partition.validate_complete()?;
        Ok(partition)
    }
}

impl TenantAssets {
    fn validate_complete(&self) -> Result<(), AssetError> {
        let mut model_ids = BTreeSet::new();
        for (name, model) in &self.models {
            if name.is_empty() || model.id.is_nil() || !model_ids.insert(model.id) {
                return Err(AssetError::SnapshotCorruption);
            }
            model
                .definition
                .validate()
                .map_err(|_| AssetError::SnapshotCorruption)?;
        }
        for (model_id, route) in &self.default_routes {
            if route.model_id != *model_id
                || route.id.is_nil()
                || route.group_id.is_some()
                || route.priority.is_some()
                || !model_ids.contains(&route.model_id)
            {
                return Err(AssetError::SnapshotCorruption);
            }
            Self::validate_snapshot_route_candidates(route)?;
        }
        for (model_id, routes) in &self.group_routes {
            if !model_ids.contains(model_id) {
                return Err(AssetError::SnapshotCorruption);
            }
            for (group_id, route) in routes {
                if route.model_id != *model_id
                    || route.id.is_nil()
                    || route.group_id != Some(*group_id)
                    || group_id.is_nil()
                    || !route
                        .priority
                        .is_some_and(|priority| (1..=10000).contains(&priority))
                {
                    return Err(AssetError::SnapshotCorruption);
                }
                Self::validate_snapshot_route_candidates(route)?;
            }
        }
        Ok(())
    }

    fn validate_snapshot_route_candidates(route: &SnapshotRoute) -> Result<(), AssetError> {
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
        Ok(())
    }
}

impl AssetSnapshot {
    pub(crate) const fn revision(&self) -> u64 {
        self.revision
    }

    fn tenant(&self, tenant: &str) -> Option<&TenantAssets> {
        if tenant == "default" {
            return Some(&self.default_tenant);
        }
        self.tenants.get(tenant)
    }

    pub(crate) fn has_tenant(&self, tenant: &str) -> bool {
        !tenant.trim().is_empty() && self.tenant(tenant).is_some()
    }

    #[cfg(test)]
    pub(crate) fn mcp(&self) -> &McpSnapshot {
        &self.default_tenant.mcp
    }

    pub(crate) fn mcp_for_tenant(&self, tenant: &str) -> Option<&McpSnapshot> {
        self.tenant(tenant).map(|partition| &partition.mcp)
    }

    #[cfg(test)]
    pub(crate) fn model_target(&self, logical_model: &str) -> Option<ModelTarget> {
        self.model_target_for_tenant("default", logical_model)
    }

    pub(crate) fn model_target_for_tenant(
        &self,
        tenant: &str,
        logical_model: &str,
    ) -> Option<ModelTarget> {
        let model = self.tenant(tenant)?.models.get(logical_model)?;
        Some(ModelTarget {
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
        self.select_route_for_tenant("default", logical_model, ticket)
    }

    pub(crate) fn select_route_for_tenant(
        &self,
        tenant: &str,
        logical_model: &str,
        ticket: u64,
    ) -> Result<RouteSelection, SnapshotResolveError> {
        self.select_route_with_modalities_for_tenant(
            tenant,
            logical_model,
            ticket,
            &BTreeSet::new(),
        )
    }

    #[cfg(test)]
    pub(crate) fn select_route_with_modalities(
        &self,
        logical_model: &str,
        ticket: u64,
        required_modalities: &BTreeSet<InputModality>,
    ) -> Result<RouteSelection, SnapshotResolveError> {
        self.select_route_with_modalities_for_tenant(
            "default",
            logical_model,
            ticket,
            required_modalities,
        )
    }

    pub(crate) fn select_route_with_modalities_for_tenant(
        &self,
        tenant: &str,
        logical_model: &str,
        ticket: u64,
        required_modalities: &BTreeSet<InputModality>,
    ) -> Result<RouteSelection, SnapshotResolveError> {
        self.select_route_for_groups_in_tenant(
            tenant,
            logical_model,
            ticket,
            required_modalities,
            &BTreeSet::new(),
            None,
        )
    }

    #[cfg(test)]
    pub(crate) fn select_route_for_groups(
        &self,
        logical_model: &str,
        ticket: u64,
        required_modalities: &BTreeSet<InputModality>,
        authorized_group_ids: &BTreeSet<Uuid>,
        api_key_group_id: Option<Uuid>,
    ) -> Result<RouteSelection, SnapshotResolveError> {
        self.select_route_for_groups_in_tenant(
            "default",
            logical_model,
            ticket,
            required_modalities,
            authorized_group_ids,
            api_key_group_id,
        )
    }

    pub(crate) fn select_route_for_groups_in_tenant(
        &self,
        tenant: &str,
        logical_model: &str,
        ticket: u64,
        required_modalities: &BTreeSet<InputModality>,
        authorized_group_ids: &BTreeSet<Uuid>,
        api_key_group_id: Option<Uuid>,
    ) -> Result<RouteSelection, SnapshotResolveError> {
        let partition = self
            .tenant(tenant)
            .ok_or(SnapshotResolveError::ModelNotFound)?;
        let model = partition
            .models
            .get(logical_model)
            .ok_or(SnapshotResolveError::ModelNotFound)?;
        let group_match = match api_key_group_id {
            Some(group_id) => {
                if !authorized_group_ids.contains(&group_id) {
                    return Err(SnapshotResolveError::RouteUnavailable);
                }
                partition
                    .group_routes
                    .get(&model.id)
                    .and_then(|routes| routes.get(&group_id))
                    .map(|route| (route, RouteSelectionKind::ApiKeyGroup))
            }
            None => partition.group_routes.get(&model.id).and_then(|routes| {
                routes
                    .iter()
                    .filter(|(group_id, _)| authorized_group_ids.contains(group_id))
                    .min_by_key(|(_, route)| route.priority)
                    .map(|(_, route)| (route, RouteSelectionKind::GroupPriority))
            }),
        };
        if let Some((route, selection)) = group_match {
            return Self::select_from_route(model, route, ticket, required_modalities, selection);
        }
        let route = partition
            .default_routes
            .get(&model.id)
            .ok_or(SnapshotResolveError::RouteUnavailable)?;
        Self::select_from_route(
            model,
            route,
            ticket,
            required_modalities,
            RouteSelectionKind::Default,
        )
    }

    fn select_from_route(
        model: &SnapshotModel,
        route: &SnapshotRoute,
        ticket: u64,
        required_modalities: &BTreeSet<InputModality>,
        selection: RouteSelectionKind,
    ) -> Result<RouteSelection, SnapshotResolveError> {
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
                    matched_group_id: route.group_id,
                    route_priority: route.priority,
                    selection,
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
    fn build(data: McpTenantData, expected_tenant: &str) -> Result<Self, AssetError> {
        let mut rest_apis = BTreeMap::new();
        for api in data.rest_apis {
            if api.id.is_nil()
                || api.tenant != expected_tenant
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
            if api.tenant != expected_tenant {
                return Err(AssetError::SnapshotCorruption);
            }
            operations.insert(operation.id, operation);
        }

        let mut tools = BTreeMap::new();
        for tool in data.tools {
            if tool.id.is_nil()
                || tool.tenant != expected_tenant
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
                || service.tenant != expected_tenant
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

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum RouteSelectionKind {
    ApiKeyGroup,
    GroupPriority,
    Default,
}

impl RouteSelectionKind {
    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            Self::ApiKeyGroup => "api_key_group",
            Self::GroupPriority => "group_priority",
            Self::Default => "default",
        }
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
    pub(crate) matched_group_id: Option<Uuid>,
    pub(crate) route_priority: Option<u32>,
    pub(crate) selection: RouteSelectionKind,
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
    use crate::domain::{
        mcp::{McpHttpMethod, McpInputSchema, McpPathTemplate, McpRiskLevel, McpToolEffect},
        policy::{McpAction, McpPolicyEffect, McpPolicyRule},
    };
    use serde_json::json;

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
                group_id: None,
                priority: None,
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
            tenants: Vec::new(),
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
                group_id: None,
                priority: None,
                candidates: vec![RouteCandidate {
                    channel_id,
                    channel_model_id: Some(channel_model_id),
                    weight: 1,
                }],
            }),
        );
        let snapshot = AssetSnapshot::build(SnapshotData {
            tenants: Vec::new(),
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
                group_id: None,
                priority: None,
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
            tenants: Vec::new(),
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
                group_id: None,
                priority: None,
                candidates: vec![RouteCandidate {
                    channel_id: Uuid::new_v4(),
                    channel_model_id: None,
                    weight: 1,
                }],
            }),
        );
        assert_eq!(
            AssetSnapshot::build(SnapshotData {
                tenants: Vec::new(),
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
                group_id: None,
                priority: None,
                candidates: vec![RouteCandidate {
                    channel_id,
                    channel_model_id: Some(channel_model_id),
                    weight: 1,
                }],
            }),
        );
        let snapshot = AssetSnapshot::build(SnapshotData {
            tenants: Vec::new(),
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

    struct ChannelFixture {
        channel_id: Uuid,
        channel_model_id: Uuid,
        assets: Vec<SnapshotAsset>,
    }

    fn channel_fixture(label: &str, modalities: BTreeSet<InputModality>) -> ChannelFixture {
        let provider_id = Uuid::new_v4();
        let provider_model_id = Uuid::new_v4();
        let channel_id = Uuid::new_v4();
        let channel_model_id = Uuid::new_v4();
        let mut provider_asset =
            provider_with_modalities(provider_id, provider_model_id, modalities);
        provider_asset.name = format!("provider-{label}");
        let mut channel_asset =
            channel(channel_id, provider_id, provider_model_id, channel_model_id);
        channel_asset.name = format!("channel-{label}");
        ChannelFixture {
            channel_id,
            channel_model_id,
            assets: vec![provider_asset, channel_asset],
        }
    }

    fn route_asset(
        model_id: Uuid,
        group_id: Option<Uuid>,
        priority: Option<u32>,
        candidates: Vec<RouteCandidate>,
    ) -> SnapshotAsset {
        asset(
            Uuid::new_v4(),
            AssetKind::Route,
            "chat-route",
            AssetDefinition::Route(RouteDefinition {
                model_id,
                group_id,
                priority,
                candidates,
            }),
        )
    }

    fn single_channel_route(
        model_id: Uuid,
        group_id: Option<Uuid>,
        priority: Option<u32>,
        channel_id: Uuid,
        channel_model_id: Uuid,
    ) -> SnapshotAsset {
        route_asset(
            model_id,
            group_id,
            priority,
            vec![RouteCandidate {
                channel_id,
                channel_model_id: Some(channel_model_id),
                weight: 1,
            }],
        )
    }

    struct StandardFixtures {
        model_id: Uuid,
        group_a: Uuid,
        group_b: Uuid,
        group_c: Uuid,
        default: ChannelFixture,
        a: ChannelFixture,
        b: ChannelFixture,
    }

    fn standard_fixtures() -> StandardFixtures {
        StandardFixtures {
            model_id: Uuid::new_v4(),
            group_a: Uuid::from_u128(0xa),
            group_b: Uuid::from_u128(0xb),
            group_c: Uuid::from_u128(0xc),
            default: channel_fixture(
                "default",
                BTreeSet::from([InputModality::Text, InputModality::Image]),
            ),
            a: channel_fixture("a", BTreeSet::from([InputModality::Text])),
            b: channel_fixture(
                "b",
                BTreeSet::from([InputModality::Text, InputModality::Image]),
            ),
        }
    }

    impl StandardFixtures {
        fn default_route(&self) -> SnapshotAsset {
            single_channel_route(
                self.model_id,
                None,
                None,
                self.default.channel_id,
                self.default.channel_model_id,
            )
        }

        fn route_a(&self, priority: u32) -> SnapshotAsset {
            single_channel_route(
                self.model_id,
                Some(self.group_a),
                Some(priority),
                self.a.channel_id,
                self.a.channel_model_id,
            )
        }

        fn route_b(&self, priority: u32) -> SnapshotAsset {
            single_channel_route(
                self.model_id,
                Some(self.group_b),
                Some(priority),
                self.b.channel_id,
                self.b.channel_model_id,
            )
        }

        fn build(&self, routes: Vec<SnapshotAsset>) -> Result<AssetSnapshot, AssetError> {
            build_snapshot_with_routes(self.model_id, &[&self.default, &self.a, &self.b], routes)
        }
    }

    fn build_snapshot_with_routes(
        model_id: Uuid,
        fixtures: &[&ChannelFixture],
        routes: Vec<SnapshotAsset>,
    ) -> Result<AssetSnapshot, AssetError> {
        let mut assets = vec![model(model_id)];
        for fixture in fixtures {
            assets.extend(fixture.assets.iter().cloned());
        }
        assets.extend(routes);
        AssetSnapshot::build(SnapshotData {
            tenants: Vec::new(),
            revision: 42,
            assets,
            mcp: McpSnapshotData::default(),
        })
    }

    fn groups(ids: &[Uuid]) -> BTreeSet<Uuid> {
        ids.iter().copied().collect()
    }

    #[test]
    fn default_route_compatibility_wrappers_return_default_selection() {
        let f = standard_fixtures();
        let default_route = f.default_route();
        let default_route_id = default_route.id;
        let snapshot = f
            .build(vec![default_route, f.route_a(10)])
            .expect("valid snapshot");

        let selected = snapshot.select_route("chat-default", 0).expect("route");
        assert_eq!(selected.route_id, default_route_id);
        assert_eq!(selected.channel_id, f.default.channel_id);
        assert_eq!(selected.matched_group_id, None);
        assert_eq!(selected.route_priority, None);
        assert_eq!(selected.selection, RouteSelectionKind::Default);
        assert_eq!(selected.selection.as_str(), "default");

        let image = snapshot
            .select_route_with_modalities(
                "chat-default",
                0,
                &BTreeSet::from([InputModality::Image]),
            )
            .expect("image route");
        assert_eq!(image.channel_id, f.default.channel_id);
        assert_eq!(image.selection, RouteSelectionKind::Default);

        assert_eq!(
            snapshot.select_route("missing-model", 0).err(),
            Some(SnapshotResolveError::ModelNotFound)
        );
        assert_eq!(RouteSelectionKind::ApiKeyGroup.as_str(), "api_key_group");
        assert_eq!(RouteSelectionKind::GroupPriority.as_str(), "group_priority");
    }

    #[test]
    fn group_routes_isolate_groups_a_and_b() {
        let f = standard_fixtures();
        let route_a = f.route_a(10);
        let route_b = f.route_b(20);
        let route_a_id = route_a.id;
        let route_b_id = route_b.id;
        let snapshot = f
            .build(vec![f.default_route(), route_a, route_b])
            .expect("valid snapshot");

        let only_a = snapshot
            .select_route_for_groups(
                "chat-default",
                0,
                &BTreeSet::new(),
                &groups(&[f.group_a]),
                None,
            )
            .expect("group A route");
        assert_eq!(only_a.channel_id, f.a.channel_id);
        assert_eq!(only_a.route_id, route_a_id);
        assert_eq!(only_a.matched_group_id, Some(f.group_a));
        assert_eq!(only_a.route_priority, Some(10));
        assert_eq!(only_a.selection, RouteSelectionKind::GroupPriority);

        let only_b = snapshot
            .select_route_for_groups(
                "chat-default",
                0,
                &BTreeSet::new(),
                &groups(&[f.group_b]),
                None,
            )
            .expect("group B route");
        assert_eq!(only_b.channel_id, f.b.channel_id);
        assert_eq!(only_b.route_id, route_b_id);
        assert_eq!(only_b.matched_group_id, Some(f.group_b));
        assert_eq!(only_b.route_priority, Some(20));
        assert_eq!(only_b.selection, RouteSelectionKind::GroupPriority);

        for authorized in [groups(&[f.group_c]), BTreeSet::new()] {
            let fallback = snapshot
                .select_route_for_groups("chat-default", 0, &BTreeSet::new(), &authorized, None)
                .expect("default route");
            assert_eq!(fallback.channel_id, f.default.channel_id);
            assert_eq!(fallback.matched_group_id, None);
            assert_eq!(fallback.route_priority, None);
            assert_eq!(fallback.selection, RouteSelectionKind::Default);
        }
    }

    #[test]
    fn multi_group_selection_uses_lowest_priority_not_uuid_order() {
        let model_id = Uuid::new_v4();
        let group_low_uuid = Uuid::from_u128(1);
        let group_high_uuid = Uuid::from_u128(0xffff);
        let default = channel_fixture("default", BTreeSet::from([InputModality::Text]));
        let low_uuid_channel = channel_fixture("low-uuid", BTreeSet::from([InputModality::Text]));
        let high_uuid_channel = channel_fixture("high-uuid", BTreeSet::from([InputModality::Text]));

        let low_uuid_route = single_channel_route(
            model_id,
            Some(group_low_uuid),
            Some(50),
            low_uuid_channel.channel_id,
            low_uuid_channel.channel_model_id,
        );
        let high_uuid_route = single_channel_route(
            model_id,
            Some(group_high_uuid),
            Some(5),
            high_uuid_channel.channel_id,
            high_uuid_channel.channel_model_id,
        );
        let snapshot = build_snapshot_with_routes(
            model_id,
            &[&default, &low_uuid_channel, &high_uuid_channel],
            vec![
                single_channel_route(
                    model_id,
                    None,
                    None,
                    default.channel_id,
                    default.channel_model_id,
                ),
                low_uuid_route,
                high_uuid_route,
            ],
        )
        .expect("valid snapshot");

        let both = snapshot
            .select_route_for_groups(
                "chat-default",
                0,
                &BTreeSet::new(),
                &groups(&[group_low_uuid, group_high_uuid]),
                None,
            )
            .expect("priority route");
        assert_eq!(both.channel_id, high_uuid_channel.channel_id);
        assert_eq!(both.matched_group_id, Some(group_high_uuid));
        assert_eq!(both.route_priority, Some(5));
        assert_eq!(both.selection, RouteSelectionKind::GroupPriority);

        let only_lower_priority = snapshot
            .select_route_for_groups(
                "chat-default",
                0,
                &BTreeSet::new(),
                &groups(&[group_low_uuid]),
                None,
            )
            .expect("authorized route");
        assert_eq!(only_lower_priority.channel_id, low_uuid_channel.channel_id);
        assert_eq!(only_lower_priority.route_priority, Some(50));
    }

    #[test]
    fn api_key_bound_group_wins_over_priority_and_only_falls_back_to_default() {
        let f = standard_fixtures();
        let snapshot = f
            .build(vec![f.default_route(), f.route_a(1), f.route_b(100)])
            .expect("valid snapshot");

        let bound_b = snapshot
            .select_route_for_groups(
                "chat-default",
                0,
                &BTreeSet::new(),
                &groups(&[f.group_a, f.group_b]),
                Some(f.group_b),
            )
            .expect("bound group route");
        assert_eq!(bound_b.channel_id, f.b.channel_id);
        assert_eq!(bound_b.matched_group_id, Some(f.group_b));
        assert_eq!(bound_b.route_priority, Some(100));
        assert_eq!(bound_b.selection, RouteSelectionKind::ApiKeyGroup);
        assert_eq!(bound_b.selection.as_str(), "api_key_group");

        let bound_unrouted_c = snapshot
            .select_route_for_groups(
                "chat-default",
                0,
                &BTreeSet::new(),
                &groups(&[f.group_a, f.group_b, f.group_c]),
                Some(f.group_c),
            )
            .expect("default route");
        assert_eq!(bound_unrouted_c.channel_id, f.default.channel_id);
        assert_eq!(bound_unrouted_c.matched_group_id, None);
        assert_eq!(bound_unrouted_c.route_priority, None);
        assert_eq!(bound_unrouted_c.selection, RouteSelectionKind::Default);

        let no_default = f
            .build(vec![f.route_a(1), f.route_b(100)])
            .expect("valid snapshot");
        assert_eq!(
            no_default
                .select_route_for_groups(
                    "chat-default",
                    0,
                    &BTreeSet::new(),
                    &groups(&[f.group_a, f.group_c]),
                    Some(f.group_c),
                )
                .err(),
            Some(SnapshotResolveError::RouteUnavailable)
        );
    }

    #[test]
    fn api_key_bound_group_outside_authorized_set_is_route_unavailable() {
        let f = standard_fixtures();
        let snapshot = f
            .build(vec![f.default_route(), f.route_a(1), f.route_b(100)])
            .expect("valid snapshot");

        assert_eq!(
            snapshot
                .select_route_for_groups(
                    "chat-default",
                    0,
                    &BTreeSet::new(),
                    &groups(&[f.group_a]),
                    Some(f.group_b),
                )
                .err(),
            Some(SnapshotResolveError::RouteUnavailable)
        );
        assert_eq!(
            snapshot
                .select_route_for_groups(
                    "chat-default",
                    0,
                    &BTreeSet::new(),
                    &BTreeSet::new(),
                    Some(f.group_b),
                )
                .err(),
            Some(SnapshotResolveError::RouteUnavailable)
        );
        assert_eq!(
            snapshot
                .select_route_for_groups(
                    "chat-default",
                    0,
                    &BTreeSet::new(),
                    &groups(&[f.group_a]),
                    Some(f.group_c),
                )
                .err(),
            Some(SnapshotResolveError::RouteUnavailable)
        );

        let no_default = f.build(vec![f.route_a(1)]).expect("valid snapshot");
        assert_eq!(
            no_default
                .select_route_for_groups(
                    "chat-default",
                    0,
                    &BTreeSet::new(),
                    &groups(&[f.group_b]),
                    None,
                )
                .err(),
            Some(SnapshotResolveError::RouteUnavailable)
        );
    }

    #[test]
    fn enabled_group_route_with_empty_resolved_candidates_does_not_fall_back() {
        let f = standard_fixtures();
        // Group A candidate channel is disabled so resolved_candidates becomes empty.
        let mut disabled_a_channel = f.a.assets[1].clone();
        disabled_a_channel.disabled = true;
        let mut assets = vec![
            model(f.model_id),
            f.default.assets[0].clone(),
            f.default.assets[1].clone(),
            f.a.assets[0].clone(),
            disabled_a_channel,
            f.b.assets[0].clone(),
            f.b.assets[1].clone(),
            f.default_route(),
        ];
        // Group B route uses an unbound legacy candidate, also resolving to empty.
        let unbound_b_route = route_asset(
            f.model_id,
            Some(f.group_b),
            Some(20),
            vec![RouteCandidate {
                channel_id: f.b.channel_id,
                channel_model_id: None,
                weight: 1,
            }],
        );
        assets.push(f.route_a(10));
        assets.push(unbound_b_route);
        let snapshot = AssetSnapshot::build(SnapshotData {
            tenants: Vec::new(),
            revision: 43,
            assets,
            mcp: McpSnapshotData::default(),
        })
        .expect("enabled routes with empty resolved candidates must keep snapshot online");

        assert_eq!(
            snapshot
                .select_route_for_groups(
                    "chat-default",
                    0,
                    &BTreeSet::new(),
                    &groups(&[f.group_a]),
                    None,
                )
                .err(),
            Some(SnapshotResolveError::RouteUnavailable)
        );
        assert_eq!(
            snapshot
                .select_route_for_groups(
                    "chat-default",
                    0,
                    &BTreeSet::new(),
                    &groups(&[f.group_b]),
                    Some(f.group_b),
                )
                .err(),
            Some(SnapshotResolveError::RouteUnavailable)
        );

        let unaffected = snapshot
            .select_route_for_groups(
                "chat-default",
                0,
                &BTreeSet::new(),
                &groups(&[f.group_c]),
                None,
            )
            .expect("default route");
        assert_eq!(unaffected.channel_id, f.default.channel_id);
        assert_eq!(unaffected.selection, RouteSelectionKind::Default);
    }

    #[test]
    fn selected_group_route_modality_mismatch_does_not_fall_back() {
        let f = standard_fixtures();
        // f.a only supports Text while f.default supports Text and Image.
        let snapshot = f
            .build(vec![f.default_route(), f.route_a(10)])
            .expect("valid snapshot");
        let image = BTreeSet::from([InputModality::Image]);
        let text = BTreeSet::from([InputModality::Text]);

        assert_eq!(
            snapshot
                .select_route_for_groups("chat-default", 0, &image, &groups(&[f.group_a]), None)
                .err(),
            Some(SnapshotResolveError::InputModalityUnavailable)
        );
        assert_eq!(
            snapshot
                .select_route_for_groups(
                    "chat-default",
                    0,
                    &image,
                    &groups(&[f.group_a]),
                    Some(f.group_a),
                )
                .err(),
            Some(SnapshotResolveError::InputModalityUnavailable)
        );

        let text_selected = snapshot
            .select_route_for_groups("chat-default", 0, &text, &groups(&[f.group_a]), None)
            .expect("group A text route");
        assert_eq!(text_selected.channel_id, f.a.channel_id);
        assert_eq!(text_selected.selection, RouteSelectionKind::GroupPriority);

        let fallback_image = snapshot
            .select_route_for_groups("chat-default", 0, &image, &groups(&[f.group_b]), None)
            .expect("default route supports image");
        assert_eq!(fallback_image.channel_id, f.default.channel_id);
        assert_eq!(fallback_image.selection, RouteSelectionKind::Default);
    }

    #[test]
    fn weighted_selection_stays_within_matched_group_route_candidates() {
        let f = standard_fixtures();
        let second_a = channel_fixture("a2", BTreeSet::from([InputModality::Text]));
        let group_route = route_asset(
            f.model_id,
            Some(f.group_a),
            Some(10),
            vec![
                RouteCandidate {
                    channel_id: f.a.channel_id,
                    channel_model_id: Some(f.a.channel_model_id),
                    weight: 1,
                },
                RouteCandidate {
                    channel_id: second_a.channel_id,
                    channel_model_id: Some(second_a.channel_model_id),
                    weight: 2,
                },
            ],
        );
        let group_route_id = group_route.id;
        let mut assets = vec![model(f.model_id)];
        assets.extend(f.default.assets.iter().cloned());
        assets.extend(f.a.assets.iter().cloned());
        assets.extend(second_a.assets.iter().cloned());
        assets.push(f.default_route());
        assets.push(group_route);
        let snapshot = AssetSnapshot::build(SnapshotData {
            tenants: Vec::new(),
            revision: 45,
            assets,
            mcp: McpSnapshotData::default(),
        })
        .expect("valid snapshot");

        let expected = [
            (f.a.channel_id, f.a.channel_model_id),
            (second_a.channel_id, second_a.channel_model_id),
            (second_a.channel_id, second_a.channel_model_id),
            (f.a.channel_id, f.a.channel_model_id),
        ];
        for (ticket, (channel_id, channel_model_id)) in expected.into_iter().enumerate() {
            let selected = snapshot
                .select_route_for_groups(
                    "chat-default",
                    u64::try_from(ticket).expect("small ticket"),
                    &BTreeSet::new(),
                    &groups(&[f.group_a]),
                    None,
                )
                .expect("group route candidate");
            assert_eq!(selected.route_id, group_route_id);
            assert_eq!(selected.channel_id, channel_id);
            assert_eq!(selected.channel_model_id, channel_model_id);
            assert_eq!(selected.matched_group_id, Some(f.group_a));
            assert_eq!(selected.route_priority, Some(10));
            assert_eq!(selected.selection, RouteSelectionKind::GroupPriority);
        }
    }

    #[test]
    fn disabled_routes_are_excluded_from_matching_and_uniqueness() {
        let f = standard_fixtures();
        let mut disabled_route_a = f.route_a(10);
        disabled_route_a.disabled = true;
        let enabled_route_a = f.route_a(10);
        let enabled_route_a_id = enabled_route_a.id;
        let mut disabled_duplicate_default = f.default_route();
        disabled_duplicate_default.disabled = true;
        let mut disabled_duplicate_group = f.route_a(10);
        disabled_duplicate_group.disabled = true;

        let snapshot = f
            .build(vec![
                f.default_route(),
                disabled_duplicate_default,
                enabled_route_a,
                disabled_duplicate_group,
                disabled_route_a,
            ])
            .expect("disabled duplicates are not active routes");

        let selected = snapshot
            .select_route_for_groups(
                "chat-default",
                0,
                &BTreeSet::new(),
                &groups(&[f.group_a]),
                None,
            )
            .expect("enabled route A");
        assert_eq!(selected.route_id, enabled_route_a_id);
        assert_eq!(selected.channel_id, f.a.channel_id);

        let mut only_disabled_a = f.route_b(20);
        only_disabled_a.disabled = true;
        let snapshot_without_active_groups = f
            .build(vec![f.default_route(), only_disabled_a])
            .expect("valid snapshot");
        let fallback = snapshot_without_active_groups
            .select_route_for_groups(
                "chat-default",
                0,
                &BTreeSet::new(),
                &groups(&[f.group_b]),
                None,
            )
            .expect("default route");
        assert_eq!(fallback.channel_id, f.default.channel_id);
        assert_eq!(fallback.selection, RouteSelectionKind::Default);
    }

    #[test]
    fn duplicate_enabled_default_group_scope_or_priority_is_corruption_even_when_empty() {
        let f = standard_fixtures();

        // Duplicate default scope.
        assert_eq!(
            f.build(vec![f.default_route(), f.default_route()]).err(),
            Some(AssetError::SnapshotCorruption)
        );

        // Duplicate group scope with different priorities.
        assert_eq!(
            f.build(vec![f.route_a(10), f.route_a(20)]).err(),
            Some(AssetError::SnapshotCorruption)
        );

        // Same priority across different groups of the same model.
        assert_eq!(
            f.build(vec![f.route_a(42), f.route_b(42)]).err(),
            Some(AssetError::SnapshotCorruption)
        );

        // Duplicates remain corruption even when all candidates resolve to empty.
        let mut disabled_default_fixture =
            channel_fixture("disabled-default", BTreeSet::from([InputModality::Text]));
        disabled_default_fixture.assets[1].disabled = true;
        let mut disabled_a_fixture =
            channel_fixture("disabled-a", BTreeSet::from([InputModality::Text]));
        disabled_a_fixture.assets[1].disabled = true;
        let mut disabled_b_fixture =
            channel_fixture("disabled-b", BTreeSet::from([InputModality::Text]));
        disabled_b_fixture.assets[1].disabled = true;

        let empty_default = |fixture: &ChannelFixture| {
            single_channel_route(
                f.model_id,
                None,
                None,
                fixture.channel_id,
                fixture.channel_model_id,
            )
        };
        assert_eq!(
            build_snapshot_with_routes(
                f.model_id,
                &[&disabled_default_fixture],
                vec![
                    empty_default(&disabled_default_fixture),
                    empty_default(&disabled_default_fixture),
                ],
            )
            .err(),
            Some(AssetError::SnapshotCorruption)
        );
        assert_eq!(
            build_snapshot_with_routes(
                f.model_id,
                &[&disabled_a_fixture, &disabled_b_fixture],
                vec![
                    single_channel_route(
                        f.model_id,
                        Some(f.group_a),
                        Some(7),
                        disabled_a_fixture.channel_id,
                        disabled_a_fixture.channel_model_id,
                    ),
                    single_channel_route(
                        f.model_id,
                        Some(f.group_a),
                        Some(8),
                        disabled_a_fixture.channel_id,
                        disabled_a_fixture.channel_model_id,
                    ),
                ],
            )
            .err(),
            Some(AssetError::SnapshotCorruption)
        );
        assert_eq!(
            build_snapshot_with_routes(
                f.model_id,
                &[&disabled_a_fixture, &disabled_b_fixture],
                vec![
                    single_channel_route(
                        f.model_id,
                        Some(f.group_a),
                        Some(7),
                        disabled_a_fixture.channel_id,
                        disabled_a_fixture.channel_model_id,
                    ),
                    single_channel_route(
                        f.model_id,
                        Some(f.group_b),
                        Some(7),
                        disabled_b_fixture.channel_id,
                        disabled_b_fixture.channel_model_id,
                    ),
                ],
            )
            .err(),
            Some(AssetError::SnapshotCorruption)
        );

        // Same priority on different models is allowed; default and groups coexist.
        let other_model_id = Uuid::new_v4();
        let mut other_model = model(other_model_id);
        other_model.name = "chat-other".to_owned();
        let mut model_assets = vec![model(f.model_id), other_model];
        model_assets.extend(f.default.assets.iter().cloned());
        model_assets.extend(f.a.assets.iter().cloned());
        model_assets.extend(f.b.assets.iter().cloned());
        model_assets.push(f.default_route());
        model_assets.push(f.route_a(50));
        model_assets.push(single_channel_route(
            other_model_id,
            Some(f.group_a),
            Some(50),
            f.a.channel_id,
            f.a.channel_model_id,
        ));
        assert!(
            AssetSnapshot::build(SnapshotData {
                tenants: Vec::new(),
                revision: 44,
                assets: model_assets,
                mcp: McpSnapshotData::default(),
            })
            .is_ok()
        );
    }

    #[test]
    fn invalid_route_scope_in_snapshot_is_corruption() {
        let f = standard_fixtures();
        for (group_id, priority) in [
            (None, Some(1)),
            (Some(f.group_a), None),
            (Some(Uuid::nil()), Some(1)),
            (Some(f.group_a), Some(0)),
            (Some(f.group_a), Some(10_001)),
        ] {
            let invalid = single_channel_route(
                f.model_id,
                group_id,
                priority,
                f.a.channel_id,
                f.a.channel_model_id,
            );
            assert_eq!(
                f.build(vec![invalid]).err(),
                Some(AssetError::SnapshotCorruption),
                "scope {group_id:?}/{priority:?} must corrupt snapshot"
            );
        }
    }

    fn tenant_llm_assets(tenant: &str, base: u128) -> (Vec<SnapshotAsset>, Uuid, Uuid) {
        let model_id = Uuid::from_u128(base + 1);
        let provider_id = Uuid::from_u128(base + 2);
        let provider_model_id = Uuid::from_u128(base + 3);
        let channel_id = Uuid::from_u128(base + 4);
        let channel_model_id = Uuid::from_u128(base + 5);
        let route_id = Uuid::from_u128(base + 6);
        let items = [
            model(model_id),
            provider(provider_id, provider_model_id),
            channel(channel_id, provider_id, provider_model_id, channel_model_id),
            asset(
                route_id,
                AssetKind::Route,
                "chat-route",
                AssetDefinition::Route(RouteDefinition {
                    model_id,
                    group_id: None,
                    priority: None,
                    candidates: vec![RouteCandidate {
                        channel_id,
                        channel_model_id: Some(channel_model_id),
                        weight: 1,
                    }],
                }),
            ),
        ]
        .into_iter()
        .map(|mut item| {
            item.tenant = tenant.to_owned();
            item
        })
        .collect::<Vec<_>>();
        (items, model_id, channel_id)
    }

    #[test]
    fn same_model_name_across_tenants_resolves_independently_without_fallback() {
        let (default_assets, default_model, default_channel) =
            tenant_llm_assets("default", 0x10_000);
        let (tenant_b_assets, tenant_b_model, tenant_b_channel) =
            tenant_llm_assets("tenant-b", 0x20_000);
        let mut assets = default_assets;
        assets.extend(tenant_b_assets);
        let snapshot = AssetSnapshot::build(SnapshotData {
            tenants: Vec::new(),
            revision: 50,
            assets,
            mcp: McpSnapshotData::default(),
        })
        .expect("multi-tenant snapshot");

        assert!(snapshot.has_tenant("default"));
        assert!(snapshot.has_tenant("tenant-b"));
        assert!(!snapshot.has_tenant("missing-tenant"));
        assert!(!snapshot.has_tenant(""));

        assert_eq!(
            snapshot.model_target("chat-default").map(|model| model.id),
            Some(default_model)
        );
        assert_eq!(
            snapshot
                .model_target_for_tenant("default", "chat-default")
                .map(|model| model.id),
            Some(default_model)
        );
        assert_eq!(
            snapshot
                .model_target_for_tenant("tenant-b", "chat-default")
                .map(|model| model.id),
            Some(tenant_b_model)
        );
        assert!(
            snapshot
                .model_target_for_tenant("missing-tenant", "chat-default")
                .is_none()
        );

        assert_eq!(
            snapshot
                .select_route("chat-default", 0)
                .map(|route| route.channel_id),
            Ok(default_channel)
        );
        assert_eq!(
            snapshot
                .select_route_for_tenant("tenant-b", "chat-default", 0)
                .map(|route| route.channel_id),
            Ok(tenant_b_channel)
        );
        assert_eq!(
            snapshot
                .select_route_with_modalities_for_tenant(
                    "tenant-b",
                    "chat-default",
                    0,
                    &BTreeSet::from([InputModality::Text]),
                )
                .map(|route| route.channel_id),
            Ok(tenant_b_channel)
        );
        assert_eq!(
            snapshot
                .select_route_with_modalities_for_tenant(
                    "tenant-b",
                    "chat-default",
                    0,
                    &BTreeSet::from([InputModality::Image]),
                )
                .err(),
            Some(SnapshotResolveError::InputModalityUnavailable)
        );
        assert_eq!(
            snapshot
                .select_route_for_groups_in_tenant(
                    "tenant-b",
                    "chat-default",
                    0,
                    &BTreeSet::new(),
                    &BTreeSet::new(),
                    None,
                )
                .map(|route| route.channel_id),
            Ok(tenant_b_channel)
        );
        assert_eq!(
            snapshot
                .select_route_for_groups(
                    "chat-default",
                    0,
                    &BTreeSet::new(),
                    &BTreeSet::new(),
                    None,
                )
                .map(|route| route.channel_id),
            Ok(default_channel)
        );
        assert_eq!(
            snapshot
                .select_route_for_tenant("missing-tenant", "chat-default", 0)
                .err(),
            Some(SnapshotResolveError::ModelNotFound)
        );
    }

    #[test]
    fn default_partition_is_empty_not_filled_from_non_default_models() {
        let (tenant_b_assets, _, _) = tenant_llm_assets("tenant-b", 0x21_000);
        let snapshot = AssetSnapshot::build(SnapshotData {
            tenants: Vec::new(),
            revision: 51,
            assets: tenant_b_assets,
            mcp: McpSnapshotData::default(),
        })
        .expect("valid non-default-only snapshot");

        assert!(snapshot.has_tenant("default"));
        assert!(snapshot.model_target("chat-default").is_none());
        assert!(
            snapshot
                .model_target_for_tenant("tenant-b", "chat-default")
                .is_some()
        );
    }

    #[test]
    fn cross_tenant_asset_links_duplicate_ids_and_blank_tenants_are_corruption() {
        let (default_assets, default_model_id, _) = tenant_llm_assets("default", 0x30_000);
        let (tenant_b_assets, _, _) = tenant_llm_assets("tenant-b", 0x31_000);

        // Duplicate enabled model name inside one tenant.
        let mut duplicate_name_assets = tenant_b_assets.clone();
        let mut duplicate_model = duplicate_name_assets[0].clone();
        duplicate_model.id = Uuid::from_u128(0x3199);
        duplicate_name_assets.push(duplicate_model);
        assert_eq!(
            AssetSnapshot::build(SnapshotData {
                tenants: Vec::new(),
                revision: 52,
                assets: duplicate_name_assets,
                mcp: McpSnapshotData::default(),
            })
            .err(),
            Some(AssetError::SnapshotCorruption)
        );

        // Route in tenant B referencing default's model asset UUID.
        let mut cross_route_assets = default_assets.clone();
        cross_route_assets.extend(
            tenant_b_assets
                .iter()
                .filter(|item| item.kind != AssetKind::Route)
                .cloned(),
        );
        let mut cross_route = default_assets[3].clone();
        cross_route.id = Uuid::from_u128(0x3299);
        cross_route.tenant = "tenant-b".to_owned();
        assert!(matches!(
            cross_route.definition,
            AssetDefinition::Route(ref definition) if definition.model_id == default_model_id
        ));
        cross_route_assets.push(cross_route);
        assert_eq!(
            AssetSnapshot::build(SnapshotData {
                tenants: Vec::new(),
                revision: 52,
                assets: cross_route_assets,
                mcp: McpSnapshotData::default(),
            })
            .err(),
            Some(AssetError::SnapshotCorruption)
        );

        // Channel in tenant B referencing default's provider UUID.
        let mut cross_channel_assets = default_assets.clone();
        let mut foreign_channel = tenant_b_assets[2].clone();
        if let AssetDefinition::Channel(ref mut definition) = foreign_channel.definition {
            definition.provider_id = default_assets[1].id;
        }
        cross_channel_assets.push(foreign_channel);
        assert_eq!(
            AssetSnapshot::build(SnapshotData {
                tenants: Vec::new(),
                revision: 52,
                assets: cross_channel_assets,
                mcp: McpSnapshotData::default(),
            })
            .err(),
            Some(AssetError::SnapshotCorruption)
        );

        // Same asset UUID in two tenants is still corruption.
        let mut duplicate_id_assets = default_assets.clone();
        let mut reused_id = tenant_b_assets[0].clone();
        reused_id.id = default_assets[0].id;
        duplicate_id_assets.push(reused_id);
        assert_eq!(
            AssetSnapshot::build(SnapshotData {
                tenants: Vec::new(),
                revision: 52,
                assets: duplicate_id_assets,
                mcp: McpSnapshotData::default(),
            })
            .err(),
            Some(AssetError::SnapshotCorruption)
        );

        let mut blank_tenant_assets = default_assets;
        blank_tenant_assets[0].tenant = " ".to_owned();
        assert_eq!(
            AssetSnapshot::build(SnapshotData {
                tenants: Vec::new(),
                revision: 52,
                assets: blank_tenant_assets,
                mcp: McpSnapshotData::default(),
            })
            .err(),
            Some(AssetError::SnapshotCorruption)
        );
    }

    struct McpTenantFixture {
        operation_id: Uuid,
        service_id: Uuid,
        tool_version_id: Uuid,
        policy: McpPolicyRelease,
    }

    fn push_mcp_tenant(
        data: &mut McpSnapshotData,
        tenant: &str,
        base: u128,
        group_id: Uuid,
    ) -> McpTenantFixture {
        let rest_api_id = Uuid::from_u128(base + 1);
        let operation_id = Uuid::from_u128(base + 2);
        let tool_id = Uuid::from_u128(base + 3);
        let tool_version_id = Uuid::from_u128(base + 4);
        let service_id = Uuid::from_u128(base + 5);
        let service_release_id = Uuid::from_u128(base + 6);
        let policy_release_id = Uuid::from_u128(base + 7);

        data.rest_apis.push(McpSnapshotRestApi {
            id: rest_api_id,
            tenant: tenant.to_owned(),
            name: "erp-api".to_owned(),
            base_url: McpRestBaseUrl::parse("https://erp.example.test").expect("valid base URL"),
            disabled: false,
        });
        data.operations.push(McpSnapshotOperation {
            id: operation_id,
            rest_api_id,
            definition: McpRestOperationDefinition {
                name: "invoice.get".to_owned(),
                method: McpHttpMethod::Get,
                path_template: McpPathTemplate::parse("/invoices/{id}").expect("valid path"),
                query_parameters: vec!["status".to_owned()],
            },
            disabled: false,
        });
        data.tools.push(McpSnapshotTool {
            id: tool_id,
            tenant: tenant.to_owned(),
            name: "invoice.query".to_owned(),
            disabled: false,
        });
        data.tool_versions.push(McpSnapshotToolVersion {
            id: tool_version_id,
            tool_id,
            version: 1,
            definition: McpToolVersionDefinition {
                description: Some("Query an invoice".to_owned()),
                input_schema: McpInputSchema::parse(json!({
                    "type": "object",
                    "properties": {
                        "id": {"type": "integer", "minimum": 1},
                        "status": {"type": "string", "enum": ["open", "closed"]}
                    },
                    "required": ["id"],
                    "additionalProperties": false
                }))
                .expect("valid schema"),
                effect: McpToolEffect::Read,
                risk_level: McpRiskLevel::Low,
                rest_operation_id: operation_id,
                timeout_seconds: 5,
            },
            published: true,
        });
        data.services.push(McpSnapshotService {
            id: service_id,
            tenant: tenant.to_owned(),
            name: "erp".to_owned(),
            disabled: false,
            current_release: Some(McpSnapshotServiceRelease {
                id: service_release_id,
                version: 1,
                published: true,
                exposures: vec![McpSnapshotExposure {
                    public_name: "invoice.query".to_owned(),
                    tool_id,
                    tool_version_id,
                }],
            }),
        });

        let policy = McpPolicyRelease {
            id: policy_release_id,
            version: 1,
            rules: vec![
                McpPolicyRule {
                    group_id,
                    service_id,
                    tool_version_id: None,
                    action: McpAction::ServiceUse,
                    effect: McpPolicyEffect::Allow,
                },
                McpPolicyRule {
                    group_id,
                    service_id,
                    tool_version_id: Some(tool_version_id),
                    action: McpAction::ToolDiscover,
                    effect: McpPolicyEffect::Allow,
                },
                McpPolicyRule {
                    group_id,
                    service_id,
                    tool_version_id: Some(tool_version_id),
                    action: McpAction::ToolInvoke,
                    effect: McpPolicyEffect::Allow,
                },
            ],
        };
        McpTenantFixture {
            operation_id,
            service_id,
            tool_version_id,
            policy,
        }
    }

    #[test]
    fn mcp_services_and_policies_are_partitioned_by_tenant_slug() {
        let group_a = Uuid::from_u128(0xa1);
        let group_b = Uuid::from_u128(0xb1);
        let mut mcp = McpSnapshotData::default();
        let default_mcp = push_mcp_tenant(&mut mcp, "default", 0x40_000, group_a);
        let tenant_b_mcp = push_mcp_tenant(&mut mcp, "tenant-b", 0x50_000, group_b);
        mcp.policies
            .insert("default".to_owned(), default_mcp.policy.clone());
        mcp.policies
            .insert("tenant-b".to_owned(), tenant_b_mcp.policy.clone());

        let snapshot = AssetSnapshot::build(SnapshotData {
            tenants: Vec::new(),
            revision: 53,
            assets: Vec::new(),
            mcp,
        })
        .expect("valid multi-tenant MCP snapshot");

        assert_eq!(
            snapshot.mcp().service_by_name("erp").map(|s| s.id),
            Some(default_mcp.service_id)
        );
        assert_eq!(
            snapshot.mcp().policy().map(|p| p.id),
            Some(default_mcp.policy.id)
        );
        let default_mcp_view = snapshot
            .mcp_for_tenant("default")
            .expect("default MCP partition");
        assert_eq!(
            default_mcp_view.service_by_name("erp").map(|s| s.id),
            Some(default_mcp.service_id)
        );

        let b_view = snapshot
            .mcp_for_tenant("tenant-b")
            .expect("tenant-b MCP partition");
        assert_eq!(
            b_view.service_by_name("erp").map(|s| s.id),
            Some(tenant_b_mcp.service_id)
        );
        assert_eq!(b_view.policy().map(|p| p.id), Some(tenant_b_mcp.policy.id));
        let b_policy = b_view.policy().expect("tenant-b policy");
        assert!(b_policy.authorize(
            &[group_b],
            tenant_b_mcp.service_id,
            McpAction::ServiceUse,
            None
        ));
        assert!(!b_policy.authorize(
            &[group_a],
            tenant_b_mcp.service_id,
            McpAction::ServiceUse,
            None
        ));
        assert!(snapshot.mcp_for_tenant("missing").is_none());
    }

    #[test]
    fn missing_tenant_policy_is_none_and_never_inherits_default_policy() {
        let group_a = Uuid::from_u128(0xa1);
        let group_b = Uuid::from_u128(0xb1);
        let mut mcp = McpSnapshotData::default();
        let default_mcp = push_mcp_tenant(&mut mcp, "default", 0x60_000, group_a);
        let _tenant_b_mcp = push_mcp_tenant(&mut mcp, "tenant-b", 0x70_000, group_b);
        mcp.policies
            .insert("default".to_owned(), default_mcp.policy);
        mcp.policies.insert(
            "policy-only".to_owned(),
            McpPolicyRelease {
                id: Uuid::from_u128(0x7999),
                version: 1,
                rules: Vec::new(),
            },
        );

        let snapshot = AssetSnapshot::build(SnapshotData {
            tenants: Vec::new(),
            revision: 54,
            assets: Vec::new(),
            mcp,
        })
        .expect("tenant without policy still builds");

        assert!(snapshot.mcp().policy().is_some());
        let b_view = snapshot
            .mcp_for_tenant("tenant-b")
            .expect("tenant-b bucket");
        assert!(b_view.service_by_name("erp").is_some());
        assert!(b_view.policy().is_none());
        assert!(snapshot.has_tenant("policy-only"));
        assert!(
            snapshot
                .mcp_for_tenant("policy-only")
                .and_then(|view| view.service_by_name("erp"))
                .is_none()
        );
    }

    #[test]
    fn cross_tenant_mcp_links_and_policy_references_are_corruption() {
        let group_a = Uuid::from_u128(0xa1);
        let group_b = Uuid::from_u128(0xb1);

        // Policy for tenant B referencing default's service.
        let mut bad_policy_service = McpSnapshotData::default();
        let default_a = push_mcp_tenant(&mut bad_policy_service, "default", 0x80_000, group_a);
        let mut b_policy =
            push_mcp_tenant(&mut bad_policy_service, "tenant-b", 0x81_000, group_b).policy;
        b_policy.rules[0].service_id = default_a.service_id;
        bad_policy_service
            .policies
            .insert("tenant-b".to_owned(), b_policy);
        assert_eq!(
            AssetSnapshot::build(SnapshotData {
                tenants: Vec::new(),
                revision: 55,
                assets: Vec::new(),
                mcp: bad_policy_service,
            })
            .err(),
            Some(AssetError::SnapshotCorruption)
        );

        // Policy for tenant B referencing default's tool version on ToolInvoke.
        let mut bad_policy_version = McpSnapshotData::default();
        let default_b = push_mcp_tenant(&mut bad_policy_version, "default", 0x82_000, group_a);
        let mut b_policy =
            push_mcp_tenant(&mut bad_policy_version, "tenant-b", 0x83_000, group_b).policy;
        b_policy.rules[2].tool_version_id = Some(default_b.tool_version_id);
        bad_policy_version
            .policies
            .insert("tenant-b".to_owned(), b_policy);
        assert_eq!(
            AssetSnapshot::build(SnapshotData {
                tenants: Vec::new(),
                revision: 55,
                assets: Vec::new(),
                mcp: bad_policy_version,
            })
            .err(),
            Some(AssetError::SnapshotCorruption)
        );

        // Tenant B service release exposing default's tool version.
        let mut bad_exposure = McpSnapshotData::default();
        let default_c = push_mcp_tenant(&mut bad_exposure, "default", 0x84_000, group_a);
        push_mcp_tenant(&mut bad_exposure, "tenant-b", 0x85_000, group_b);
        bad_exposure.services[1]
            .current_release
            .as_mut()
            .expect("release")
            .exposures[0]
            .tool_version_id = default_c.tool_version_id;
        assert_eq!(
            AssetSnapshot::build(SnapshotData {
                tenants: Vec::new(),
                revision: 55,
                assets: Vec::new(),
                mcp: bad_exposure,
            })
            .err(),
            Some(AssetError::SnapshotCorruption)
        );

        // Tenant B tool version bound to default's REST operation.
        let mut bad_operation = McpSnapshotData::default();
        let default_d = push_mcp_tenant(&mut bad_operation, "default", 0x86_000, group_a);
        push_mcp_tenant(&mut bad_operation, "tenant-b", 0x87_000, group_b);
        bad_operation.tool_versions[1].definition.rest_operation_id = default_d.operation_id;
        assert_eq!(
            AssetSnapshot::build(SnapshotData {
                tenants: Vec::new(),
                revision: 55,
                assets: Vec::new(),
                mcp: bad_operation,
            })
            .err(),
            Some(AssetError::SnapshotCorruption)
        );

        // Orphan operation without its parent REST API in the same slice.
        let mut orphan_operation = McpSnapshotData::default();
        push_mcp_tenant(&mut orphan_operation, "tenant-b", 0x88_000, group_b);
        orphan_operation.operations[0].rest_api_id = Uuid::from_u128(0x99999);
        assert_eq!(
            AssetSnapshot::build(SnapshotData {
                tenants: Vec::new(),
                revision: 55,
                assets: Vec::new(),
                mcp: orphan_operation,
            })
            .err(),
            Some(AssetError::SnapshotCorruption)
        );
    }

    #[test]
    fn declared_empty_tenants_materialize_partitions_and_validate_unique_slugs() {
        let snapshot = AssetSnapshot::build(SnapshotData {
            tenants: vec!["tenant-empty".to_owned()],
            revision: 56,
            assets: Vec::new(),
            mcp: McpSnapshotData::default(),
        })
        .expect("declared empty tenant builds");

        assert!(snapshot.has_tenant("tenant-empty"));
        assert!(snapshot.has_tenant("default"));
        assert!(!snapshot.has_tenant("undeclared"));
        assert!(
            snapshot
                .model_target_for_tenant("tenant-empty", "chat-default")
                .is_none()
        );
        assert_eq!(
            snapshot
                .select_route_for_tenant("tenant-empty", "chat-default", 0)
                .err(),
            Some(SnapshotResolveError::ModelNotFound)
        );
        let mcp = snapshot
            .mcp_for_tenant("tenant-empty")
            .expect("empty MCP view");
        assert!(mcp.service_by_name("erp").is_none());
        assert!(mcp.policy().is_none());

        for invalid_slugs in [
            vec!["tenant-empty".to_owned(), "tenant-empty".to_owned()],
            vec![" ".to_owned()],
        ] {
            assert_eq!(
                AssetSnapshot::build(SnapshotData {
                    tenants: invalid_slugs,
                    revision: 57,
                    assets: Vec::new(),
                    mcp: McpSnapshotData::default(),
                })
                .err(),
                Some(AssetError::SnapshotCorruption)
            );
        }
    }
}
