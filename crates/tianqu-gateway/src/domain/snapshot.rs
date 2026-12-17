use std::collections::{BTreeMap, BTreeSet};

use uuid::Uuid;

use super::asset::{
    AssetDefinition, AssetError, AssetKind, ModelDefinition, ProviderDefinition,
    validate_asset_name,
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
}

#[derive(Clone, Debug)]
pub(crate) struct SnapshotModel {
    pub(crate) id: Uuid,
    pub(crate) definition: ModelDefinition,
}

#[derive(Clone, Debug)]
pub(crate) struct SnapshotProvider {
    pub(crate) id: Uuid,
    pub(crate) definition: ProviderDefinition,
}

#[derive(Clone, Debug)]
pub(crate) struct WeightedProvider {
    pub(crate) provider: SnapshotProvider,
    pub(crate) weight: u32,
}

#[derive(Clone, Debug)]
pub(crate) struct SnapshotRoute {
    pub(crate) id: Uuid,
    pub(crate) model_id: Uuid,
    pub(crate) candidates: Vec<WeightedProvider>,
}

#[derive(Clone, Debug)]
pub(crate) struct AssetSnapshot {
    revision: u64,
    models: BTreeMap<String, SnapshotModel>,
    routes: BTreeMap<Uuid, SnapshotRoute>,
}

impl AssetSnapshot {
    pub(crate) fn build(data: SnapshotData) -> Result<Self, AssetError> {
        let mut ids = BTreeSet::new();
        let mut assets = BTreeMap::new();
        for asset in &data.assets {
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

        let mut models = BTreeMap::new();
        let mut providers = BTreeMap::new();
        for asset in &data.assets {
            if asset.disabled {
                continue;
            }
            match &asset.definition {
                AssetDefinition::Model(definition) => {
                    let model = SnapshotModel {
                        id: asset.id,
                        definition: definition.clone(),
                    };
                    if models.insert(asset.name.clone(), model).is_some() {
                        return Err(AssetError::SnapshotCorruption);
                    }
                }
                AssetDefinition::Provider(definition) => {
                    providers.insert(
                        asset.id,
                        SnapshotProvider {
                            id: asset.id,
                            definition: definition.clone(),
                        },
                    );
                }
                AssetDefinition::Route(_) => {}
            }
        }

        let mut routes = BTreeMap::new();
        for asset in &data.assets {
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
                let provider = assets
                    .get(&candidate.provider_id)
                    .ok_or(AssetError::SnapshotCorruption)?;
                if provider.kind != AssetKind::Provider || provider.tenant != asset.tenant {
                    return Err(AssetError::SnapshotCorruption);
                }
                if !provider.disabled {
                    let provider = providers
                        .get(&provider.id)
                        .ok_or(AssetError::SnapshotCorruption)?
                        .clone();
                    let Some(provider_model_id) = candidate.provider_model_id else {
                        // Legacy routes remain readable but have no usable upstream
                        // binding. Excluding the candidate fails closed without
                        // taking the entire snapshot offline.
                        continue;
                    };
                    provider
                        .definition
                        .model(provider_model_id)
                        .ok_or(AssetError::SnapshotCorruption)?;
                    resolved_candidates.push(WeightedProvider {
                        provider,
                        weight: candidate.weight,
                    });
                }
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
            revision: data.revision,
            models,
            routes,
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
                selection
                    .provider
                    .validate()
                    .map_err(|_| AssetError::SnapshotCorruption)?;
                if selection.route_id != route.id
                    || selection.model_id != model.id
                    || !route
                        .candidates
                        .iter()
                        .any(|candidate| candidate.provider.id == selection.provider_id)
                {
                    return Err(AssetError::SnapshotCorruption);
                }
            }
        }
        for (model_id, route) in &self.routes {
            if route.model_id != *model_id || route.id.is_nil() {
                return Err(AssetError::SnapshotCorruption);
            }
        }
        Ok(())
    }

    pub(crate) const fn revision(&self) -> u64 {
        self.revision
    }

    pub(crate) fn select_route(
        &self,
        logical_model: &str,
        ticket: u64,
    ) -> Result<RouteSelection, SnapshotResolveError> {
        let model = self
            .models
            .get(logical_model)
            .ok_or(SnapshotResolveError::ModelNotFound)?;
        let route = self
            .routes
            .get(&model.id)
            .ok_or(SnapshotResolveError::RouteUnavailable)?;
        let total_weight = route.candidates.iter().try_fold(0_u64, |total, candidate| {
            total.checked_add(u64::from(candidate.weight))
        });
        let total_weight = total_weight.ok_or(SnapshotResolveError::RouteUnavailable)?;
        if total_weight == 0 {
            return Err(SnapshotResolveError::RouteUnavailable);
        }
        let selected = ticket % total_weight;
        let mut upper_bound = 0_u64;
        for candidate in &route.candidates {
            upper_bound = upper_bound
                .checked_add(u64::from(candidate.weight))
                .ok_or(SnapshotResolveError::RouteUnavailable)?;
            if selected < upper_bound {
                return Ok(RouteSelection {
                    route_id: route.id,
                    model_id: model.id,
                    provider_id: candidate.provider.id,
                    provider: candidate.provider.definition.clone(),
                });
            }
        }
        Err(SnapshotResolveError::RouteUnavailable)
    }
}

#[derive(Clone, Debug)]
pub(crate) struct RouteSelection {
    pub(crate) route_id: Uuid,
    pub(crate) model_id: Uuid,
    pub(crate) provider_id: Uuid,
    pub(crate) provider: ProviderDefinition,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, thiserror::Error)]
pub(crate) enum SnapshotResolveError {
    #[error("the logical model is not present in the active snapshot")]
    ModelNotFound,
    #[error("the logical model has no active route candidates")]
    RouteUnavailable,
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;
    use crate::domain::asset::{
        InputModality, ModelCapability, ProviderBaseUrl, ProviderDefinition,
        ProviderModelDefinition, ProviderProtocol, RouteCandidate, RouteDefinition,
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
                capabilities: BTreeSet::from([ModelCapability::TextChat]),
                max_context_tokens: 32_000,
                max_request_bytes: 1024,
            }),
        )
    }

    fn provider(id: Uuid, name: &str) -> SnapshotAsset {
        asset(
            id,
            AssetKind::Provider,
            name,
            AssetDefinition::Provider(ProviderDefinition {
                protocol: ProviderProtocol::AnthropicMessages,
                base_url: ProviderBaseUrl::parse("https://provider.example.com")
                    .expect("valid URL"),
                display_name: None,
                models: vec![ProviderModelDefinition {
                    provider_model_id: id,
                    upstream_model: "upstream-chat".to_owned(),
                    display_name: None,
                    max_context_tokens: 32_000,
                    max_output_tokens: 8_000,
                    input_modalities: BTreeSet::from([InputModality::Text]),
                    reasoning: None,
                    position: 0,
                }],
            }),
        )
    }

    #[test]
    fn weighted_selection_is_deterministic_and_disabled_candidates_are_filtered() {
        let model_id = Uuid::new_v4();
        let first_id = Uuid::new_v4();
        let second_id = Uuid::new_v4();
        let route_id = Uuid::new_v4();
        let route = asset(
            route_id,
            AssetKind::Route,
            "chat-route",
            AssetDefinition::Route(RouteDefinition {
                model_id,
                candidates: vec![
                    RouteCandidate {
                        provider_id: first_id,
                        provider_model_id: Some(first_id),
                        weight: 1,
                    },
                    RouteCandidate {
                        provider_id: second_id,
                        provider_model_id: Some(second_id),
                        weight: 2,
                    },
                ],
            }),
        );
        let snapshot = AssetSnapshot::build(SnapshotData {
            revision: 7,
            assets: vec![
                model(model_id),
                provider(first_id, "first"),
                provider(second_id, "second"),
                route.clone(),
            ],
        })
        .expect("valid snapshot");
        assert_eq!(snapshot.revision(), 7);
        assert_eq!(
            snapshot
                .select_route("chat-default", 0)
                .expect("route")
                .provider_id,
            first_id
        );
        assert_eq!(
            snapshot
                .select_route("chat-default", 1)
                .expect("route")
                .provider_id,
            second_id
        );
        assert_eq!(
            snapshot
                .select_route("chat-default", 2)
                .expect("route")
                .provider_id,
            second_id
        );

        let mut disabled_first = provider(first_id, "first");
        disabled_first.disabled = true;
        let snapshot = AssetSnapshot::build(SnapshotData {
            revision: 8,
            assets: vec![
                model(model_id),
                disabled_first,
                provider(second_id, "second"),
                route,
            ],
        })
        .expect("disabled candidate is excluded");
        assert_eq!(
            snapshot
                .select_route("chat-default", 0)
                .expect("route")
                .provider_id,
            second_id
        );
    }

    #[test]
    fn unbound_legacy_route_candidates_are_unavailable_without_corrupting_the_snapshot() {
        let model_id = Uuid::new_v4();
        let provider_id = Uuid::new_v4();
        let route = asset(
            Uuid::new_v4(),
            AssetKind::Route,
            "legacy-route",
            AssetDefinition::Route(RouteDefinition {
                model_id,
                candidates: vec![RouteCandidate {
                    provider_id,
                    provider_model_id: None,
                    weight: 1,
                }],
            }),
        );
        let snapshot = AssetSnapshot::build(SnapshotData {
            revision: 10,
            assets: vec![model(model_id), provider(provider_id, "legacy"), route],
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
                    provider_id: Uuid::new_v4(),
                    provider_model_id: None,
                    weight: 1,
                }],
            }),
        );
        assert_eq!(
            AssetSnapshot::build(SnapshotData {
                revision: 9,
                assets: vec![model(model_id), route],
            })
            .err(),
            Some(AssetError::SnapshotCorruption)
        );
    }

    #[test]
    fn disabled_routes_with_stale_provider_bindings_do_not_corrupt_the_snapshot() {
        let model_id = Uuid::new_v4();
        let provider_id = Uuid::new_v4();
        let mut disabled_route = asset(
            Uuid::new_v4(),
            AssetKind::Route,
            "disabled-route",
            AssetDefinition::Route(RouteDefinition {
                model_id,
                candidates: vec![RouteCandidate {
                    provider_id,
                    provider_model_id: Some(Uuid::new_v4()),
                    weight: 1,
                }],
            }),
        );
        disabled_route.disabled = true;
        let empty_provider = asset(
            provider_id,
            AssetKind::Provider,
            "empty-provider",
            AssetDefinition::Provider(ProviderDefinition {
                protocol: ProviderProtocol::AnthropicMessages,
                base_url: ProviderBaseUrl::parse("https://provider.example.com")
                    .expect("valid URL"),
                display_name: None,
                models: Vec::new(),
            }),
        );
        let snapshot = AssetSnapshot::build(SnapshotData {
            revision: 11,
            assets: vec![model(model_id), empty_provider, disabled_route],
        })
        .expect("a disabled route must not take the snapshot offline");
        assert_eq!(
            snapshot.select_route("chat-default", 0).err(),
            Some(SnapshotResolveError::RouteUnavailable)
        );
    }
}
