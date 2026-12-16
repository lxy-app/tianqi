use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};
use utoipa::{IntoParams, ToSchema};
use uuid::Uuid;

use super::super::dto::format_timestamp;
use crate::{
    application::asset::{
        AssetApplicationError, AssetDiffQuery, AssetDiffView, AssetListQuery, AssetMutation,
        AssetPage, AssetStatusFilter, AssetSummary, DiscoveredModel, ProviderDiscoveryResult,
        SnapshotFailure, SnapshotHealth, SnapshotStatusView,
    },
    domain::asset::{
        Asset, AssetDefinition, AssetFieldChange, AssetKind, AssetVersion, InputModality,
        ModelCapability, ModelDefinition, ProviderBaseUrl, ProviderDefinition,
        ProviderModelDefinition, ProviderProtocol, ProviderReasoning, ReasoningLevel,
        ReasoningLevelKey, ReviewState, RouteCandidate, RouteDefinition,
    },
};

#[derive(Clone, Copy, Debug, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub(crate) enum AssetKindDto {
    Model,
    Provider,
    Route,
}

impl From<AssetKind> for AssetKindDto {
    fn from(kind: AssetKind) -> Self {
        match kind {
            AssetKind::Model => Self::Model,
            AssetKind::Provider => Self::Provider,
            AssetKind::Route => Self::Route,
        }
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub(crate) enum ReviewStateDto {
    Draft,
    Published,
}

impl From<ReviewState> for ReviewStateDto {
    fn from(state: ReviewState) -> Self {
        match state {
            ReviewState::Draft => Self::Draft,
            ReviewState::Published => Self::Published,
        }
    }
}

impl From<ReviewStateDto> for ReviewState {
    fn from(state: ReviewStateDto) -> Self {
        match state {
            ReviewStateDto::Draft => Self::Draft,
            ReviewStateDto::Published => Self::Published,
        }
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub(crate) enum AssetStatusDto {
    Draft,
    Published,
    Disabled,
}

impl From<AssetStatusDto> for AssetStatusFilter {
    fn from(status: AssetStatusDto) -> Self {
        match status {
            AssetStatusDto::Draft => Self::Draft,
            AssetStatusDto::Published => Self::Published,
            AssetStatusDto::Disabled => Self::Disabled,
        }
    }
}

impl From<ReviewState> for AssetStatusDto {
    fn from(state: ReviewState) -> Self {
        match state {
            ReviewState::Draft => Self::Draft,
            ReviewState::Published => Self::Published,
        }
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub(crate) enum ModelCapabilityDto {
    TextChat,
}

impl From<ModelCapabilityDto> for ModelCapability {
    fn from(capability: ModelCapabilityDto) -> Self {
        match capability {
            ModelCapabilityDto::TextChat => Self::TextChat,
        }
    }
}

impl From<ModelCapability> for ModelCapabilityDto {
    fn from(capability: ModelCapability) -> Self {
        match capability {
            ModelCapability::TextChat => Self::TextChat,
        }
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub(crate) enum ProviderProtocolDto {
    AnthropicMessages,
    #[serde(rename = "openai_compatible")]
    OpenAiCompatible,
}

impl From<ProviderProtocolDto> for ProviderProtocol {
    fn from(protocol: ProviderProtocolDto) -> Self {
        match protocol {
            ProviderProtocolDto::AnthropicMessages => Self::AnthropicMessages,
            ProviderProtocolDto::OpenAiCompatible => Self::OpenAiCompatible,
        }
    }
}

impl From<ProviderProtocol> for ProviderProtocolDto {
    fn from(protocol: ProviderProtocol) -> Self {
        match protocol {
            ProviderProtocol::AnthropicMessages => Self::AnthropicMessages,
            ProviderProtocol::OpenAiCompatible => Self::OpenAiCompatible,
        }
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub(crate) enum InputModalityDto {
    Text,
    Image,
}

impl From<InputModalityDto> for InputModality {
    fn from(modality: InputModalityDto) -> Self {
        match modality {
            InputModalityDto::Text => Self::Text,
            InputModalityDto::Image => Self::Image,
        }
    }
}

impl From<InputModality> for InputModalityDto {
    fn from(modality: InputModality) -> Self {
        match modality {
            InputModality::Text => Self::Text,
            InputModality::Image => Self::Image,
        }
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub(crate) enum ReasoningLevelKeyDto {
    Off,
    Low,
    Medium,
    High,
    Max,
}

impl From<ReasoningLevelKeyDto> for ReasoningLevelKey {
    fn from(level: ReasoningLevelKeyDto) -> Self {
        match level {
            ReasoningLevelKeyDto::Off => Self::Off,
            ReasoningLevelKeyDto::Low => Self::Low,
            ReasoningLevelKeyDto::Medium => Self::Medium,
            ReasoningLevelKeyDto::High => Self::High,
            ReasoningLevelKeyDto::Max => Self::Max,
        }
    }
}

impl From<ReasoningLevelKey> for ReasoningLevelKeyDto {
    fn from(level: ReasoningLevelKey) -> Self {
        match level {
            ReasoningLevelKey::Off => Self::Off,
            ReasoningLevelKey::Low => Self::Low,
            ReasoningLevelKey::Medium => Self::Medium,
            ReasoningLevelKey::High => Self::High,
            ReasoningLevelKey::Max => Self::Max,
        }
    }
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct CreateModelRequest {
    name: String,
    capabilities: Vec<ModelCapabilityDto>,
    #[schema(minimum = 1)]
    max_context_tokens: u32,
    #[schema(minimum = 1, maximum = 4194304)]
    max_request_bytes: u32,
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct UpdateModelDraftRequest {
    #[schema(minimum = 1)]
    version: u64,
    source_state: ReviewStateDto,
    capabilities: Vec<ModelCapabilityDto>,
    #[schema(minimum = 1)]
    max_context_tokens: u32,
    #[schema(minimum = 1, maximum = 4194304)]
    max_request_bytes: u32,
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct ProviderModelReasoningRequest {
    levels: Vec<ProviderReasoningLevelRequest>,
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct ProviderReasoningLevelRequest {
    level: ReasoningLevelKeyDto,
    api_value: Option<String>,
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct ProviderModelRequest {
    #[schema(value_type = Option<Uuid>)]
    provider_model_id: Option<Uuid>,
    upstream_model: String,
    display_name: Option<String>,
    #[schema(minimum = 1)]
    max_context_tokens: u32,
    #[schema(minimum = 1)]
    max_output_tokens: u32,
    input_modalities: Vec<InputModalityDto>,
    reasoning: Option<ProviderModelReasoningRequest>,
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct CreateProviderRequest {
    name: String,
    protocol: ProviderProtocolDto,
    base_url: String,
    credential_ref: String,
    display_name: Option<String>,
    #[serde(default)]
    models: Vec<ProviderModelRequest>,
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct UpdateProviderDraftRequest {
    #[schema(minimum = 1)]
    version: u64,
    source_state: ReviewStateDto,
    protocol: ProviderProtocolDto,
    base_url: String,
    credential_ref: String,
    display_name: Option<String>,
    models: Option<Vec<ProviderModelRequest>>,
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct RouteCandidateRequest {
    provider_id: Uuid,
    provider_model_id: Option<Uuid>,
    #[schema(minimum = 1)]
    weight: u32,
}

impl From<RouteCandidateRequest> for RouteCandidate {
    fn from(candidate: RouteCandidateRequest) -> Self {
        Self {
            provider_id: candidate.provider_id,
            provider_model_id: candidate.provider_model_id,
            weight: candidate.weight,
        }
    }
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct CreateRouteRequest {
    name: String,
    model_id: Uuid,
    candidates: Vec<RouteCandidateRequest>,
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct UpdateRouteDraftRequest {
    #[schema(minimum = 1)]
    version: u64,
    source_state: ReviewStateDto,
    model_id: Uuid,
    candidates: Vec<RouteCandidateRequest>,
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct AssetVersionRequest {
    #[schema(minimum = 1)]
    version: u64,
}

impl AssetVersionRequest {
    pub(crate) const fn version(self) -> u64 {
        self.version
    }
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct ModelDiscoveryRequest {
    #[schema(minimum = 1)]
    connection_version: u64,
}

impl ModelDiscoveryRequest {
    pub(crate) const fn connection_version(self) -> u64 {
        self.connection_version
    }
}

#[derive(Debug, Serialize, ToSchema)]
pub(crate) struct ModelDiscoveryItemResponse {
    upstream_model: String,
    display_name: Option<String>,
    max_context_tokens: Option<u32>,
    max_output_tokens: Option<u32>,
    input_modalities: Vec<InputModalityDto>,
    reasoning_levels: Vec<ProviderReasoningLevelResponse>,
}

impl From<DiscoveredModel> for ModelDiscoveryItemResponse {
    fn from(model: DiscoveredModel) -> Self {
        Self {
            upstream_model: model.upstream_model,
            display_name: model.display_name,
            max_context_tokens: model.max_context_tokens,
            max_output_tokens: model.max_output_tokens,
            input_modalities: model.input_modalities.into_iter().map(Into::into).collect(),
            reasoning_levels: model
                .reasoning_levels
                .into_iter()
                .map(|level| ProviderReasoningLevelResponse {
                    level: level.level.into(),
                    api_value: Some(level.api_value),
                })
                .collect(),
        }
    }
}

#[derive(Debug, Serialize, ToSchema)]
pub(crate) struct ModelDiscoveryResponse {
    provider_id: Uuid,
    connection_version: u64,
    protocol: ProviderProtocolDto,
    items: Vec<ModelDiscoveryItemResponse>,
    truncated: bool,
    fetched_at: String,
}

impl From<ProviderDiscoveryResult> for ModelDiscoveryResponse {
    fn from(result: ProviderDiscoveryResult) -> Self {
        Self {
            provider_id: result.provider_id,
            connection_version: result.connection_version,
            protocol: result.protocol.into(),
            items: result.items.into_iter().map(Into::into).collect(),
            truncated: result.truncated,
            fetched_at: format_timestamp(result.fetched_at),
        }
    }
}

pub(crate) trait CreateAssetRequest {
    fn into_create(self) -> Result<(String, AssetDefinition), AssetApplicationError>;
}

pub(crate) trait UpdateDraftRequest {
    fn into_draft(
        self,
    ) -> Result<(Option<u64>, ReviewState, AssetDefinition, bool), AssetApplicationError>;
}

impl CreateAssetRequest for CreateModelRequest {
    fn into_create(self) -> Result<(String, AssetDefinition), AssetApplicationError> {
        Ok((
            self.name,
            AssetDefinition::Model(model_definition(
                self.capabilities,
                self.max_context_tokens,
                self.max_request_bytes,
            )),
        ))
    }
}

impl UpdateDraftRequest for UpdateModelDraftRequest {
    fn into_draft(
        self,
    ) -> Result<(Option<u64>, ReviewState, AssetDefinition, bool), AssetApplicationError> {
        Ok((
            Some(self.version),
            self.source_state.into(),
            AssetDefinition::Model(model_definition(
                self.capabilities,
                self.max_context_tokens,
                self.max_request_bytes,
            )),
            false,
        ))
    }
}

impl CreateAssetRequest for CreateProviderRequest {
    fn into_create(self) -> Result<(String, AssetDefinition), AssetApplicationError> {
        Ok((
            self.name,
            AssetDefinition::Provider(provider_definition(
                self.protocol,
                self.base_url,
                self.credential_ref,
                self.display_name,
                self.models,
            )?),
        ))
    }
}

impl UpdateDraftRequest for UpdateProviderDraftRequest {
    fn into_draft(
        self,
    ) -> Result<(Option<u64>, ReviewState, AssetDefinition, bool), AssetApplicationError> {
        let preserve_catalog = self.models.is_none();
        Ok((
            Some(self.version),
            self.source_state.into(),
            AssetDefinition::Provider(provider_definition(
                self.protocol,
                self.base_url,
                self.credential_ref,
                self.display_name,
                self.models.unwrap_or_default(),
            )?),
            preserve_catalog,
        ))
    }
}

impl CreateAssetRequest for CreateRouteRequest {
    fn into_create(self) -> Result<(String, AssetDefinition), AssetApplicationError> {
        Ok((
            self.name,
            AssetDefinition::Route(route_definition(self.model_id, self.candidates)),
        ))
    }
}

impl UpdateDraftRequest for UpdateRouteDraftRequest {
    fn into_draft(
        self,
    ) -> Result<(Option<u64>, ReviewState, AssetDefinition, bool), AssetApplicationError> {
        Ok((
            Some(self.version),
            self.source_state.into(),
            AssetDefinition::Route(route_definition(self.model_id, self.candidates)),
            false,
        ))
    }
}

fn model_definition(
    capabilities: Vec<ModelCapabilityDto>,
    max_context_tokens: u32,
    max_request_bytes: u32,
) -> ModelDefinition {
    ModelDefinition {
        capabilities: capabilities
            .into_iter()
            .map(Into::into)
            .collect::<BTreeSet<_>>(),
        max_context_tokens,
        max_request_bytes,
    }
}

fn normalized_optional_text(value: Option<String>) -> Option<String> {
    value
        .map(|value| value.trim().to_owned())
        .filter(|value| !value.is_empty())
}

fn provider_definition(
    protocol: ProviderProtocolDto,
    base_url: String,
    credential_ref: String,
    display_name: Option<String>,
    models: Vec<ProviderModelRequest>,
) -> Result<ProviderDefinition, AssetApplicationError> {
    let base_url =
        ProviderBaseUrl::parse(&base_url).map_err(AssetApplicationError::InvalidDefinition)?;
    let models = models
        .into_iter()
        .enumerate()
        .map(|(index, model)| provider_model_definition(model, index))
        .collect::<Result<Vec<_>, _>>()?;
    Ok(ProviderDefinition {
        protocol: protocol.into(),
        base_url,
        credential_ref,
        display_name: normalized_optional_text(display_name),
        models,
    })
}

fn provider_model_definition(
    model: ProviderModelRequest,
    index: usize,
) -> Result<ProviderModelDefinition, AssetApplicationError> {
    let input_modalities = model
        .input_modalities
        .into_iter()
        .map(Into::into)
        .collect::<BTreeSet<_>>();
    let reasoning = model.reasoning.map(|reasoning| ProviderReasoning {
        levels: reasoning
            .levels
            .into_iter()
            .map(|level| ReasoningLevel {
                level: level.level.into(),
                api_value: normalized_optional_text(level.api_value),
            })
            .collect(),
    });
    Ok(ProviderModelDefinition {
        provider_model_id: model.provider_model_id.unwrap_or_default(),
        upstream_model: model.upstream_model.trim().to_owned(),
        display_name: normalized_optional_text(model.display_name),
        max_context_tokens: model.max_context_tokens,
        max_output_tokens: model.max_output_tokens,
        input_modalities,
        reasoning,
        position: u32::try_from(index).map_err(|_| AssetApplicationError::InvalidQuery)?,
    })
}

fn route_definition(model_id: Uuid, candidates: Vec<RouteCandidateRequest>) -> RouteDefinition {
    RouteDefinition {
        model_id,
        candidates: candidates.into_iter().map(Into::into).collect(),
    }
}

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub(crate) struct ListAssetsParams {
    #[param(default = 1, minimum = 1)]
    #[serde(default = "default_page")]
    page: u64,
    #[param(default = 20, minimum = 1, maximum = 100)]
    #[serde(default = "default_page_size")]
    page_size: u64,
    #[param(required = false)]
    query: Option<String>,
    #[param(required = false)]
    status: Option<AssetStatusDto>,
}

impl TryFrom<ListAssetsParams> for AssetListQuery {
    type Error = AssetApplicationError;

    fn try_from(params: ListAssetsParams) -> Result<Self, Self::Error> {
        if params.query.as_ref().is_some_and(|query| query.len() > 200) {
            return Err(AssetApplicationError::InvalidQuery);
        }
        Ok(Self {
            page: params.page,
            page_size: params.page_size,
            query: params
                .query
                .map(|query| query.trim().to_owned())
                .filter(|query| !query.is_empty()),
            status: params.status.map(Into::into),
        })
    }
}

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub(crate) struct AssetDiffParams {
    #[param(required = false, minimum = 1)]
    from_version: Option<u64>,
    #[param(required = false, minimum = 1)]
    to_version: Option<u64>,
}

impl TryFrom<AssetDiffParams> for AssetDiffQuery {
    type Error = AssetApplicationError;

    fn try_from(params: AssetDiffParams) -> Result<Self, Self::Error> {
        if [params.from_version, params.to_version]
            .into_iter()
            .flatten()
            .any(|version| version == 0)
        {
            return Err(AssetApplicationError::InvalidQuery);
        }
        Ok(Self {
            from_version: params.from_version,
            to_version: params.to_version,
        })
    }
}

const fn default_page() -> u64 {
    1
}

const fn default_page_size() -> u64 {
    20
}

#[derive(Debug, Serialize, ToSchema)]
pub(crate) struct ModelDefinitionResponse {
    capabilities: Vec<ModelCapabilityDto>,
    max_context_tokens: u32,
    max_request_bytes: u32,
}

impl From<ModelDefinition> for ModelDefinitionResponse {
    fn from(definition: ModelDefinition) -> Self {
        Self {
            capabilities: definition
                .capabilities
                .into_iter()
                .map(Into::into)
                .collect(),
            max_context_tokens: definition.max_context_tokens,
            max_request_bytes: definition.max_request_bytes,
        }
    }
}

#[derive(Debug, Serialize, ToSchema)]
pub(crate) struct ProviderReasoningLevelResponse {
    level: ReasoningLevelKeyDto,
    api_value: Option<String>,
}

#[derive(Debug, Serialize, ToSchema)]
pub(crate) struct ProviderReasoningResponse {
    levels: Vec<ProviderReasoningLevelResponse>,
}

#[derive(Debug, Serialize, ToSchema)]
pub(crate) struct ProviderModelResponse {
    provider_model_id: Uuid,
    upstream_model: String,
    display_name: Option<String>,
    max_context_tokens: u32,
    max_output_tokens: u32,
    input_modalities: Vec<InputModalityDto>,
    reasoning: Option<ProviderReasoningResponse>,
    position: u32,
}

impl From<ProviderModelDefinition> for ProviderModelResponse {
    fn from(model: ProviderModelDefinition) -> Self {
        Self {
            provider_model_id: model.provider_model_id,
            upstream_model: model.upstream_model,
            display_name: model.display_name,
            max_context_tokens: model.max_context_tokens,
            max_output_tokens: model.max_output_tokens,
            input_modalities: model.input_modalities.into_iter().map(Into::into).collect(),
            reasoning: model.reasoning.map(|reasoning| ProviderReasoningResponse {
                levels: reasoning
                    .levels
                    .into_iter()
                    .map(|level| ProviderReasoningLevelResponse {
                        level: level.level.into(),
                        api_value: level.api_value,
                    })
                    .collect(),
            }),
            position: model.position,
        }
    }
}

#[derive(Debug, Serialize, ToSchema)]
pub(crate) struct ProviderDefinitionResponse {
    protocol: ProviderProtocolDto,
    base_url: String,
    credential_ref: String,
    display_name: Option<String>,
    models: Vec<ProviderModelResponse>,
}

impl From<ProviderDefinition> for ProviderDefinitionResponse {
    fn from(definition: ProviderDefinition) -> Self {
        Self {
            protocol: definition.protocol.into(),
            base_url: definition.base_url.as_str().to_owned(),
            credential_ref: definition.credential_ref,
            display_name: definition.display_name,
            models: definition.models.into_iter().map(Into::into).collect(),
        }
    }
}

#[derive(Debug, Serialize, ToSchema)]
pub(crate) struct RouteCandidateResponse {
    provider_id: Uuid,
    provider_model_id: Option<Uuid>,
    weight: u32,
}

impl From<RouteCandidate> for RouteCandidateResponse {
    fn from(candidate: RouteCandidate) -> Self {
        Self {
            provider_id: candidate.provider_id,
            provider_model_id: candidate.provider_model_id,
            weight: candidate.weight,
        }
    }
}

#[derive(Debug, Serialize, ToSchema)]
pub(crate) struct RouteDefinitionResponse {
    model_id: Uuid,
    candidates: Vec<RouteCandidateResponse>,
}

impl From<RouteDefinition> for RouteDefinitionResponse {
    fn from(definition: RouteDefinition) -> Self {
        Self {
            model_id: definition.model_id,
            candidates: definition.candidates.into_iter().map(Into::into).collect(),
        }
    }
}

#[derive(Debug, Serialize, ToSchema)]
#[serde(untagged)]
pub(crate) enum AssetDefinitionResponse {
    Model(ModelDefinitionResponse),
    Provider(ProviderDefinitionResponse),
    Route(RouteDefinitionResponse),
}

impl From<AssetDefinition> for AssetDefinitionResponse {
    fn from(definition: AssetDefinition) -> Self {
        match definition {
            AssetDefinition::Model(definition) => Self::Model(definition.into()),
            AssetDefinition::Provider(definition) => Self::Provider(definition.into()),
            AssetDefinition::Route(definition) => Self::Route(definition.into()),
        }
    }
}

#[derive(Debug, Serialize, ToSchema)]
pub(crate) struct VersionResponse {
    version: u64,
    state: ReviewStateDto,
    definition: AssetDefinitionResponse,
    submitted_by: Option<Uuid>,
    submitted_at: Option<String>,
    reviewed_by: Option<Uuid>,
    reviewed_at: Option<String>,
    published_by: Option<Uuid>,
    published_at: Option<String>,
}

impl From<AssetVersion> for VersionResponse {
    fn from(version: AssetVersion) -> Self {
        Self {
            version: version.version,
            state: version.state.into(),
            definition: version.definition.into(),
            submitted_by: version.submitted_by,
            submitted_at: version.submitted_at.map(format_timestamp),
            reviewed_by: version.reviewed_by,
            reviewed_at: version.reviewed_at.map(format_timestamp),
            published_by: version.published_by,
            published_at: version.published_at.map(format_timestamp),
        }
    }
}

#[derive(Debug, Serialize, ToSchema)]
pub(crate) struct AssetResponse {
    id: Uuid,
    tenant: String,
    kind: AssetKindDto,
    name: String,
    disabled_at: Option<String>,
    current_version: Option<u64>,
    versions: Vec<VersionResponse>,
    created_at: String,
    updated_at: String,
}

impl From<Asset> for AssetResponse {
    fn from(asset: Asset) -> Self {
        Self {
            id: asset.id,
            tenant: asset.tenant,
            kind: asset.kind.into(),
            name: asset.name,
            disabled_at: asset.disabled_at.map(format_timestamp),
            current_version: asset.current_version,
            versions: asset.versions.into_values().map(Into::into).collect(),
            created_at: format_timestamp(asset.created_at),
            updated_at: format_timestamp(asset.updated_at),
        }
    }
}

#[derive(Debug, Serialize, ToSchema)]
pub(crate) struct AssetSummaryResponse {
    id: Uuid,
    kind: AssetKindDto,
    name: String,
    display_name: Option<String>,
    disabled_at: Option<String>,
    current_version: Option<u64>,
    open_version: Option<u64>,
    open_state: Option<ReviewStateDto>,
    status: AssetStatusDto,
    created_at: String,
    updated_at: String,
}

impl From<AssetSummary> for AssetSummaryResponse {
    fn from(summary: AssetSummary) -> Self {
        let status = if summary.disabled_at.is_some() {
            AssetStatusDto::Disabled
        } else if let Some(state) = summary.open_state {
            state.into()
        } else {
            AssetStatusDto::Published
        };
        Self {
            id: summary.id,
            kind: summary.kind.into(),
            name: summary.name,
            display_name: summary.display_name,
            disabled_at: summary.disabled_at.map(format_timestamp),
            current_version: summary.current_version,
            open_version: summary.open_version,
            open_state: summary.open_state.map(Into::into),
            status,
            created_at: format_timestamp(summary.created_at),
            updated_at: format_timestamp(summary.updated_at),
        }
    }
}

#[derive(Debug, Serialize, ToSchema)]
pub(crate) struct AssetListResponse {
    items: Vec<AssetSummaryResponse>,
    page: u64,
    page_size: u64,
    total: u64,
}

impl From<AssetPage> for AssetListResponse {
    fn from(page: AssetPage) -> Self {
        Self {
            items: page.items.into_iter().map(Into::into).collect(),
            page: page.page,
            page_size: page.page_size,
            total: page.total,
        }
    }
}

#[derive(Debug, Serialize, ToSchema)]
pub(crate) struct AssetMutationResponse {
    asset: AssetResponse,
    release_version: Option<u64>,
    changed: bool,
}

impl From<AssetMutation> for AssetMutationResponse {
    fn from(mutation: AssetMutation) -> Self {
        Self {
            asset: mutation.asset.into(),
            release_version: mutation.release_version,
            changed: mutation.changed,
        }
    }
}

#[derive(Debug, Serialize, ToSchema)]
pub(crate) struct AssetChangeResponse {
    field: String,
    before: Option<String>,
    after: Option<String>,
}

impl From<AssetFieldChange> for AssetChangeResponse {
    fn from(change: AssetFieldChange) -> Self {
        Self {
            field: change.field,
            before: change.before,
            after: change.after,
        }
    }
}

#[derive(Debug, Serialize, ToSchema)]
pub(crate) struct AssetDiffResponse {
    asset_id: Uuid,
    from_version: Option<u64>,
    to_version: u64,
    changes: Vec<AssetChangeResponse>,
}

impl From<AssetDiffView> for AssetDiffResponse {
    fn from(view: AssetDiffView) -> Self {
        Self {
            asset_id: view.asset_id,
            from_version: view.diff.from_version,
            to_version: view.diff.to_version,
            changes: view.diff.changes.into_iter().map(Into::into).collect(),
        }
    }
}

#[derive(Clone, Copy, Debug, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub(crate) enum SnapshotHealthDto {
    Ready,
    Stale,
    Unavailable,
}

impl From<SnapshotHealth> for SnapshotHealthDto {
    fn from(health: SnapshotHealth) -> Self {
        match health {
            SnapshotHealth::Ready => Self::Ready,
            SnapshotHealth::Stale => Self::Stale,
            SnapshotHealth::Unavailable => Self::Unavailable,
        }
    }
}

#[derive(Clone, Copy, Debug, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub(crate) enum SnapshotFailureDto {
    Load,
    Validation,
    Target,
}

impl From<SnapshotFailure> for SnapshotFailureDto {
    fn from(failure: SnapshotFailure) -> Self {
        match failure {
            SnapshotFailure::Load => Self::Load,
            SnapshotFailure::Validation => Self::Validation,
            SnapshotFailure::Target => Self::Target,
        }
    }
}

#[derive(Debug, Serialize, ToSchema)]
pub(crate) struct AssetSnapshotResponse {
    health: SnapshotHealthDto,
    version: Option<u64>,
    refreshed_at: Option<String>,
    max_staleness_seconds: u64,
    last_failure: Option<SnapshotFailureDto>,
}

impl From<SnapshotStatusView> for AssetSnapshotResponse {
    fn from(status: SnapshotStatusView) -> Self {
        Self {
            health: status.health.into(),
            version: status.version,
            refreshed_at: status.refreshed_at.map(format_timestamp),
            max_staleness_seconds: status.max_staleness_seconds,
            last_failure: status.last_failure.map(Into::into),
        }
    }
}
