use std::{
    collections::{BTreeMap, BTreeSet},
    net::{Ipv4Addr, Ipv6Addr},
};

use time::OffsetDateTime;
use url::{Host, Url};
use uuid::Uuid;

const MAX_ASSET_NAME_BYTES: usize = 100;
const MAX_MODEL_NAME_BYTES: usize = 64;
const MAX_CREDENTIAL_REF_BYTES: usize = 200;
const MAX_PROVIDER_BASE_URL_BYTES: usize = 2048;
const MAX_PROVIDER_MODELS: usize = 500;
const MAX_PROVIDER_MODEL_ID_BYTES: usize = 256;
const MAX_PROVIDER_DISPLAY_NAME_CHARS: usize = 100;
const MAX_REASONING_LEVELS: usize = 8;
const MAX_REASONING_VALUE_BYTES: usize = 100;
const MAX_ROUTE_CANDIDATES: usize = 32;
pub(crate) const MAX_MODEL_REQUEST_BYTES: u32 = 4 * 1024 * 1024;

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub(crate) enum AssetKind {
    Model,
    Provider,
    Route,
}

impl AssetKind {
    pub(crate) const ALL: [Self; 3] = [Self::Model, Self::Provider, Self::Route];

    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            Self::Model => "model",
            Self::Provider => "provider",
            Self::Route => "route",
        }
    }

    pub(crate) fn from_str(value: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.as_str() == value)
    }
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub(crate) enum ReviewState {
    Draft,
    Published,
}

impl ReviewState {
    pub(crate) const ALL: [Self; 2] = [Self::Draft, Self::Published];

    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            Self::Draft => "draft",
            Self::Published => "published",
        }
    }

    pub(crate) fn from_str(value: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|state| state.as_str() == value)
    }
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub(crate) enum ModelCapability {
    TextChat,
}

impl ModelCapability {
    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            Self::TextChat => "text_chat",
        }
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

fn validate_provider_display_name(value: &str) -> Result<(), AssetError> {
    if value != value.trim()
        || value.is_empty()
        || value.chars().count() > MAX_PROVIDER_DISPLAY_NAME_CHARS
        || value.chars().any(char::is_control)
    {
        return Err(AssetError::InvalidProviderDisplayName);
    }
    Ok(())
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct ModelDefinition {
    pub(crate) capabilities: BTreeSet<ModelCapability>,
    pub(crate) max_context_tokens: u32,
    pub(crate) max_request_bytes: u32,
}

impl ModelDefinition {
    pub(crate) fn validate(&self) -> Result<(), AssetError> {
        if self.capabilities.is_empty() {
            return Err(AssetError::EmptyModelCapabilities);
        }
        if self.max_context_tokens == 0 {
            return Err(AssetError::InvalidContextTokenLimit);
        }
        if !(1..=MAX_MODEL_REQUEST_BYTES).contains(&self.max_request_bytes) {
            return Err(AssetError::InvalidRequestByteLimit);
        }
        Ok(())
    }

    pub(crate) fn supports(&self, capability: ModelCapability) -> bool {
        self.capabilities.contains(&capability)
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
    pub(crate) protocol: ProviderProtocol,
    pub(crate) base_url: ProviderBaseUrl,
    pub(crate) credential_ref: String,
    pub(crate) display_name: Option<String>,
    pub(crate) models: Vec<ProviderModelDefinition>,
}

impl ProviderDefinition {
    pub(crate) fn validate(&self) -> Result<(), AssetError> {
        validate_credential_ref(&self.credential_ref)?;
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

fn validate_credential_ref(value: &str) -> Result<(), AssetError> {
    if value.trim().is_empty() {
        return Err(AssetError::EmptyCredentialRef);
    }
    if value.len() > MAX_CREDENTIAL_REF_BYTES {
        return Err(AssetError::CredentialRefTooLong);
    }
    if !value.bytes().all(|byte| byte.is_ascii_graphic()) {
        return Err(AssetError::InvalidCredentialRefCharacters);
    }
    Ok(())
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct RouteCandidate {
    pub(crate) provider_id: Uuid,
    pub(crate) provider_model_id: Option<Uuid>,
    pub(crate) weight: u32,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct RouteDefinition {
    pub(crate) model_id: Uuid,
    pub(crate) candidates: Vec<RouteCandidate>,
}

impl RouteDefinition {
    pub(crate) fn validate(&self) -> Result<(), AssetError> {
        if self.candidates.is_empty() || self.candidates.len() > MAX_ROUTE_CANDIDATES {
            return Err(AssetError::InvalidRouteCandidateCount);
        }

        let mut providers = BTreeSet::new();
        for candidate in &self.candidates {
            if candidate.weight == 0 {
                return Err(AssetError::ZeroRouteWeight {
                    provider_id: candidate.provider_id,
                });
            }
            if !providers.insert(candidate.provider_id) {
                return Err(AssetError::DuplicateRouteProvider {
                    provider_id: candidate.provider_id,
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
    Route(RouteDefinition),
}

impl AssetDefinition {
    pub(crate) const fn kind(&self) -> AssetKind {
        match self {
            Self::Model(_) => AssetKind::Model,
            Self::Provider(_) => AssetKind::Provider,
            Self::Route(_) => AssetKind::Route,
        }
    }

    pub(crate) fn validate(&self) -> Result<(), AssetError> {
        match self {
            Self::Model(definition) => definition.validate(),
            Self::Provider(definition) => definition.validate(),
            Self::Route(definition) => definition.validate(),
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct AssetVersion {
    pub(crate) version: u64,
    pub(crate) state: ReviewState,
    pub(crate) definition: AssetDefinition,
    pub(crate) submitted_by: Option<Uuid>,
    pub(crate) submitted_at: Option<OffsetDateTime>,
    pub(crate) reviewed_by: Option<Uuid>,
    pub(crate) reviewed_at: Option<OffsetDateTime>,
    pub(crate) published_by: Option<Uuid>,
    pub(crate) published_at: Option<OffsetDateTime>,
}

impl AssetVersion {
    pub(crate) fn new_draft(version: u64, definition: AssetDefinition) -> Result<Self, AssetError> {
        let draft = Self {
            version,
            state: ReviewState::Draft,
            definition,
            submitted_by: None,
            submitted_at: None,
            reviewed_by: None,
            reviewed_at: None,
            published_by: None,
            published_at: None,
        };
        draft.validate()?;
        Ok(draft)
    }

    pub(crate) fn validate(&self) -> Result<(), AssetError> {
        if self.version == 0 {
            return Err(AssetError::InvalidAssetVersion { version: 0 });
        }
        self.definition.validate()
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct Asset {
    pub(crate) id: Uuid,
    pub(crate) tenant: String,
    pub(crate) kind: AssetKind,
    pub(crate) name: String,
    pub(crate) disabled_at: Option<OffsetDateTime>,
    pub(crate) current_version: Option<u64>,
    pub(crate) versions: BTreeMap<u64, AssetVersion>,
    pub(crate) created_at: OffsetDateTime,
    pub(crate) updated_at: OffsetDateTime,
}

impl Asset {
    pub(crate) fn new(
        id: Uuid,
        tenant: String,
        kind: AssetKind,
        name: String,
        now: OffsetDateTime,
    ) -> Result<Self, AssetError> {
        if tenant.trim().is_empty() {
            return Err(AssetError::EmptyTenant);
        }
        validate_asset_name(kind, &name)?;
        Ok(Self {
            id,
            tenant,
            kind,
            name,
            disabled_at: None,
            current_version: None,
            versions: BTreeMap::new(),
            created_at: now,
            updated_at: now,
        })
    }

    pub(crate) fn create(
        id: Uuid,
        tenant: String,
        kind: AssetKind,
        name: String,
        definition: AssetDefinition,
        now: OffsetDateTime,
    ) -> Result<(Self, DraftPlan), AssetError> {
        let mut asset = Self::new(id, tenant, kind, name, now)?;
        let plan = asset.prepare_draft(None, definition, now)?;
        Ok((asset, plan))
    }

    pub(crate) const fn current_version_number(&self) -> Option<u64> {
        self.current_version
    }

    pub(crate) fn version(&self, version: u64) -> Option<&AssetVersion> {
        self.versions.get(&version)
    }

    pub(crate) fn current_version(&self) -> Option<&AssetVersion> {
        self.current_version
            .and_then(|version| self.versions.get(&version))
    }

    pub(crate) fn current_definition(&self) -> Option<&AssetDefinition> {
        self.current_version().map(|version| &version.definition)
    }

    pub(crate) fn open_version(&self) -> Option<&AssetVersion> {
        self.versions
            .values()
            .find(|version| version.state != ReviewState::Published)
    }

    pub(crate) fn max_version(&self) -> Option<u64> {
        self.versions.keys().next_back().copied()
    }

    pub(crate) fn prepare_draft(
        &mut self,
        expected_open_version: Option<u64>,
        definition: AssetDefinition,
        now: OffsetDateTime,
    ) -> Result<DraftPlan, AssetError> {
        self.ensure_definition_kind(&definition)?;
        definition.validate()?;

        let open = self
            .open_version()
            .map(|version| (version.version, version.state));
        let (version_number, new_version) = match (expected_open_version, open) {
            (Some(expected), Some((actual, _))) if expected != actual => {
                return Err(AssetError::VersionConflict {
                    expected: Some(expected),
                    actual: Some(actual),
                });
            }
            (Some(expected), None) => {
                return Err(AssetError::VersionConflict {
                    expected: Some(expected),
                    actual: None,
                });
            }
            (Some(_), Some((version, ReviewState::Draft))) => (version, false),
            (Some(_), Some((version, state))) => {
                return Err(AssetError::InvalidVersionState {
                    version,
                    expected: ReviewState::Draft,
                    actual: state,
                });
            }
            (None, Some((actual, _))) => {
                return Err(AssetError::VersionConflict {
                    expected: None,
                    actual: Some(actual),
                });
            }
            (None, None) => {
                let next = self
                    .max_version()
                    .map_or(Some(1), |version| version.checked_add(1))
                    .ok_or(AssetError::VersionOverflow)?;
                (next, true)
            }
        };

        let diff = AssetDiff::between(
            self.current_version,
            self.current_definition(),
            version_number,
            &definition,
        )?;
        let changed = new_version
            || self
                .versions
                .get(&version_number)
                .is_none_or(|version| version.definition != definition);

        if new_version {
            self.versions.insert(
                version_number,
                AssetVersion::new_draft(version_number, definition.clone())?,
            );
        } else if changed {
            let draft =
                self.versions
                    .get_mut(&version_number)
                    .ok_or(AssetError::VersionNotFound {
                        version: version_number,
                    })?;
            draft.definition = definition.clone();
        }
        if changed {
            self.updated_at = now;
        }

        Ok(DraftPlan {
            version: version_number,
            definition,
            diff,
            new_version,
            changed,
        })
    }

    pub(crate) fn prepare_publish(
        &mut self,
        version: u64,
        actor: Uuid,
        now: OffsetDateTime,
    ) -> Result<PublishPlan, AssetError> {
        if self.current_version == Some(version) {
            let published = self
                .versions
                .get(&version)
                .ok_or(AssetError::VersionNotFound { version })?;
            if published.state != ReviewState::Published {
                return Err(AssetError::InvalidVersionState {
                    version,
                    expected: ReviewState::Published,
                    actual: published.state,
                });
            }
            return Ok(PublishPlan {
                version,
                definition: published.definition.clone(),
                diff: AssetDiff {
                    from_version: Some(version),
                    to_version: version,
                    changes: Vec::new(),
                },
                published_by: published
                    .published_by
                    .ok_or(AssetError::MissingPublicationMetadata { version })?,
                published_at: published
                    .published_at
                    .ok_or(AssetError::MissingPublicationMetadata { version })?,
                changed: false,
            });
        }

        self.ensure_open_target(version)?;
        self.versions
            .get(&version)
            .ok_or(AssetError::VersionNotFound { version })?
            .validate()?;
        let state = self
            .versions
            .get(&version)
            .map(|asset_version| asset_version.state)
            .ok_or(AssetError::VersionNotFound { version })?;
        if state != ReviewState::Draft {
            return Err(AssetError::InvalidVersionState {
                version,
                expected: ReviewState::Draft,
                actual: state,
            });
        }

        let previous_version = self.current_version;
        let diff = {
            let target = self
                .versions
                .get(&version)
                .ok_or(AssetError::VersionNotFound { version })?;
            AssetDiff::between(
                previous_version,
                self.current_definition(),
                version,
                &target.definition,
            )?
        };
        let target = self
            .versions
            .get_mut(&version)
            .ok_or(AssetError::VersionNotFound { version })?;
        target.state = ReviewState::Published;
        target.published_by = Some(actor);
        target.published_at = Some(now);
        self.current_version = Some(version);
        self.updated_at = now;

        Ok(PublishPlan {
            version,
            definition: target.definition.clone(),
            diff,
            published_by: actor,
            published_at: now,
            changed: true,
        })
    }

    pub(crate) fn prepare_disable(
        &mut self,
        expected_current_version: u64,
        now: OffsetDateTime,
    ) -> Result<DisablePlan, AssetError> {
        if self.current_version != Some(expected_current_version) {
            return Err(AssetError::VersionConflict {
                expected: Some(expected_current_version),
                actual: self.current_version,
            });
        }
        if let Some(disabled_at) = self.disabled_at {
            return Ok(DisablePlan {
                version: expected_current_version,
                disabled_at,
                changed: false,
            });
        }

        self.disabled_at = Some(now);
        self.updated_at = now;
        Ok(DisablePlan {
            version: expected_current_version,
            disabled_at: now,
            changed: true,
        })
    }

    pub(crate) fn diff(
        &self,
        from_version: Option<u64>,
        to_version: u64,
    ) -> Result<AssetDiff, AssetError> {
        let from = from_version
            .map(|version| {
                self.versions
                    .get(&version)
                    .ok_or(AssetError::VersionNotFound { version })
            })
            .transpose()?;
        let to = self
            .versions
            .get(&to_version)
            .ok_or(AssetError::VersionNotFound {
                version: to_version,
            })?;
        AssetDiff::between(
            from_version,
            from.map(|version| &version.definition),
            to_version,
            &to.definition,
        )
    }

    fn ensure_definition_kind(&self, definition: &AssetDefinition) -> Result<(), AssetError> {
        if definition.kind() != self.kind {
            return Err(AssetError::DefinitionKindMismatch {
                expected: self.kind,
                actual: definition.kind(),
            });
        }
        Ok(())
    }

    fn ensure_open_target(&self, version: u64) -> Result<(), AssetError> {
        if !self.versions.contains_key(&version) {
            return Err(AssetError::VersionNotFound { version });
        }
        let open = self.open_version().map(|open| open.version);
        if open != Some(version) {
            return Err(AssetError::VersionConflict {
                expected: Some(version),
                actual: open,
            });
        }
        Ok(())
    }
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
        AssetKind::Provider | AssetKind::Route => {
            if !name.bytes().all(|byte| byte.is_ascii_graphic()) {
                return Err(AssetError::InvalidAssetNameCharacters { kind });
            }
        }
    }
    Ok(())
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct DraftPlan {
    pub(crate) version: u64,
    pub(crate) definition: AssetDefinition,
    pub(crate) diff: AssetDiff,
    pub(crate) new_version: bool,
    pub(crate) changed: bool,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct PublishPlan {
    pub(crate) version: u64,
    pub(crate) definition: AssetDefinition,
    pub(crate) diff: AssetDiff,
    pub(crate) published_by: Uuid,
    pub(crate) published_at: OffsetDateTime,
    pub(crate) changed: bool,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct DisablePlan {
    pub(crate) version: u64,
    pub(crate) disabled_at: OffsetDateTime,
    pub(crate) changed: bool,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct AssetDiff {
    pub(crate) from_version: Option<u64>,
    pub(crate) to_version: u64,
    pub(crate) changes: Vec<AssetFieldChange>,
}

impl AssetDiff {
    fn between(
        from_version: Option<u64>,
        from: Option<&AssetDefinition>,
        to_version: u64,
        to: &AssetDefinition,
    ) -> Result<Self, AssetError> {
        if from.is_some_and(|definition| definition.kind() != to.kind()) {
            return Err(AssetError::DiffKindMismatch {
                from: from.map(AssetDefinition::kind).unwrap_or_else(|| to.kind()),
                to: to.kind(),
            });
        }

        let mut changes = Vec::new();
        match (from, to) {
            (None, AssetDefinition::Model(model)) => push_model_changes(&mut changes, None, model),
            (Some(AssetDefinition::Model(before)), AssetDefinition::Model(after)) => {
                push_model_changes(&mut changes, Some(before), after);
            }
            (None, AssetDefinition::Provider(provider)) => {
                push_provider_changes(&mut changes, None, provider);
            }
            (Some(AssetDefinition::Provider(before)), AssetDefinition::Provider(after)) => {
                push_provider_changes(&mut changes, Some(before), after);
            }
            (None, AssetDefinition::Route(route)) => push_route_changes(&mut changes, None, route),
            (Some(AssetDefinition::Route(before)), AssetDefinition::Route(after)) => {
                push_route_changes(&mut changes, Some(before), after);
            }
            (Some(_), _) => {
                return Err(AssetError::DiffKindMismatch {
                    from: from.map(AssetDefinition::kind).unwrap_or_else(|| to.kind()),
                    to: to.kind(),
                });
            }
        }
        Ok(Self {
            from_version,
            to_version,
            changes,
        })
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct AssetFieldChange {
    pub(crate) field: String,
    pub(crate) before: Option<String>,
    pub(crate) after: Option<String>,
}

fn push_field_change(
    changes: &mut Vec<AssetFieldChange>,
    field: &str,
    before: Option<String>,
    after: String,
) {
    if before.as_ref() != Some(&after) {
        changes.push(AssetFieldChange {
            field: field.to_owned(),
            before,
            after: Some(after),
        });
    }
}

fn push_model_changes(
    changes: &mut Vec<AssetFieldChange>,
    before: Option<&ModelDefinition>,
    after: &ModelDefinition,
) {
    let capabilities = |definition: &ModelDefinition| {
        definition
            .capabilities
            .iter()
            .map(|capability| capability.as_str())
            .collect::<Vec<_>>()
            .join(",")
    };
    push_field_change(
        changes,
        "capabilities",
        before.map(capabilities),
        capabilities(after),
    );
    push_field_change(
        changes,
        "max_context_tokens",
        before.map(|definition| definition.max_context_tokens.to_string()),
        after.max_context_tokens.to_string(),
    );
    push_field_change(
        changes,
        "max_request_bytes",
        before.map(|definition| definition.max_request_bytes.to_string()),
        after.max_request_bytes.to_string(),
    );
}

fn push_provider_changes(
    changes: &mut Vec<AssetFieldChange>,
    before: Option<&ProviderDefinition>,
    after: &ProviderDefinition,
) {
    push_field_change(
        changes,
        "protocol",
        before.map(|definition| definition.protocol.as_str().to_owned()),
        after.protocol.as_str().to_owned(),
    );
    push_field_change(
        changes,
        "base_url",
        before.map(|definition| definition.base_url.as_str().to_owned()),
        after.base_url.as_str().to_owned(),
    );
    push_field_change(
        changes,
        "credential_ref",
        before.map(|definition| definition.credential_ref.clone()),
        after.credential_ref.clone(),
    );
    push_field_change(
        changes,
        "display_name",
        before.map(|definition| definition.display_name.clone().unwrap_or_default()),
        after.display_name.clone().unwrap_or_default(),
    );
    let provider_models = |definition: &ProviderDefinition| {
        definition
            .models
            .iter()
            .map(|model| {
                let modalities = model
                    .input_modalities
                    .iter()
                    .map(|modality| modality.as_str())
                    .collect::<Vec<_>>()
                    .join(",");
                let reasoning = model.reasoning.as_ref().map_or_else(
                    || "off".to_owned(),
                    |reasoning| {
                        reasoning
                            .levels
                            .iter()
                            .map(|level| {
                                format!(
                                    "{}={}",
                                    level.level.as_str(),
                                    level.api_value.as_deref().unwrap_or("")
                                )
                            })
                            .collect::<Vec<_>>()
                            .join(",")
                    },
                );
                format!(
                    "{}:{}:{}:{}:{}:{}:{}",
                    model.provider_model_id,
                    model.upstream_model,
                    model.display_name.as_deref().unwrap_or(""),
                    model.max_context_tokens,
                    model.max_output_tokens,
                    modalities,
                    reasoning
                )
            })
            .collect::<Vec<_>>()
            .join("|")
    };
    push_field_change(
        changes,
        "models",
        before.map(provider_models),
        provider_models(after),
    );
}

fn push_route_changes(
    changes: &mut Vec<AssetFieldChange>,
    before: Option<&RouteDefinition>,
    after: &RouteDefinition,
) {
    let candidates = |definition: &RouteDefinition| {
        definition
            .candidates
            .iter()
            .map(|candidate| {
                format!(
                    "{}:{}:{}",
                    candidate.provider_id,
                    candidate
                        .provider_model_id
                        .map(|id| id.to_string())
                        .unwrap_or_else(|| "unbound".to_owned()),
                    candidate.weight
                )
            })
            .collect::<Vec<_>>()
            .join(",")
    };
    push_field_change(
        changes,
        "model_id",
        before.map(|definition| definition.model_id.to_string()),
        after.model_id.to_string(),
    );
    push_field_change(
        changes,
        "candidates",
        before.map(candidates),
        candidates(after),
    );
}

pub(crate) fn validate_route_publication(
    expected_tenant: &str,
    route: &Asset,
    model: Option<&Asset>,
    providers: &[Option<&Asset>],
    another_enabled_route_exists: bool,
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
    let open = route
        .open_version()
        .ok_or(AssetError::NoOpenAssetVersion { asset_id: route.id })?;
    if open.state != ReviewState::Draft {
        return Err(AssetError::InvalidVersionState {
            version: open.version,
            expected: ReviewState::Draft,
            actual: open.state,
        });
    }
    let AssetDefinition::Route(definition) = &open.definition else {
        return Err(AssetError::DefinitionKindMismatch {
            expected: AssetKind::Route,
            actual: open.definition.kind(),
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
    validate_published_reference(expected_tenant, AssetKind::Model, model)?;
    let Some(AssetDefinition::Model(model_definition)) = model.current_definition() else {
        return Err(AssetError::DefinitionKindMismatch {
            expected: AssetKind::Model,
            actual: model
                .current_definition()
                .map_or(model.kind, AssetDefinition::kind),
        });
    };
    model_definition.validate()?;
    if !model_definition.supports(ModelCapability::TextChat) {
        return Err(AssetError::ModelTextChatRequired { model_id: model.id });
    }

    if providers.len() != definition.candidates.len() {
        return Err(AssetError::CandidateProviderCountMismatch {
            expected: definition.candidates.len(),
            actual: providers.len(),
        });
    }
    for (index, (candidate, provider)) in definition
        .candidates
        .iter()
        .zip(providers.iter())
        .enumerate()
    {
        let provider = provider.ok_or(AssetError::MissingAssetReference {
            kind: AssetKind::Provider,
            id: candidate.provider_id,
        })?;
        if provider.id != candidate.provider_id {
            return Err(AssetError::CandidateProviderMismatch {
                index,
                expected: candidate.provider_id,
                actual: provider.id,
            });
        }
        validate_published_reference(expected_tenant, AssetKind::Provider, provider)?;
        if let Some(AssetDefinition::Provider(provider_definition)) = provider.current_definition()
        {
            provider_definition.validate()?;
            let provider_model_id =
                candidate
                    .provider_model_id
                    .ok_or(AssetError::MissingProviderModelBinding {
                        provider_id: candidate.provider_id,
                    })?;
            if provider_definition.model(provider_model_id).is_none() {
                return Err(AssetError::ProviderModelNotInCatalog {
                    provider_id: candidate.provider_id,
                    provider_model_id,
                });
            }
        }
    }

    if another_enabled_route_exists {
        return Err(AssetError::ConflictingEnabledRoute {
            model_id: definition.model_id,
        });
    }
    Ok(())
}

fn validate_published_reference(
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
    let current = asset
        .current_version()
        .ok_or(AssetError::UnpublishedAssetReference { asset_id: asset.id })?;
    if current.state != ReviewState::Published {
        return Err(AssetError::UnpublishedAssetReference { asset_id: asset.id });
    }
    if current.definition.kind() != expected_kind {
        return Err(AssetError::DefinitionKindMismatch {
            expected: expected_kind,
            actual: current.definition.kind(),
        });
    }
    current.definition.validate()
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
    #[error("asset version must be at least one, got {version}")]
    InvalidAssetVersion { version: u64 },
    #[error("model must declare at least one capability")]
    EmptyModelCapabilities,
    #[error("model max_context_tokens must be greater than zero")]
    InvalidContextTokenLimit,
    #[error("model max_request_bytes must be between 1 and 4194304")]
    InvalidRequestByteLimit,
    #[error("credential_ref must not be empty")]
    EmptyCredentialRef,
    #[error("credential_ref exceeds 200 bytes")]
    CredentialRefTooLong,
    #[error("credential_ref accepts visible ASCII characters only")]
    InvalidCredentialRefCharacters,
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
    #[error("provider model IDs must be unique within a provider version")]
    DuplicateProviderModelId { provider_model_id: Uuid },
    #[error("upstream model IDs must be unique within a provider version")]
    DuplicateUpstreamModel { upstream_model: String },
    #[error("provider model {provider_model_id} conflicts with its historical upstream identity")]
    ProviderModelIdentityConflict { provider_model_id: Uuid },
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
    #[error("route candidate provider {provider_id} requires a provider model binding")]
    MissingProviderModelBinding { provider_id: Uuid },
    #[error(
        "provider model {provider_model_id} is not in provider {provider_id}'s published catalog"
    )]
    ProviderModelNotInCatalog {
        provider_id: Uuid,
        provider_model_id: Uuid,
    },
    #[error(
        "provider model {provider_model_id} is still referenced by an enabled route of provider {provider_id}"
    )]
    ProviderModelInUse {
        provider_id: Uuid,
        provider_model_id: Uuid,
    },
    #[error("route must contain between 1 and 32 candidates")]
    InvalidRouteCandidateCount,
    #[error("route candidate {provider_id} has zero weight")]
    ZeroRouteWeight { provider_id: Uuid },
    #[error("route candidate provider {provider_id} is duplicated")]
    DuplicateRouteProvider { provider_id: Uuid },
    #[error("route candidate weight total overflowed")]
    RouteWeightOverflow,
    #[error("version conflict: expected {expected:?}, actual {actual:?}")]
    VersionConflict {
        expected: Option<u64>,
        actual: Option<u64>,
    },
    #[error("asset version {version} was not found")]
    VersionNotFound { version: u64 },
    #[error("asset version {version} must be {expected:?}, got {actual:?}")]
    InvalidVersionState {
        version: u64,
        expected: ReviewState,
        actual: ReviewState,
    },
    #[error("asset version number overflowed")]
    VersionOverflow,
    #[error("asset version {version} lacks publication metadata")]
    MissingPublicationMetadata { version: u64 },
    #[error("cannot diff asset definitions from {from:?} to {to:?}")]
    DiffKindMismatch { from: AssetKind, to: AssetKind },
    #[error("asset {asset_id} has no open version")]
    NoOpenAssetVersion { asset_id: Uuid },
    #[error("required {kind:?} asset {id} is missing")]
    MissingAssetReference { kind: AssetKind, id: Uuid },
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
    #[error("route candidate provider count mismatch: expected {expected}, actual {actual}")]
    CandidateProviderCountMismatch { expected: usize, actual: usize },
    #[error("asset {asset_id} is not currently published")]
    UnpublishedAssetReference { asset_id: Uuid },
    #[error("asset {asset_id} is disabled")]
    DisabledAssetReference { asset_id: Uuid },
    #[error("model {model_id} does not support text_chat")]
    ModelTextChatRequired { model_id: Uuid },
    #[error("another enabled route already exists for model {model_id}")]
    ConflictingEnabledRoute { model_id: Uuid },
    #[error("the complete asset snapshot is inconsistent")]
    SnapshotCorruption,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn now() -> OffsetDateTime {
        OffsetDateTime::from_unix_timestamp(1_800_000_000).expect("valid test timestamp")
    }

    fn model() -> AssetDefinition {
        AssetDefinition::Model(ModelDefinition {
            capabilities: BTreeSet::from([ModelCapability::TextChat]),
            max_context_tokens: 32_000,
            max_request_bytes: 1024 * 1024,
        })
    }

    fn provider() -> AssetDefinition {
        AssetDefinition::Provider(ProviderDefinition {
            protocol: ProviderProtocol::AnthropicMessages,
            base_url: ProviderBaseUrl::parse("https://provider.example.com")
                .expect("valid provider URL"),
            credential_ref: "providers/primary".to_owned(),
            display_name: None,
            models: Vec::new(),
        })
    }

    fn provider_with_model(provider_model_id: Uuid) -> AssetDefinition {
        AssetDefinition::Provider(ProviderDefinition {
            protocol: ProviderProtocol::AnthropicMessages,
            base_url: ProviderBaseUrl::parse("https://provider.example.com")
                .expect("valid provider URL"),
            credential_ref: "providers/primary".to_owned(),
            display_name: Some("Primary Provider".to_owned()),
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
        .0
    }

    fn publish(asset: &mut Asset, actor: Uuid) {
        asset.prepare_publish(1, actor, now()).expect("publish");
    }

    #[test]
    fn draft_can_be_published_directly() {
        let actor = Uuid::new_v4();
        let mut asset = create(AssetKind::Model, "chat-default", model());
        assert_eq!(
            asset.open_version().map(|version| version.state),
            Some(ReviewState::Draft)
        );

        let plan = asset.prepare_publish(1, actor, now()).expect("publish");
        assert!(plan.changed);
        assert_eq!(plan.published_by, actor);
        assert_eq!(plan.published_at, now());
        assert_eq!(asset.current_version_number(), Some(1));
        assert_eq!(
            asset.current_version().map(|version| version.state),
            Some(ReviewState::Published)
        );
        assert!(asset.open_version().is_none());

        let next = asset
            .prepare_draft(None, model(), now())
            .expect("new draft");
        assert_eq!(next.version, 2);
        assert!(next.new_version);
    }

    #[test]
    fn published_version_is_immutable_and_repeat_publish_is_idempotent() {
        let actor = Uuid::new_v4();
        let mut asset = create(AssetKind::Model, "chat-default", model());
        asset.prepare_publish(1, actor, now()).expect("publish");
        let published = asset.version(1).expect("published version").clone();
        let later = now() + time::Duration::seconds(60);

        let second = asset
            .prepare_publish(1, Uuid::new_v4(), later)
            .expect("idempotent publish");
        assert!(!second.changed);
        assert_eq!(second.published_by, actor);
        assert_eq!(second.published_at, now());
        assert_eq!(asset.version(1), Some(&published));
        assert_eq!(asset.updated_at, now());

        assert_eq!(
            asset.prepare_draft(Some(1), model(), later),
            Err(AssetError::VersionConflict {
                expected: Some(1),
                actual: None,
            })
        );
        assert_eq!(asset.version(1), Some(&published));
        assert_eq!(asset.updated_at, now());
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
        let provider_id = Uuid::new_v4();
        let mut route = RouteDefinition {
            model_id: Uuid::new_v4(),
            candidates: vec![RouteCandidate {
                provider_id,
                provider_model_id: Some(Uuid::new_v4()),
                weight: 0,
            }],
        };
        assert!(matches!(
            route.validate(),
            Err(AssetError::ZeroRouteWeight { .. })
        ));
        route.candidates[0].weight = 1;
        route.candidates.push(RouteCandidate {
            provider_id,
            provider_model_id: Some(Uuid::new_v4()),
            weight: 2,
        });
        assert!(matches!(
            route.validate(),
            Err(AssetError::DuplicateRouteProvider { .. })
        ));
        route.candidates[1].provider_id = Uuid::new_v4();
        assert_eq!(route.total_weight(), Ok(3));
    }

    #[test]
    fn route_publication_requires_published_enabled_same_tenant_references() {
        let actor = Uuid::new_v4();
        let provider_model_id = Uuid::new_v4();
        let mut model_asset = create(AssetKind::Model, "chat-default", model());
        let mut provider_asset = create(
            AssetKind::Provider,
            "primary",
            provider_with_model(provider_model_id),
        );
        publish(&mut model_asset, actor);
        publish(&mut provider_asset, actor);
        let route_definition = AssetDefinition::Route(RouteDefinition {
            model_id: model_asset.id,
            candidates: vec![RouteCandidate {
                provider_id: provider_asset.id,
                provider_model_id: Some(provider_model_id),
                weight: 1,
            }],
        });
        let route_asset = create(AssetKind::Route, "chat-route", route_definition);

        validate_route_publication(
            "default",
            &route_asset,
            Some(&model_asset),
            &[Some(&provider_asset)],
            false,
        )
        .expect("valid route");

        let mut unbound = route_asset.clone();
        {
            let AssetDefinition::Route(route) = &mut unbound
                .versions
                .get_mut(&1)
                .expect("route version")
                .definition
            else {
                unreachable!()
            };
            route.candidates[0].provider_model_id = None;
        }
        assert!(matches!(
            validate_route_publication(
                "default",
                &unbound,
                Some(&model_asset),
                &[Some(&provider_asset)],
                false,
            ),
            Err(AssetError::MissingProviderModelBinding { .. })
        ));
        {
            let AssetDefinition::Route(route) = &mut unbound
                .versions
                .get_mut(&1)
                .expect("route version")
                .definition
            else {
                unreachable!()
            };
            route.candidates[0].provider_model_id = Some(Uuid::new_v4());
        }
        assert!(matches!(
            validate_route_publication(
                "default",
                &unbound,
                Some(&model_asset),
                &[Some(&provider_asset)],
                false,
            ),
            Err(AssetError::ProviderModelNotInCatalog { .. })
        ));

        provider_asset.disabled_at = Some(now());
        assert!(matches!(
            validate_route_publication(
                "default",
                &route_asset,
                Some(&model_asset),
                &[Some(&provider_asset)],
                false,
            ),
            Err(AssetError::DisabledAssetReference { .. })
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

    #[test]
    fn provider_diff_never_contains_secret_material() {
        let actor = Uuid::new_v4();
        let mut asset = create(AssetKind::Provider, "primary", provider());
        publish(&mut asset, actor);
        let AssetDefinition::Provider(mut replacement) = provider() else {
            unreachable!()
        };
        replacement.credential_ref = "providers/secondary".to_owned();
        asset
            .prepare_draft(None, AssetDefinition::Provider(replacement), now())
            .expect("draft");
        let diff = asset.diff(Some(1), 2).expect("diff");
        assert!(diff.changes.iter().any(|change| {
            change.field == "credential_ref"
                && change.after.as_deref() == Some("providers/secondary")
        }));
        assert!(diff.changes.iter().all(|change| {
            change.before.as_deref() != Some("api-key")
                && change.after.as_deref() != Some("api-key")
        }));
    }
}
