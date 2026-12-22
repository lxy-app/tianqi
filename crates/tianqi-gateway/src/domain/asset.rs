use std::{
    collections::BTreeSet,
    net::{Ipv4Addr, Ipv6Addr},
};

use time::OffsetDateTime;
use url::{Host, Url};
use uuid::Uuid;

use super::pricing::ModelPricing;

const MAX_ASSET_NAME_BYTES: usize = 100;
const MAX_MODEL_NAME_BYTES: usize = 64;
const MAX_PROVIDER_BASE_URL_BYTES: usize = 2048;
const MAX_PROVIDER_MODELS: usize = 500;
const MAX_PROVIDER_MODEL_ID_BYTES: usize = 256;
const MAX_DISPLAY_NAME_CHARS: usize = 100;
const MAX_REASONING_LEVELS: usize = 8;
const MAX_REASONING_VALUE_BYTES: usize = 100;
const MAX_ROUTE_CANDIDATES: usize = 32;
pub(crate) const MAX_MODEL_REQUEST_BYTES: u32 = 4 * 1024 * 1024;

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub(crate) enum AssetKind {
    Model,
    Provider,
    Channel,
    Route,
}

impl AssetKind {
    pub(crate) const ALL: [Self; 4] = [Self::Model, Self::Provider, Self::Channel, Self::Route];

    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            Self::Model => "model",
            Self::Provider => "provider",
            Self::Channel => "channel",
            Self::Route => "route",
        }
    }

    pub(crate) fn from_str(value: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.as_str() == value)
    }
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub(crate) enum ProviderProtocol {
    AnthropicMessages,
    OpenAiCompatible,
}

impl ProviderProtocol {
    pub(crate) const ALL: [Self; 2] = [Self::AnthropicMessages, Self::OpenAiCompatible];

    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            Self::AnthropicMessages => "anthropic_messages",
            Self::OpenAiCompatible => "openai_compatible",
        }
    }

    pub(crate) fn from_str(value: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|protocol| protocol.as_str() == value)
    }
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub(crate) enum InputModality {
    Text,
    Image,
}

impl InputModality {
    pub(crate) const ALL: [Self; 2] = [Self::Text, Self::Image];

    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            Self::Text => "text",
            Self::Image => "image",
        }
    }

    pub(crate) fn from_str(value: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.as_str() == value)
    }
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub(crate) enum ReasoningLevelKey {
    Off,
    Low,
    Medium,
    High,
    Max,
}

impl ReasoningLevelKey {
    pub(crate) const ALL: [Self; 5] = [Self::Off, Self::Low, Self::Medium, Self::High, Self::Max];

    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Low => "low",
            Self::Medium => "medium",
            Self::High => "high",
            Self::Max => "max",
        }
    }

    pub(crate) fn from_str(value: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|level| level.as_str() == value)
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct ReasoningLevel {
    pub(crate) level: ReasoningLevelKey,
    pub(crate) api_value: Option<String>,
}

impl ReasoningLevel {
    fn validate(&self) -> Result<(), AssetError> {
        match (self.level, self.api_value.as_deref()) {
            (ReasoningLevelKey::Off, None) => Ok(()),
            (ReasoningLevelKey::Off, Some(value)) | (_, Some(value)) => {
                validate_reasoning_value(value)
            }
            (_, None) => Err(AssetError::MissingReasoningValue { level: self.level }),
        }
    }
}

fn validate_reasoning_value(value: &str) -> Result<(), AssetError> {
    if value.trim().is_empty()
        || value != value.trim()
        || value.len() > MAX_REASONING_VALUE_BYTES
        || value.chars().any(char::is_control)
    {
        return Err(AssetError::InvalidReasoningValue);
    }
    Ok(())
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct ProviderReasoning {
    pub(crate) levels: Vec<ReasoningLevel>,
}

impl ProviderReasoning {
    fn validate(&self) -> Result<(), AssetError> {
        if self.levels.is_empty() || self.levels.len() > MAX_REASONING_LEVELS {
            return Err(AssetError::InvalidReasoningLevelCount);
        }
        let mut levels = BTreeSet::new();
        for level in &self.levels {
            if !levels.insert(level.level) {
                return Err(AssetError::DuplicateReasoningLevel { level: level.level });
            }
            level.validate()?;
        }
        Ok(())
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct ProviderModelDefinition {
    pub(crate) provider_model_id: Uuid,
    pub(crate) upstream_model: String,
    pub(crate) display_name: Option<String>,
    pub(crate) max_context_tokens: u32,
    pub(crate) max_output_tokens: u32,
    pub(crate) input_modalities: BTreeSet<InputModality>,
    pub(crate) reasoning: Option<ProviderReasoning>,
    pub(crate) position: u32,
}

impl ProviderModelDefinition {
    fn validate(&self) -> Result<(), AssetError> {
        if self.provider_model_id.is_nil() {
            return Err(AssetError::InvalidProviderModelId);
        }
        if self.upstream_model.trim().is_empty()
            || self.upstream_model != self.upstream_model.trim()
            || self.upstream_model.len() > MAX_PROVIDER_MODEL_ID_BYTES
            || self.upstream_model.chars().any(char::is_control)
        {
            return Err(AssetError::InvalidUpstreamModel);
        }
        if let Some(display_name) = &self.display_name {
            validate_provider_display_name(display_name)?;
        }
        if self.max_context_tokens == 0 {
            return Err(AssetError::InvalidProviderContextLimit);
        }
        if self.max_output_tokens == 0 || self.max_output_tokens > self.max_context_tokens {
            return Err(AssetError::InvalidProviderOutputLimit);
        }
        if self.input_modalities.is_empty() {
            return Err(AssetError::EmptyInputModalities);
        }
        if let Some(reasoning) = &self.reasoning {
            reasoning.validate()?;
        }
        Ok(())
    }
}

fn is_valid_display_name(value: &str) -> bool {
    value == value.trim()
        && !value.is_empty()
        && value.chars().count() <= MAX_DISPLAY_NAME_CHARS
        && !value.chars().any(char::is_control)
}

fn validate_provider_display_name(value: &str) -> Result<(), AssetError> {
    if is_valid_display_name(value) {
        Ok(())
    } else {
        Err(AssetError::InvalidProviderDisplayName)
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct ModelDefinition {
    pub(crate) display_name: Option<String>,
    pub(crate) max_context_tokens: u32,
    pub(crate) max_request_bytes: u32,
    pub(crate) pricing: ModelPricing,
}

impl ModelDefinition {
    pub(crate) fn validate(&self) -> Result<(), AssetError> {
        if let Some(display_name) = &self.display_name
            && !is_valid_display_name(display_name)
        {
            return Err(AssetError::InvalidModelDisplayName);
        }
        if self.max_context_tokens == 0 {
            return Err(AssetError::InvalidContextTokenLimit);
        }
        if !(1..=MAX_MODEL_REQUEST_BYTES).contains(&self.max_request_bytes) {
            return Err(AssetError::InvalidRequestByteLimit);
        }
        self.pricing
            .validate()
            .map_err(|_| AssetError::InvalidModelPricing)?;
        Ok(())
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct ProviderBaseUrl(Url);

impl ProviderBaseUrl {
    pub(crate) fn parse(value: &str) -> Result<Self, AssetError> {
        if value.len() > MAX_PROVIDER_BASE_URL_BYTES {
            return Err(AssetError::ProviderBaseUrlTooLong);
        }
        let url = Url::parse(value).map_err(|_| AssetError::InvalidProviderBaseUrlSyntax)?;
        if url.as_str().len() > MAX_PROVIDER_BASE_URL_BYTES {
            return Err(AssetError::ProviderBaseUrlTooLong);
        }
        if !matches!(url.scheme(), "http" | "https") {
            return Err(AssetError::UnsupportedProviderBaseUrlScheme);
        }
        if !url.username().is_empty() || url.password().is_some() {
            return Err(AssetError::ProviderBaseUrlUserInfo);
        }
        if url.query().is_some() {
            return Err(AssetError::ProviderBaseUrlQuery);
        }
        if url.fragment().is_some() {
            return Err(AssetError::ProviderBaseUrlFragment);
        }

        let is_local = match url.host() {
            Some(Host::Domain(domain)) => domain == "localhost",
            Some(Host::Ipv4(address)) => validate_ipv4_target(address)?,
            Some(Host::Ipv6(address)) => {
                if address.to_ipv4_mapped().is_some() {
                    return Err(AssetError::ProviderBaseUrlMappedAddress);
                }
                validate_ipv6_target(address)?
            }
            None => return Err(AssetError::ProviderBaseUrlMissingHost),
        };

        if url.scheme() == "http" && !is_local {
            return Err(AssetError::ProviderBaseUrlRequiresLocalDevelopment);
        }
        if !is_local && url.scheme() != "https" {
            return Err(AssetError::ProviderBaseUrlRequiresHttps);
        }
        if !is_local && url.port().is_some_and(|port| port != 443) {
            return Err(AssetError::ProviderBaseUrlInvalidPort);
        }

        Ok(Self(url))
    }

    pub(crate) fn as_str(&self) -> &str {
        self.0.as_str()
    }

    pub(crate) fn url(&self) -> &Url {
        &self.0
    }
}

// DNS results and redirects must be checked again by the outbound adapter. This
// constructor validates only the literal target stored in an asset version.
fn validate_ipv4_target(address: Ipv4Addr) -> Result<bool, AssetError> {
    if address.is_loopback() {
        return Ok(true);
    }
    if is_ipv4_metadata(address) {
        return Err(AssetError::ProviderBaseUrlMetadataAddress);
    }
    if address.is_link_local() {
        return Err(AssetError::ProviderBaseUrlLinkLocalAddress);
    }
    if address.is_unspecified() {
        return Err(AssetError::ProviderBaseUrlUnspecifiedAddress);
    }
    if address.is_multicast() || address == Ipv4Addr::BROADCAST {
        return Err(AssetError::ProviderBaseUrlMulticastAddress);
    }
    Ok(false)
}

fn validate_ipv6_target(address: Ipv6Addr) -> Result<bool, AssetError> {
    if address.is_loopback() {
        return Ok(true);
    }
    if is_ipv6_metadata(address) {
        return Err(AssetError::ProviderBaseUrlMetadataAddress);
    }
    if address.is_unicast_link_local() {
        return Err(AssetError::ProviderBaseUrlLinkLocalAddress);
    }
    if address.is_unspecified() {
        return Err(AssetError::ProviderBaseUrlUnspecifiedAddress);
    }
    if address.is_multicast() {
        return Err(AssetError::ProviderBaseUrlMulticastAddress);
    }
    Ok(false)
}

fn is_ipv4_metadata(address: Ipv4Addr) -> bool {
    address == Ipv4Addr::new(169, 254, 169, 254) || address == Ipv4Addr::new(100, 100, 100, 200)
}

fn is_ipv6_metadata(address: Ipv6Addr) -> bool {
    address == Ipv6Addr::new(0xfd00, 0xec2, 0, 0, 0, 0, 0, 0x254)
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct ProviderDefinition {
    pub(crate) display_name: Option<String>,
    pub(crate) protocol: ProviderProtocol,
    pub(crate) base_url: ProviderBaseUrl,
    pub(crate) models: Vec<ProviderModelDefinition>,
}

impl ProviderDefinition {
    pub(crate) fn validate(&self) -> Result<(), AssetError> {
        if let Some(display_name) = &self.display_name {
            validate_provider_display_name(display_name)?;
        }
        if self.models.len() > MAX_PROVIDER_MODELS {
            return Err(AssetError::TooManyProviderModels);
        }
        let mut ids = BTreeSet::new();
        let mut upstream_models = BTreeSet::new();
        for (index, model) in self.models.iter().enumerate() {
            if model.position != u32::try_from(index).unwrap_or(u32::MAX) {
                return Err(AssetError::InvalidProviderModelPosition);
            }
            if !ids.insert(model.provider_model_id) {
                return Err(AssetError::DuplicateProviderModelId {
                    provider_model_id: model.provider_model_id,
                });
            }
            if !upstream_models.insert(model.upstream_model.as_str()) {
                return Err(AssetError::DuplicateUpstreamModel {
                    upstream_model: model.upstream_model.clone(),
                });
            }
            model.validate()?;
        }
        Ok(())
    }

    pub(crate) fn model(&self, provider_model_id: Uuid) -> Option<&ProviderModelDefinition> {
        self.models
            .iter()
            .find(|model| model.provider_model_id == provider_model_id)
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct ChannelModelDefinition {
    pub(crate) channel_model_id: Uuid,
    pub(crate) provider_model_id: Uuid,
    pub(crate) upstream_model: String,
    pub(crate) disabled: bool,
    pub(crate) position: u32,
}

impl ChannelModelDefinition {
    fn validate(&self) -> Result<(), AssetError> {
        if self.channel_model_id.is_nil() {
            return Err(AssetError::InvalidChannelModelId);
        }
        if self.provider_model_id.is_nil() {
            return Err(AssetError::InvalidChannelModelProvider);
        }
        validate_provider_upstream_model(&self.upstream_model)?;
        Ok(())
    }
}

fn validate_provider_upstream_model(value: &str) -> Result<(), AssetError> {
    if value.trim().is_empty()
        || value != value.trim()
        || value.len() > MAX_PROVIDER_MODEL_ID_BYTES
        || value.chars().any(char::is_control)
    {
        return Err(AssetError::InvalidUpstreamModel);
    }
    Ok(())
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct ChannelDefinition {
    pub(crate) provider_id: Uuid,
    pub(crate) account_label: Option<String>,
    pub(crate) plan_label: Option<String>,
    pub(crate) models: Vec<ChannelModelDefinition>,
}

impl ChannelDefinition {
    pub(crate) fn validate(&self) -> Result<(), AssetError> {
        if self.provider_id.is_nil() {
            return Err(AssetError::InvalidChannelProvider);
        }
        if let Some(account_label) = &self.account_label {
            validate_channel_label(account_label)?;
        }
        if let Some(plan_label) = &self.plan_label {
            validate_channel_label(plan_label)?;
        }
        if self.models.len() > MAX_PROVIDER_MODELS {
            return Err(AssetError::TooManyChannelModels);
        }
        let mut ids = BTreeSet::new();
        let mut provider_models = BTreeSet::new();
        let mut upstream_models = BTreeSet::new();
        for (index, model) in self.models.iter().enumerate() {
            if model.position != u32::try_from(index).unwrap_or(u32::MAX) {
                return Err(AssetError::InvalidChannelModelPosition);
            }
            if !ids.insert(model.channel_model_id) {
                return Err(AssetError::DuplicateChannelModelId {
                    channel_model_id: model.channel_model_id,
                });
            }
            if !provider_models.insert(model.provider_model_id) {
                return Err(AssetError::DuplicateChannelProviderModel {
                    provider_model_id: model.provider_model_id,
                });
            }
            if !upstream_models.insert(model.upstream_model.as_str()) {
                return Err(AssetError::DuplicateChannelUpstreamModel {
                    upstream_model: model.upstream_model.clone(),
                });
            }
            model.validate()?;
        }
        Ok(())
    }

    pub(crate) fn model(&self, channel_model_id: Uuid) -> Option<&ChannelModelDefinition> {
        self.models
            .iter()
            .find(|model| model.channel_model_id == channel_model_id)
    }
}

fn validate_channel_label(value: &str) -> Result<(), AssetError> {
    if value.trim().is_empty()
        || value != value.trim()
        || value.len() > MAX_ASSET_NAME_BYTES
        || value.chars().any(char::is_control)
    {
        return Err(AssetError::InvalidChannelLabel);
    }
    Ok(())
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct RouteCandidate {
    pub(crate) channel_id: Uuid,
    pub(crate) channel_model_id: Option<Uuid>,
    pub(crate) weight: u32,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct RouteDefinition {
    pub(crate) model_id: Uuid,
    pub(crate) group_id: Option<Uuid>,
    pub(crate) priority: Option<u32>,
    pub(crate) candidates: Vec<RouteCandidate>,
}

impl RouteDefinition {
    pub(crate) fn validate(&self) -> Result<(), AssetError> {
        match (self.group_id, self.priority) {
            (None, None) => {}
            (Some(group_id), Some(priority))
                if !group_id.is_nil() && (1..=10000).contains(&priority) => {}
            _ => return Err(AssetError::InvalidRouteScope),
        }
        if self.candidates.is_empty() || self.candidates.len() > MAX_ROUTE_CANDIDATES {
            return Err(AssetError::InvalidRouteCandidateCount);
        }

        let mut channels = BTreeSet::new();
        for candidate in &self.candidates {
            if candidate.weight == 0 {
                return Err(AssetError::ZeroRouteWeight {
                    channel_id: candidate.channel_id,
                });
            }
            if !channels.insert(candidate.channel_id) {
                return Err(AssetError::DuplicateRouteChannel {
                    channel_id: candidate.channel_id,
                });
            }
        }
        self.total_weight().map(|_| ())
    }

    pub(crate) fn total_weight(&self) -> Result<u64, AssetError> {
        self.candidates.iter().try_fold(0_u64, |total, candidate| {
            total
                .checked_add(u64::from(candidate.weight))
                .ok_or(AssetError::RouteWeightOverflow)
        })
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) enum AssetDefinition {
    Model(ModelDefinition),
    Provider(ProviderDefinition),
    Channel(ChannelDefinition),
    Route(RouteDefinition),
}

impl AssetDefinition {
    pub(crate) const fn kind(&self) -> AssetKind {
        match self {
            Self::Model(_) => AssetKind::Model,
            Self::Provider(_) => AssetKind::Provider,
            Self::Channel(_) => AssetKind::Channel,
            Self::Route(_) => AssetKind::Route,
        }
    }

    pub(crate) fn validate(&self) -> Result<(), AssetError> {
        match self {
            Self::Model(definition) => definition.validate(),
            Self::Provider(definition) => definition.validate(),
            Self::Channel(definition) => definition.validate(),
            Self::Route(definition) => definition.validate(),
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct Asset {
    pub(crate) id: Uuid,
    pub(crate) tenant: String,
    pub(crate) kind: AssetKind,
    pub(crate) name: String,
    pub(crate) disabled_at: Option<OffsetDateTime>,
    pub(crate) definition: AssetDefinition,
    pub(crate) created_at: OffsetDateTime,
    pub(crate) updated_at: OffsetDateTime,
}

impl Asset {
    pub(crate) fn create(
        id: Uuid,
        tenant: String,
        kind: AssetKind,
        name: String,
        definition: AssetDefinition,
        now: OffsetDateTime,
    ) -> Result<Self, AssetError> {
        if tenant.trim().is_empty() {
            return Err(AssetError::EmptyTenant);
        }
        validate_asset_name(kind, &name)?;
        if definition.kind() != kind {
            return Err(AssetError::DefinitionKindMismatch {
                expected: kind,
                actual: definition.kind(),
            });
        }
        definition.validate()?;
        Ok(Self {
            id,
            tenant,
            kind,
            name,
            disabled_at: None,
            definition,
            created_at: now,
            updated_at: now,
        })
    }

    pub(crate) fn update(
        &mut self,
        name: Option<String>,
        definition: AssetDefinition,
        now: OffsetDateTime,
    ) -> Result<UpdatePlan, AssetError> {
        if definition.kind() != self.kind {
            return Err(AssetError::DefinitionKindMismatch {
                expected: self.kind,
                actual: definition.kind(),
            });
        }
        if name.is_some() && self.kind != AssetKind::Model {
            return Err(AssetError::RenameNotSupported { kind: self.kind });
        }
        if let Some(name) = &name {
            validate_asset_name(self.kind, name)?;
        }
        definition.validate()?;
        let new_name = name.as_deref().filter(|name| *name != self.name);
        let changed =
            new_name.is_some() || self.definition != definition || self.disabled_at.is_some();
        if changed {
            if let Some(name) = new_name {
                self.name = name.to_owned();
            }
            self.definition = definition.clone();
            self.disabled_at = None;
            self.updated_at = now;
        }
        Ok(UpdatePlan {
            name: new_name.map(str::to_owned),
            definition,
            changed,
        })
    }

    pub(crate) fn disable(&mut self, now: OffsetDateTime) -> DisablePlan {
        if let Some(disabled_at) = self.disabled_at {
            return DisablePlan {
                disabled_at,
                changed: false,
            };
        }
        self.disabled_at = Some(now);
        self.updated_at = now;
        DisablePlan {
            disabled_at: now,
            changed: true,
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct UpdatePlan {
    /// The new asset name, set only when the update renames the asset.
    pub(crate) name: Option<String>,
    pub(crate) definition: AssetDefinition,
    pub(crate) changed: bool,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct DisablePlan {
    pub(crate) disabled_at: OffsetDateTime,
    pub(crate) changed: bool,
}

pub(crate) fn validate_asset_name(kind: AssetKind, name: &str) -> Result<(), AssetError> {
    if name.trim().is_empty() {
        return Err(AssetError::EmptyAssetName { kind });
    }
    if name.len() > MAX_ASSET_NAME_BYTES {
        return Err(AssetError::AssetNameTooLong { kind });
    }

    match kind {
        AssetKind::Model => {
            let bytes = name.as_bytes();
            let valid = bytes.len() <= MAX_MODEL_NAME_BYTES
                && bytes.first().is_some_and(u8::is_ascii_lowercase)
                && bytes[1..].iter().all(|byte| {
                    byte.is_ascii_lowercase()
                        || byte.is_ascii_digit()
                        || matches!(*byte, b'.' | b'_' | b'-')
                });
            if !valid {
                return Err(AssetError::InvalidModelName);
            }
        }
        AssetKind::Provider | AssetKind::Channel | AssetKind::Route => {
            if !name.bytes().all(|byte| byte.is_ascii_graphic()) {
                return Err(AssetError::InvalidAssetNameCharacters { kind });
            }
        }
    }
    Ok(())
}

pub(crate) fn validate_route_definition(
    expected_tenant: &str,
    route: &Asset,
    model: Option<&Asset>,
    channels: &[Option<&Asset>],
    providers: &[Option<&Asset>],
    another_enabled_route_exists: bool,
    another_enabled_priority_exists: bool,
) -> Result<(), AssetError> {
    if route.tenant != expected_tenant {
        return Err(AssetError::AssetTenantMismatch { asset_id: route.id });
    }
    if route.kind != AssetKind::Route {
        return Err(AssetError::UnexpectedAssetKind {
            asset_id: route.id,
            expected: AssetKind::Route,
            actual: route.kind,
        });
    }
    let AssetDefinition::Route(definition) = &route.definition else {
        return Err(AssetError::DefinitionKindMismatch {
            expected: AssetKind::Route,
            actual: route.definition.kind(),
        });
    };
    definition.validate()?;

    let model = model.ok_or(AssetError::MissingAssetReference {
        kind: AssetKind::Model,
        id: definition.model_id,
    })?;
    if model.id != definition.model_id {
        return Err(AssetError::RouteModelMismatch {
            expected: definition.model_id,
            actual: model.id,
        });
    }
    validate_enabled_reference(expected_tenant, AssetKind::Model, model)?;
    let AssetDefinition::Model(model_definition) = &model.definition else {
        return Err(AssetError::DefinitionKindMismatch {
            expected: AssetKind::Model,
            actual: model.definition.kind(),
        });
    };
    model_definition.validate()?;

    if channels.len() != definition.candidates.len()
        || providers.len() != definition.candidates.len()
    {
        return Err(AssetError::CandidateChannelCountMismatch {
            expected: definition.candidates.len(),
            actual: channels.len().min(providers.len()),
        });
    }
    for (index, (candidate, (channel, provider))) in definition
        .candidates
        .iter()
        .zip(channels.iter().zip(providers.iter()))
        .enumerate()
    {
        let channel = channel.ok_or(AssetError::MissingAssetReference {
            kind: AssetKind::Channel,
            id: candidate.channel_id,
        })?;
        if channel.id != candidate.channel_id {
            return Err(AssetError::CandidateChannelMismatch {
                index,
                expected: candidate.channel_id,
                actual: channel.id,
            });
        }
        validate_enabled_reference(expected_tenant, AssetKind::Channel, channel)?;
        let AssetDefinition::Channel(channel_definition) = &channel.definition else {
            return Err(AssetError::DefinitionKindMismatch {
                expected: AssetKind::Channel,
                actual: channel.definition.kind(),
            });
        };
        let provider = provider.ok_or(AssetError::MissingAssetReference {
            kind: AssetKind::Provider,
            id: channel_definition.provider_id,
        })?;
        validate_enabled_reference(expected_tenant, AssetKind::Provider, provider)?;
        let AssetDefinition::Provider(provider_definition) = &provider.definition else {
            return Err(AssetError::DefinitionKindMismatch {
                expected: AssetKind::Provider,
                actual: provider.definition.kind(),
            });
        };
        channel_definition.validate()?;
        let channel_model_id =
            candidate
                .channel_model_id
                .ok_or(AssetError::MissingChannelModelBinding {
                    channel_id: candidate.channel_id,
                })?;
        let channel_model = channel_definition.model(channel_model_id).ok_or(
            AssetError::ChannelModelNotInChannel {
                channel_id: candidate.channel_id,
                channel_model_id,
            },
        )?;
        if channel_model.disabled {
            return Err(AssetError::DisabledChannelModel {
                channel_id: candidate.channel_id,
                channel_model_id,
            });
        }
        if provider_definition
            .model(channel_model.provider_model_id)
            .is_none()
        {
            return Err(AssetError::ProviderModelNotInCatalog {
                provider_id: provider.id,
                provider_model_id: channel_model.provider_model_id,
            });
        }
    }

    if another_enabled_route_exists {
        return Err(AssetError::ConflictingEnabledRoute {
            model_id: definition.model_id,
        });
    }
    if another_enabled_priority_exists && let Some(priority) = definition.priority {
        return Err(AssetError::ConflictingRoutePriority {
            model_id: definition.model_id,
            priority,
        });
    }
    Ok(())
}

pub(crate) fn validate_channel_definition(
    expected_tenant: &str,
    channel: &Asset,
    provider: Option<&Asset>,
) -> Result<(), AssetError> {
    if channel.tenant != expected_tenant {
        return Err(AssetError::AssetTenantMismatch {
            asset_id: channel.id,
        });
    }
    if channel.kind != AssetKind::Channel {
        return Err(AssetError::UnexpectedAssetKind {
            asset_id: channel.id,
            expected: AssetKind::Channel,
            actual: channel.kind,
        });
    }
    let AssetDefinition::Channel(definition) = &channel.definition else {
        return Err(AssetError::DefinitionKindMismatch {
            expected: AssetKind::Channel,
            actual: channel.definition.kind(),
        });
    };
    definition.validate()?;
    let provider = provider.ok_or(AssetError::MissingAssetReference {
        kind: AssetKind::Provider,
        id: definition.provider_id,
    })?;
    if provider.id != definition.provider_id {
        return Err(AssetError::CandidateProviderMismatch {
            index: 0,
            expected: definition.provider_id,
            actual: provider.id,
        });
    }
    validate_enabled_reference(expected_tenant, AssetKind::Provider, provider)?;
    let AssetDefinition::Provider(provider_definition) = &provider.definition else {
        return Err(AssetError::DefinitionKindMismatch {
            expected: AssetKind::Provider,
            actual: provider.definition.kind(),
        });
    };
    provider_definition.validate()?;
    for model in &definition.models {
        if provider_definition.model(model.provider_model_id).is_none() {
            return Err(AssetError::ProviderModelNotInCatalog {
                provider_id: provider.id,
                provider_model_id: model.provider_model_id,
            });
        }
    }
    Ok(())
}

fn validate_enabled_reference(
    expected_tenant: &str,
    expected_kind: AssetKind,
    asset: &Asset,
) -> Result<(), AssetError> {
    if asset.tenant != expected_tenant {
        return Err(AssetError::AssetTenantMismatch { asset_id: asset.id });
    }
    if asset.kind != expected_kind {
        return Err(AssetError::UnexpectedAssetKind {
            asset_id: asset.id,
            expected: expected_kind,
            actual: asset.kind,
        });
    }
    if asset.disabled_at.is_some() {
        return Err(AssetError::DisabledAssetReference { asset_id: asset.id });
    }
    if asset.definition.kind() != expected_kind {
        return Err(AssetError::DefinitionKindMismatch {
            expected: expected_kind,
            actual: asset.definition.kind(),
        });
    }
    asset.definition.validate()
}

#[derive(Clone, Debug, Eq, PartialEq, thiserror::Error)]
pub(crate) enum AssetError {
    #[error("tenant must not be empty")]
    EmptyTenant,
    #[error("{kind:?} asset name must not be empty")]
    EmptyAssetName { kind: AssetKind },
    #[error("{kind:?} asset name exceeds 100 bytes")]
    AssetNameTooLong { kind: AssetKind },
    #[error("model name must match [a-z][a-z0-9._-]{{0,63}}")]
    InvalidModelName,
    #[error("{kind:?} asset name contains non-visible or non-ASCII characters")]
    InvalidAssetNameCharacters { kind: AssetKind },
    #[error("asset definition kind {actual:?} does not match {expected:?}")]
    DefinitionKindMismatch {
        expected: AssetKind,
        actual: AssetKind,
    },
    #[error("model display name is invalid")]
    InvalidModelDisplayName,
    #[error("model max_context_tokens must be greater than zero")]
    InvalidContextTokenLimit,
    #[error("model max_request_bytes must be between 1 and 4194304")]
    InvalidRequestByteLimit,
    #[error(
        "model pricing must use a supported currency, non-negative prices, and a positive output price"
    )]
    InvalidModelPricing,
    #[error("channel API key must not be empty")]
    EmptyChannelApiKey,
    #[error("channel API key exceeds 4096 bytes")]
    ChannelApiKeyTooLong,
    #[error("channel API key accepts visible ASCII characters only")]
    InvalidChannelApiKeyCharacters,
    #[error("credential label is empty, too long, or contains invalid characters")]
    InvalidCredentialLabel,
    #[error("channel model {channel_model_id} cannot reuse an unknown identity")]
    ChannelModelIdentityConflict { channel_model_id: Uuid },
    #[error("channel model {channel_model_id} cannot change its provider model binding")]
    ChannelModelProviderModelImmutable { channel_model_id: Uuid },
    #[error("provider base URL exceeds 2048 bytes")]
    ProviderBaseUrlTooLong,
    #[error("provider base URL is syntactically invalid")]
    InvalidProviderBaseUrlSyntax,
    #[error("provider base URL scheme must be http or https")]
    UnsupportedProviderBaseUrlScheme,
    #[error("provider base URL must not contain user information")]
    ProviderBaseUrlUserInfo,
    #[error("provider base URL must not contain a query")]
    ProviderBaseUrlQuery,
    #[error("provider base URL must not contain a fragment")]
    ProviderBaseUrlFragment,
    #[error("provider base URL must contain a host")]
    ProviderBaseUrlMissingHost,
    #[error("plain HTTP is allowed only for exact localhost or loopback IP development targets")]
    ProviderBaseUrlRequiresLocalDevelopment,
    #[error("non-local provider base URLs must use HTTPS")]
    ProviderBaseUrlRequiresHttps,
    #[error("non-local provider base URLs allow only explicit port 443")]
    ProviderBaseUrlInvalidPort,
    #[error("provider base URL targets a link-local address")]
    ProviderBaseUrlLinkLocalAddress,
    #[error("provider base URL targets an unspecified address")]
    ProviderBaseUrlUnspecifiedAddress,
    #[error("provider base URL targets a multicast or broadcast address")]
    ProviderBaseUrlMulticastAddress,
    #[error("provider base URL targets a metadata address")]
    ProviderBaseUrlMetadataAddress,
    #[error("IPv4-mapped IPv6 provider base URLs are not accepted")]
    ProviderBaseUrlMappedAddress,
    #[error("provider display name is invalid")]
    InvalidProviderDisplayName,
    #[error("provider catalog exceeds the maximum number of models")]
    TooManyProviderModels,
    #[error("provider model ID must not be nil")]
    InvalidProviderModelId,
    #[error("provider model IDs must be unique within a provider catalog")]
    DuplicateProviderModelId { provider_model_id: Uuid },
    #[error("upstream model IDs must be unique within a provider catalog")]
    DuplicateUpstreamModel { upstream_model: String },
    #[error("provider model {provider_model_id} conflicts with its current upstream identity")]
    ProviderModelIdentityConflict { provider_model_id: Uuid },
    #[error("provider model addition {provider_model_id} must be referenced by the channel update")]
    ProviderModelAdditionNotReferenced { provider_model_id: Uuid },
    #[error("channel model ID must not be nil")]
    InvalidChannelModelId,
    #[error("channel model must reference a provider model")]
    InvalidChannelModelProvider,
    #[error("channel must reference a provider")]
    InvalidChannelProvider,
    #[error("channel account or plan label is empty, too long, or invalid")]
    InvalidChannelLabel,
    #[error("channel model catalog exceeds the maximum number of models")]
    TooManyChannelModels,
    #[error("channel model IDs must be unique within a channel")]
    DuplicateChannelModelId { channel_model_id: Uuid },
    #[error("provider model {provider_model_id} may appear only once in a channel")]
    DuplicateChannelProviderModel { provider_model_id: Uuid },
    #[error("upstream model IDs must be unique within a channel")]
    DuplicateChannelUpstreamModel { upstream_model: String },
    #[error("channel model positions must match their catalog order")]
    InvalidChannelModelPosition,
    #[error("upstream model ID is empty, too long, or contains invalid characters")]
    InvalidUpstreamModel,
    #[error("provider model max context tokens must be greater than zero")]
    InvalidProviderContextLimit,
    #[error("provider model max output tokens must be positive and no greater than its context")]
    InvalidProviderOutputLimit,
    #[error("provider model positions must match their catalog order")]
    InvalidProviderModelPosition,
    #[error("provider model must declare at least one input modality")]
    EmptyInputModalities,
    #[error("provider reasoning levels must contain between 1 and 8 entries")]
    InvalidReasoningLevelCount,
    #[error("provider reasoning level {level:?} is duplicated")]
    DuplicateReasoningLevel { level: ReasoningLevelKey },
    #[error("provider reasoning level {level:?} requires an API value")]
    MissingReasoningValue { level: ReasoningLevelKey },
    #[error("provider reasoning API value is empty or invalid")]
    InvalidReasoningValue,
    #[error("route candidate channel {channel_id} requires a channel model binding")]
    MissingChannelModelBinding { channel_id: Uuid },
    #[error("channel model {channel_model_id} is not in channel {channel_id}'s current catalog")]
    ChannelModelNotInChannel {
        channel_id: Uuid,
        channel_model_id: Uuid,
    },
    #[error("channel model {channel_model_id} in channel {channel_id} is disabled")]
    DisabledChannelModel {
        channel_id: Uuid,
        channel_model_id: Uuid,
    },
    #[error(
        "channel model {channel_model_id} is still referenced by an enabled route of channel {channel_id}"
    )]
    ChannelModelInUse {
        channel_id: Uuid,
        channel_model_id: Uuid,
    },
    #[error(
        "provider model {provider_model_id} is not in provider {provider_id}'s current catalog"
    )]
    ProviderModelNotInCatalog {
        provider_id: Uuid,
        provider_model_id: Uuid,
    },
    #[error(
        "provider model {provider_model_id} is still referenced by a channel model of provider {provider_id}"
    )]
    ProviderModelInUse {
        provider_id: Uuid,
        provider_model_id: Uuid,
    },
    #[error("route must contain between 1 and 32 candidates")]
    InvalidRouteCandidateCount,
    #[error("route candidate channel {channel_id} has zero weight")]
    ZeroRouteWeight { channel_id: Uuid },
    #[error("route candidate channel {channel_id} is duplicated")]
    DuplicateRouteChannel { channel_id: Uuid },
    #[error("route candidate weight total overflowed")]
    RouteWeightOverflow,
    #[error("required {kind:?} asset {id} is missing")]
    MissingAssetReference { kind: AssetKind, id: Uuid },
    #[error("required route group {group_id} is missing or belongs to another tenant")]
    MissingRouteGroup { group_id: Uuid },
    #[error("asset {asset_id} belongs to another tenant")]
    AssetTenantMismatch { asset_id: Uuid },
    #[error("asset {asset_id} must be {expected:?}, got {actual:?}")]
    UnexpectedAssetKind {
        asset_id: Uuid,
        expected: AssetKind,
        actual: AssetKind,
    },
    #[error("route model mismatch: expected {expected}, actual {actual}")]
    RouteModelMismatch { expected: Uuid, actual: Uuid },
    #[error("route candidate {index} provider mismatch: expected {expected}, actual {actual}")]
    CandidateProviderMismatch {
        index: usize,
        expected: Uuid,
        actual: Uuid,
    },
    #[error("route candidate {index} channel mismatch: expected {expected}, actual {actual}")]
    CandidateChannelMismatch {
        index: usize,
        expected: Uuid,
        actual: Uuid,
    },
    #[error("route candidate channel count mismatch: expected {expected}, actual {actual}")]
    CandidateChannelCountMismatch { expected: usize, actual: usize },
    #[error("asset {asset_id} is disabled")]
    DisabledAssetReference { asset_id: Uuid },
    #[error("{kind:?} assets cannot be renamed")]
    RenameNotSupported { kind: AssetKind },
    #[error("another enabled route already exists for model {model_id}")]
    ConflictingEnabledRoute { model_id: Uuid },
    #[error(
        "route scope must pair group_id and priority, with a non-nil group_id and priority between 1 and 10000"
    )]
    InvalidRouteScope,
    #[error("another enabled route already has priority {priority} for model {model_id}")]
    ConflictingRoutePriority { model_id: Uuid, priority: u32 },
    #[error("the complete asset snapshot is inconsistent")]
    SnapshotCorruption,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn now() -> OffsetDateTime {
        OffsetDateTime::from_unix_timestamp(1_800_000_000).expect("valid test timestamp")
    }

    fn pricing() -> ModelPricing {
        ModelPricing {
            currency: super::super::pricing::Currency::Cny,
            input: 1_000_000,
            output: 1_000_000,
            cache_creation_input: 0,
            cache_read_input: 0,
        }
    }

    fn model() -> AssetDefinition {
        AssetDefinition::Model(ModelDefinition {
            display_name: None,
            max_context_tokens: 32_000,
            max_request_bytes: 1024 * 1024,
            pricing: pricing(),
        })
    }

    fn provider_with_model(provider_model_id: Uuid) -> AssetDefinition {
        AssetDefinition::Provider(ProviderDefinition {
            display_name: Some("Primary Provider".to_owned()),
            protocol: ProviderProtocol::AnthropicMessages,
            base_url: ProviderBaseUrl::parse("https://provider.example.com")
                .expect("valid provider URL"),
            models: vec![ProviderModelDefinition {
                provider_model_id,
                upstream_model: "upstream-chat".to_owned(),
                display_name: None,
                max_context_tokens: 32_000,
                max_output_tokens: 8_000,
                input_modalities: BTreeSet::from([InputModality::Text]),
                reasoning: None,
                position: 0,
            }],
        })
    }

    fn create(kind: AssetKind, name: &str, definition: AssetDefinition) -> Asset {
        Asset::create(
            Uuid::new_v4(),
            "default".to_owned(),
            kind,
            name.to_owned(),
            definition,
            now(),
        )
        .expect("valid test asset")
    }

    #[test]
    fn update_replaces_definition_and_reenables_disabled_asset() {
        let mut asset = create(AssetKind::Model, "chat-default", model());
        let disabled = asset.disable(now());
        assert!(disabled.changed);

        let replacement = AssetDefinition::Model(ModelDefinition {
            display_name: None,
            max_context_tokens: 64_000,
            max_request_bytes: 1024 * 1024,
            pricing: pricing(),
        });
        let plan = asset
            .update(None, replacement.clone(), now())
            .expect("update");
        assert!(plan.changed);
        assert!(plan.name.is_none());
        assert_eq!(asset.definition, replacement);
        assert!(asset.disabled_at.is_none());

        let unchanged = asset
            .update(None, replacement, now())
            .expect("no-op update");
        assert!(!unchanged.changed);
        assert!(asset.disabled_at.is_none());
    }

    #[test]
    fn model_update_can_rename_and_set_a_display_name() {
        let mut asset = create(AssetKind::Model, "chat-default", model());
        let renamed = AssetDefinition::Model(ModelDefinition {
            display_name: Some("默认对话".to_owned()),
            max_context_tokens: 32_000,
            max_request_bytes: 1024 * 1024,
            pricing: pricing(),
        });
        let plan = asset
            .update(Some("chat-renamed".to_owned()), renamed.clone(), now())
            .expect("rename");
        assert!(plan.changed);
        assert_eq!(plan.name.as_deref(), Some("chat-renamed"));
        assert_eq!(asset.name, "chat-renamed");

        let unchanged = asset
            .update(Some("chat-renamed".to_owned()), renamed.clone(), now())
            .expect("same name is not a rename");
        assert!(!unchanged.changed);
        assert!(unchanged.name.is_none());

        for invalid in ["Chat Renamed", "chat renamed", "1chat", "chat/renamed"] {
            assert!(
                matches!(
                    asset.update(Some(invalid.to_owned()), renamed.clone(), now()),
                    Err(AssetError::InvalidModelName)
                ),
                "name should be rejected: {invalid}"
            );
        }
        assert!(matches!(
            asset.update(Some(String::new()), renamed.clone(), now()),
            Err(AssetError::EmptyAssetName {
                kind: AssetKind::Model
            })
        ));
        assert_eq!(asset.name, "chat-renamed");

        for invalid in [" padded ", "", "line\nbreak"] {
            let definition = AssetDefinition::Model(ModelDefinition {
                display_name: Some(invalid.to_owned()),
                max_context_tokens: 32_000,
                max_request_bytes: 1024 * 1024,
                pricing: pricing(),
            });
            assert!(
                matches!(
                    asset.update(None, definition, now()),
                    Err(AssetError::InvalidModelDisplayName)
                ),
                "display name should be rejected: {invalid}"
            );
        }

        let mut provider = create(
            AssetKind::Provider,
            "primary",
            provider_with_model(Uuid::new_v4()),
        );
        let definition = provider.definition.clone();
        assert!(matches!(
            provider.update(Some("other".to_owned()), definition, now()),
            Err(AssetError::RenameNotSupported {
                kind: AssetKind::Provider
            })
        ));
        assert_eq!(provider.name, "primary");
    }

    #[test]
    fn disabling_an_asset_is_idempotent() {
        let mut asset = create(AssetKind::Model, "chat-default", model());
        let first = asset.disable(now());
        assert!(first.changed);
        let second = asset.disable(now() + time::Duration::seconds(60));
        assert!(!second.changed);
        assert_eq!(asset.disabled_at, Some(first.disabled_at));
    }

    #[test]
    fn unsafe_provider_targets_and_unknown_protocols_are_rejected() {
        for target in [
            "http://provider.example.com",
            "https://user:secret@provider.example.com",
            "https://provider.example.com:8443/v1",
            "https://provider.example.com/v1?key=secret",
            "http://169.254.169.254/latest",
            "http://[::ffff:127.0.0.1]/v1",
        ] {
            assert!(
                ProviderBaseUrl::parse(target).is_err(),
                "target should be rejected: {target}"
            );
        }
        assert!(ProviderBaseUrl::parse("http://127.0.0.1:8000/v1").is_ok());
        assert!(ProviderBaseUrl::parse("https://10.0.0.8/v1").is_ok());
        assert_eq!(ProviderProtocol::from_str("openai"), None);
    }

    #[test]
    fn route_weights_and_duplicate_candidates_are_validated() {
        let channel_id = Uuid::new_v4();
        let mut route = RouteDefinition {
            model_id: Uuid::new_v4(),
            group_id: None,
            priority: None,
            candidates: vec![RouteCandidate {
                channel_id,
                channel_model_id: Some(Uuid::new_v4()),
                weight: 0,
            }],
        };
        assert!(matches!(
            route.validate(),
            Err(AssetError::ZeroRouteWeight { .. })
        ));
        route.candidates[0].weight = 1;
        route.candidates.push(RouteCandidate {
            channel_id,
            channel_model_id: Some(Uuid::new_v4()),
            weight: 2,
        });
        assert!(matches!(
            route.validate(),
            Err(AssetError::DuplicateRouteChannel { .. })
        ));
        route.candidates[1].channel_id = Uuid::new_v4();
        assert_eq!(route.total_weight(), Ok(3));
    }

    #[test]
    fn route_definition_requires_enabled_same_tenant_channel_references() {
        let provider_model_id = Uuid::new_v4();
        let channel_model_id = Uuid::new_v4();
        let model_asset = create(AssetKind::Model, "chat-default", model());
        let provider_asset = create(
            AssetKind::Provider,
            "primary",
            provider_with_model(provider_model_id),
        );
        let channel_asset = create(
            AssetKind::Channel,
            "primary-channel",
            AssetDefinition::Channel(ChannelDefinition {
                provider_id: provider_asset.id,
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
        );
        let route_asset = create(
            AssetKind::Route,
            "chat-route",
            AssetDefinition::Route(RouteDefinition {
                model_id: model_asset.id,
                group_id: None,
                priority: None,
                candidates: vec![RouteCandidate {
                    channel_id: channel_asset.id,
                    channel_model_id: Some(channel_model_id),
                    weight: 1,
                }],
            }),
        );

        validate_route_definition(
            "default",
            &route_asset,
            Some(&model_asset),
            &[Some(&channel_asset)],
            &[Some(&provider_asset)],
            false,
            false,
        )
        .expect("valid route");

        let mut unbound = route_asset.clone();
        let AssetDefinition::Route(route) = &mut unbound.definition else {
            unreachable!()
        };
        route.candidates[0].channel_model_id = None;
        assert!(matches!(
            validate_route_definition(
                "default",
                &unbound,
                Some(&model_asset),
                &[Some(&channel_asset)],
                &[Some(&provider_asset)],
                false,
                false,
            ),
            Err(AssetError::MissingChannelModelBinding { .. })
        ));
        let AssetDefinition::Route(route) = &mut unbound.definition else {
            unreachable!()
        };
        route.candidates[0].channel_model_id = Some(Uuid::new_v4());
        assert!(matches!(
            validate_route_definition(
                "default",
                &unbound,
                Some(&model_asset),
                &[Some(&channel_asset)],
                &[Some(&provider_asset)],
                false,
                false,
            ),
            Err(AssetError::ChannelModelNotInChannel { .. })
        ));

        let mut disabled_channel = channel_asset.clone();
        disabled_channel.disabled_at = Some(now());
        assert!(matches!(
            validate_route_definition(
                "default",
                &route_asset,
                Some(&model_asset),
                &[Some(&disabled_channel)],
                &[Some(&provider_asset)],
                false,
                false,
            ),
            Err(AssetError::DisabledAssetReference { .. })
        ));

        let mut disabled_model = channel_asset.clone();
        let AssetDefinition::Channel(definition) = &mut disabled_model.definition else {
            unreachable!()
        };
        definition.models[0].disabled = true;
        assert!(matches!(
            validate_route_definition(
                "default",
                &route_asset,
                Some(&model_asset),
                &[Some(&disabled_model)],
                &[Some(&provider_asset)],
                false,
                false,
            ),
            Err(AssetError::DisabledChannelModel { .. })
        ));
    }

    #[test]
    fn route_scope_requires_paired_non_nil_group_and_bounded_priority() {
        let group_id = Uuid::new_v4();
        let candidate = RouteCandidate {
            channel_id: Uuid::new_v4(),
            channel_model_id: Some(Uuid::new_v4()),
            weight: 1,
        };
        for (group_id, priority) in [
            (None, None),
            (Some(group_id), Some(1)),
            (Some(group_id), Some(10_000)),
        ] {
            let definition = RouteDefinition {
                model_id: Uuid::new_v4(),
                group_id,
                priority,
                candidates: vec![candidate],
            };
            assert_eq!(
                definition.validate(),
                Ok(()),
                "scope {group_id:?}/{priority:?}"
            );
        }

        for (group_id, priority) in [
            (None, Some(1)),
            (Some(group_id), None),
            (Some(Uuid::nil()), Some(1)),
            (Some(group_id), Some(0)),
            (Some(group_id), Some(10_001)),
            (Some(Uuid::nil()), None),
        ] {
            let definition = RouteDefinition {
                model_id: Uuid::new_v4(),
                group_id,
                priority,
                candidates: vec![candidate],
            };
            assert_eq!(
                definition.validate(),
                Err(AssetError::InvalidRouteScope),
                "scope {group_id:?}/{priority:?} must be rejected"
            );
        }
    }

    #[test]
    fn validate_route_definition_distinguishes_scope_and_priority_conflicts() {
        let provider_model_id = Uuid::new_v4();
        let channel_model_id = Uuid::new_v4();
        let model_asset = create(AssetKind::Model, "chat-default", model());
        let provider_asset = create(
            AssetKind::Provider,
            "primary",
            provider_with_model(provider_model_id),
        );
        let channel_asset = create(
            AssetKind::Channel,
            "primary-channel",
            AssetDefinition::Channel(ChannelDefinition {
                provider_id: provider_asset.id,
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
        );
        let model_id = model_asset.id;
        let group_id = Uuid::new_v4();
        let route_asset = create(
            AssetKind::Route,
            "chat-route-group",
            AssetDefinition::Route(RouteDefinition {
                model_id,
                group_id: Some(group_id),
                priority: Some(25),
                candidates: vec![RouteCandidate {
                    channel_id: channel_asset.id,
                    channel_model_id: Some(channel_model_id),
                    weight: 1,
                }],
            }),
        );

        assert_eq!(
            validate_route_definition(
                "default",
                &route_asset,
                Some(&model_asset),
                &[Some(&channel_asset)],
                &[Some(&provider_asset)],
                false,
                false,
            ),
            Ok(())
        );
        assert_eq!(
            validate_route_definition(
                "default",
                &route_asset,
                Some(&model_asset),
                &[Some(&channel_asset)],
                &[Some(&provider_asset)],
                true,
                false,
            ),
            Err(AssetError::ConflictingEnabledRoute { model_id })
        );
        assert_eq!(
            validate_route_definition(
                "default",
                &route_asset,
                Some(&model_asset),
                &[Some(&channel_asset)],
                &[Some(&provider_asset)],
                false,
                true,
            ),
            Err(AssetError::ConflictingRoutePriority {
                model_id,
                priority: 25,
            })
        );

        let mut default_route = route_asset.clone();
        let AssetDefinition::Route(route) = &mut default_route.definition else {
            unreachable!()
        };
        route.group_id = None;
        route.priority = None;
        assert_eq!(
            validate_route_definition(
                "default",
                &default_route,
                Some(&model_asset),
                &[Some(&channel_asset)],
                &[Some(&provider_asset)],
                true,
                false,
            ),
            Err(AssetError::ConflictingEnabledRoute { model_id })
        );
    }

    #[test]
    fn channel_catalog_rejects_duplicate_mappings_and_missing_provider_models() {
        let provider_model_id = Uuid::new_v4();
        let channel_model_id = Uuid::new_v4();
        let provider_asset = create(
            AssetKind::Provider,
            "primary",
            provider_with_model(provider_model_id),
        );
        let definition = ChannelDefinition {
            provider_id: provider_asset.id,
            account_label: None,
            plan_label: None,
            models: vec![ChannelModelDefinition {
                channel_model_id,
                provider_model_id,
                upstream_model: "upstream-chat".to_owned(),
                disabled: false,
                position: 0,
            }],
        };
        let channel_asset = create(
            AssetKind::Channel,
            "primary-channel",
            AssetDefinition::Channel(definition.clone()),
        );
        validate_channel_definition("default", &channel_asset, Some(&provider_asset))
            .expect("valid channel");

        let mut duplicate_upstream = definition.clone();
        let mut model = duplicate_upstream.models[0].clone();
        model.channel_model_id = Uuid::new_v4();
        model.provider_model_id = Uuid::new_v4();
        model.position = 1;
        duplicate_upstream.models.push(model);
        assert!(matches!(
            duplicate_upstream.validate(),
            Err(AssetError::DuplicateChannelUpstreamModel { .. })
        ));

        let mut duplicate_provider_model = definition.clone();
        let mut model = duplicate_provider_model.models[0].clone();
        model.channel_model_id = Uuid::new_v4();
        model.upstream_model = "other-upstream".to_owned();
        model.position = 1;
        duplicate_provider_model.models.push(model);
        assert!(matches!(
            duplicate_provider_model.validate(),
            Err(AssetError::DuplicateChannelProviderModel { .. })
        ));

        let mut orphan = channel_asset.clone();
        let AssetDefinition::Channel(orphan_definition) = &mut orphan.definition else {
            unreachable!()
        };
        orphan_definition.models[0].provider_model_id = Uuid::new_v4();
        assert!(matches!(
            validate_channel_definition("default", &orphan, Some(&provider_asset)),
            Err(AssetError::ProviderModelNotInCatalog { .. })
        ));
    }

    #[test]
    fn provider_catalog_rejects_duplicate_upstreams_and_incomplete_reasoning() {
        let AssetDefinition::Provider(mut definition) = provider_with_model(Uuid::new_v4()) else {
            unreachable!()
        };
        let mut duplicate = definition.models[0].clone();
        duplicate.provider_model_id = Uuid::new_v4();
        duplicate.position = 1;
        definition.models.push(duplicate);
        assert!(matches!(
            definition.validate(),
            Err(AssetError::DuplicateUpstreamModel { .. })
        ));

        definition.models.pop();
        definition.models[0].max_output_tokens = 64_000;
        assert!(matches!(
            definition.validate(),
            Err(AssetError::InvalidProviderOutputLimit)
        ));
        definition.models[0].max_output_tokens = 8_000;
        definition.models[0].reasoning = Some(ProviderReasoning {
            levels: vec![ReasoningLevel {
                level: ReasoningLevelKey::High,
                api_value: None,
            }],
        });
        assert!(matches!(
            definition.validate(),
            Err(AssetError::MissingReasoningValue {
                level: ReasoningLevelKey::High
            })
        ));
        definition.models[0].reasoning = Some(ProviderReasoning {
            levels: vec![
                ReasoningLevel {
                    level: ReasoningLevelKey::Low,
                    api_value: Some("low".to_owned()),
                },
                ReasoningLevel {
                    level: ReasoningLevelKey::Low,
                    api_value: Some("low-2".to_owned()),
                },
            ],
        });
        assert!(matches!(
            definition.validate(),
            Err(AssetError::DuplicateReasoningLevel {
                level: ReasoningLevelKey::Low
            })
        ));
    }
}
