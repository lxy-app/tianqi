use std::collections::BTreeSet;

use serde::{Deserialize, Deserializer, Serialize, de};
use utoipa::{
    IntoParams, PartialSchema, ToSchema,
    openapi::{
        KnownFormat, ObjectBuilder, OneOfBuilder, RefOr, Schema, SchemaFormat,
        schema::{SchemaType, Type},
    },
};
use uuid::Uuid;

use super::super::dto::{PricingDto, format_timestamp};
use crate::{
    application::asset::{
        AssetApplicationError, AssetListQuery, AssetMutation, AssetPage, AssetStatusFilter,
        AssetSummary, ChannelCredentialMutation, ChannelCredentialStatus, ChannelDiscoveryResult,
        DiscoveredModel, RouteScopeUpdate, SnapshotFailure, SnapshotHealth, SnapshotStatusView,
    },
    domain::{
        asset::{
            Asset, AssetDefinition, AssetError, AssetKind, ChannelDefinition,
            ChannelModelDefinition, InputModality, ModelDefinition, ProviderBaseUrl,
            ProviderDefinition, ProviderModelDefinition, ProviderProtocol, ProviderReasoning,
            ReasoningLevel, ReasoningLevelKey, RouteCandidate, RouteDefinition,
        },
        pricing::ModelPricing,
    },
};

#[derive(Clone, Copy, Debug, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub(crate) enum AssetKindDto {
    Model,
    Provider,
    Channel,
    Route,
}

impl From<AssetKind> for AssetKindDto {
    fn from(kind: AssetKind) -> Self {
        match kind {
            AssetKind::Model => Self::Model,
            AssetKind::Provider => Self::Provider,
            AssetKind::Channel => Self::Channel,
            AssetKind::Route => Self::Route,
        }
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub(crate) enum AssetStatusDto {
    Enabled,
    Disabled,
}

impl From<AssetStatusDto> for AssetStatusFilter {
    fn from(status: AssetStatusDto) -> Self {
        match status {
            AssetStatusDto::Enabled => Self::Enabled,
            AssetStatusDto::Disabled => Self::Disabled,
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

#[derive(Debug, Deserialize)]
#[serde(untagged)]
enum TokenCountInput {
    Integer(u32),
    HumanReadable(String),
}

impl PartialSchema for TokenCountInput {
    fn schema() -> RefOr<Schema> {
        OneOfBuilder::new()
            .description(Some(
                "Positive token count as an integer or a string with a binary K/M suffix, such as 128K or 1M",
            ))
            .item(
                ObjectBuilder::new()
                    .schema_type(SchemaType::Type(Type::Integer))
                    .format(Some(SchemaFormat::KnownFormat(KnownFormat::Int32)))
                    .minimum(Some(1)),
            )
            .item(
                ObjectBuilder::new()
                    .schema_type(SchemaType::Type(Type::String))
                    .pattern(Some("^\\s*[0-9]+[kKmM]?\\s*$")),
            )
            .into()
    }
}

impl ToSchema for TokenCountInput {}

fn deserialize_token_count<'de, D>(deserializer: D) -> Result<u32, D::Error>
where
    D: Deserializer<'de>,
{
    match TokenCountInput::deserialize(deserializer)? {
        TokenCountInput::Integer(value) => Ok(value),
        TokenCountInput::HumanReadable(value) => {
            parse_token_count(&value).map_err(de::Error::custom)
        }
    }
}

fn parse_token_count(value: &str) -> Result<u32, &'static str> {
    const INVALID: &str = "expected a token count integer or a string such as \"128K\" or \"1M\"";
    const OVERFLOW: &str = "token count exceeds the maximum supported value of 4294967295";

    let value = value.trim();
    let (digits, multiplier) = match value.as_bytes().last() {
        Some(b'k' | b'K') => (&value[..value.len() - 1], 1024_u64),
        Some(b'm' | b'M') => (&value[..value.len() - 1], 1024_u64 * 1024),
        _ => (value, 1),
    };
    if digits.is_empty() || !digits.bytes().all(|byte| byte.is_ascii_digit()) {
        return Err(INVALID);
    }
    let base = digits.parse::<u64>().map_err(|_| OVERFLOW)?;
    let tokens = base.checked_mul(multiplier).ok_or(OVERFLOW)?;
    u32::try_from(tokens).map_err(|_| OVERFLOW)
}

#[cfg(test)]
mod token_count_tests {
    use super::parse_token_count;

    #[test]
    fn parses_plain_and_binary_suffixed_counts_without_overflow() {
        for (input, expected) in [
            ("131072", 131_072),
            ("128K", 131_072),
            (" 128k ", 131_072),
            ("1M", 1_048_576),
            (" 1m ", 1_048_576),
            ("4294967295", u32::MAX),
            ("4095M", 4_293_918_720),
        ] {
            assert_eq!(parse_token_count(input), Ok(expected), "input: {input}");
        }
    }

    #[test]
    fn rejects_malformed_and_out_of_range_counts() {
        for input in [
            "",
            "K",
            "1.5M",
            "1 M",
            "1G",
            "-1K",
            "+1K",
            "1_000",
            "１２８K",
            "4294967296",
            "4194304K",
            "4096M",
            "999999999999999999999999M",
        ] {
            assert!(parse_token_count(input).is_err(), "input: {input}");
        }
    }
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct CreateModelRequest {
    name: String,
    #[serde(default)]
    tenant_id: Option<Uuid>,
    display_name: Option<String>,
    #[serde(deserialize_with = "deserialize_token_count")]
    #[schema(value_type = TokenCountInput, minimum = 1)]
    max_context_tokens: u32,
    #[schema(minimum = 1, maximum = 4194304)]
    max_request_bytes: u32,
    pricing: PricingDto,
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct UpdateModelRequest {
    name: String,
    display_name: Option<String>,
    #[serde(deserialize_with = "deserialize_token_count")]
    #[schema(value_type = TokenCountInput, minimum = 1)]
    max_context_tokens: u32,
    #[schema(minimum = 1, maximum = 4194304)]
    max_request_bytes: u32,
    pricing: PricingDto,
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
    #[serde(deserialize_with = "deserialize_token_count")]
    #[schema(value_type = TokenCountInput, minimum = 1)]
    max_context_tokens: u32,
    #[serde(deserialize_with = "deserialize_token_count")]
    #[schema(value_type = TokenCountInput, minimum = 1)]
    max_output_tokens: u32,
    input_modalities: Vec<InputModalityDto>,
    reasoning: Option<ProviderModelReasoningRequest>,
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct CreateProviderRequest {
    name: String,
    #[serde(default)]
    tenant_id: Option<Uuid>,
    display_name: Option<String>,
    protocol: ProviderProtocolDto,
    base_url: String,
    #[serde(default)]
    models: Vec<ProviderModelRequest>,
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct UpdateProviderRequest {
    display_name: Option<String>,
    protocol: ProviderProtocolDto,
    base_url: String,
    models: Vec<ProviderModelRequest>,
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct ChannelModelRequest {
    #[schema(value_type = Option<Uuid>)]
    channel_model_id: Option<Uuid>,
    #[schema(value_type = Uuid)]
    provider_model_id: Uuid,
    upstream_model: String,
    #[serde(default)]
    disabled: bool,
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct CreateChannelRequest {
    name: String,
    #[serde(default)]
    tenant_id: Option<Uuid>,
    provider_id: Uuid,
    account_label: Option<String>,
    plan_label: Option<String>,
    #[serde(default)]
    models: Vec<ChannelModelRequest>,
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct UpdateChannelRequest {
    provider_id: Uuid,
    account_label: Option<String>,
    plan_label: Option<String>,
    models: Vec<ChannelModelRequest>,
    #[serde(default)]
    provider_model_additions: Vec<ProviderModelRequest>,
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct RouteCandidateRequest {
    channel_id: Uuid,
    channel_model_id: Option<Uuid>,
    #[schema(minimum = 1)]
    weight: u32,
}

impl From<RouteCandidateRequest> for RouteCandidate {
    fn from(candidate: RouteCandidateRequest) -> Self {
        Self {
            channel_id: candidate.channel_id,
            channel_model_id: candidate.channel_model_id,
            weight: candidate.weight,
        }
    }
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct CreateRouteRequest {
    name: String,
    #[serde(default)]
    tenant_id: Option<Uuid>,
    model_id: Uuid,
    group_id: Option<Uuid>,
    #[schema(minimum = 1, maximum = 10000)]
    priority: Option<u32>,
    candidates: Vec<RouteCandidateRequest>,
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct UpdateRouteRequest {
    model_id: Uuid,
    #[schema(value_type = Option<Uuid>)]
    #[serde(default, deserialize_with = "deserialize_route_group_scope")]
    group_id: Option<Option<Uuid>>,
    #[schema(minimum = 1, maximum = 10000)]
    priority: Option<u32>,
    candidates: Vec<RouteCandidateRequest>,
}

fn deserialize_route_group_scope<'de, D>(deserializer: D) -> Result<Option<Option<Uuid>>, D::Error>
where
    D: Deserializer<'de>,
{
    Ok(Some(Option::<Uuid>::deserialize(deserializer)?))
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
    channel_id: Uuid,
    protocol: ProviderProtocolDto,
    items: Vec<ModelDiscoveryItemResponse>,
    truncated: bool,
    fetched_at: String,
}

impl From<ChannelDiscoveryResult> for ModelDiscoveryResponse {
    fn from(result: ChannelDiscoveryResult) -> Self {
        Self {
            channel_id: result.channel_id,
            protocol: result.protocol.into(),
            items: result.items.into_iter().map(Into::into).collect(),
            truncated: result.truncated,
            fetched_at: format_timestamp(result.fetched_at),
        }
    }
}

pub(crate) trait CreateAssetRequest {
    fn into_create(self) -> Result<(String, AssetDefinition, Option<Uuid>), AssetApplicationError>;
}

pub(crate) trait UpdateAssetRequest {
    /// The optional new asset name and the replacement definition.
    fn into_update(self) -> Result<(Option<String>, AssetDefinition), AssetApplicationError>;
}

impl CreateAssetRequest for CreateModelRequest {
    fn into_create(self) -> Result<(String, AssetDefinition, Option<Uuid>), AssetApplicationError> {
        Ok((
            self.name,
            AssetDefinition::Model(model_definition(
                self.display_name,
                self.max_context_tokens,
                self.max_request_bytes,
                self.pricing,
            )?),
            self.tenant_id,
        ))
    }
}

impl UpdateAssetRequest for UpdateModelRequest {
    fn into_update(self) -> Result<(Option<String>, AssetDefinition), AssetApplicationError> {
        Ok((
            Some(self.name),
            AssetDefinition::Model(model_definition(
                self.display_name,
                self.max_context_tokens,
                self.max_request_bytes,
                self.pricing,
            )?),
        ))
    }
}

impl CreateAssetRequest for CreateProviderRequest {
    fn into_create(self) -> Result<(String, AssetDefinition, Option<Uuid>), AssetApplicationError> {
        Ok((
            self.name,
            AssetDefinition::Provider(provider_definition(
                self.display_name,
                self.protocol,
                self.base_url,
                self.models,
            )?),
            self.tenant_id,
        ))
    }
}

impl UpdateAssetRequest for UpdateProviderRequest {
    fn into_update(self) -> Result<(Option<String>, AssetDefinition), AssetApplicationError> {
        Ok((
            None,
            AssetDefinition::Provider(provider_definition(
                self.display_name,
                self.protocol,
                self.base_url,
                self.models,
            )?),
        ))
    }
}

impl CreateAssetRequest for CreateChannelRequest {
    fn into_create(self) -> Result<(String, AssetDefinition, Option<Uuid>), AssetApplicationError> {
        Ok((
            self.name,
            AssetDefinition::Channel(channel_definition(
                self.provider_id,
                self.account_label,
                self.plan_label,
                self.models,
            )?),
            self.tenant_id,
        ))
    }
}

impl UpdateChannelRequest {
    pub(crate) fn into_update(
        self,
    ) -> Result<(AssetDefinition, Vec<ProviderModelDefinition>), AssetApplicationError> {
        let provider_model_additions = self
            .provider_model_additions
            .into_iter()
            .enumerate()
            .map(|(index, model)| provider_model_definition(model, index))
            .collect::<Result<Vec<_>, _>>()?;
        Ok((
            AssetDefinition::Channel(channel_definition(
                self.provider_id,
                self.account_label,
                self.plan_label,
                self.models,
            )?),
            provider_model_additions,
        ))
    }
}

impl CreateAssetRequest for CreateRouteRequest {
    fn into_create(self) -> Result<(String, AssetDefinition, Option<Uuid>), AssetApplicationError> {
        Ok((
            self.name,
            AssetDefinition::Route(route_definition(
                self.model_id,
                self.group_id,
                self.priority,
                self.candidates,
            )),
            self.tenant_id,
        ))
    }
}

impl UpdateRouteRequest {
    pub(crate) fn into_route_update(self) -> (AssetDefinition, RouteScopeUpdate) {
        let scope = match self.group_id {
            None => RouteScopeUpdate::Unspecified {
                priority: self.priority,
            },
            Some(group_id) => RouteScopeUpdate::Explicit {
                group_id,
                priority: self.priority,
            },
        };
        (
            AssetDefinition::Route(route_definition(self.model_id, None, None, self.candidates)),
            scope,
        )
    }
}

fn model_definition(
    display_name: Option<String>,
    max_context_tokens: u32,
    max_request_bytes: u32,
    pricing: PricingDto,
) -> Result<ModelDefinition, AssetApplicationError> {
    let pricing: ModelPricing = pricing.into();
    pricing
        .validate()
        .map_err(|_| AssetApplicationError::InvalidDefinition(AssetError::InvalidModelPricing))?;
    Ok(ModelDefinition {
        display_name: normalized_optional_text(display_name),
        max_context_tokens,
        max_request_bytes,
        pricing,
    })
}

fn normalized_optional_text(value: Option<String>) -> Option<String> {
    value
        .map(|value| value.trim().to_owned())
        .filter(|value| !value.is_empty())
}

fn provider_definition(
    display_name: Option<String>,
    protocol: ProviderProtocolDto,
    base_url: String,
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
        display_name: normalized_optional_text(display_name),
        protocol: protocol.into(),
        base_url,
        models,
    })
}

fn channel_definition(
    provider_id: Uuid,
    account_label: Option<String>,
    plan_label: Option<String>,
    models: Vec<ChannelModelRequest>,
) -> Result<ChannelDefinition, AssetApplicationError> {
    let models = models
        .into_iter()
        .enumerate()
        .map(|(index, model)| channel_model_definition(model, index))
        .collect::<Result<Vec<_>, _>>()?;
    Ok(ChannelDefinition {
        provider_id,
        account_label: normalized_optional_text(account_label),
        plan_label: normalized_optional_text(plan_label),
        models,
    })
}

fn channel_model_definition(
    model: ChannelModelRequest,
    index: usize,
) -> Result<ChannelModelDefinition, AssetApplicationError> {
    Ok(ChannelModelDefinition {
        channel_model_id: model.channel_model_id.unwrap_or_default(),
        provider_model_id: model.provider_model_id,
        upstream_model: model.upstream_model.trim().to_owned(),
        disabled: model.disabled,
        position: u32::try_from(index).map_err(|_| AssetApplicationError::InvalidQuery)?,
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

fn route_definition(
    model_id: Uuid,
    group_id: Option<Uuid>,
    priority: Option<u32>,
    candidates: Vec<RouteCandidateRequest>,
) -> RouteDefinition {
    RouteDefinition {
        model_id,
        group_id,
        priority,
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
    #[param(required = false)]
    model_id: Option<Uuid>,
    #[param(required = false)]
    group_id: Option<Uuid>,
    #[param(required = false)]
    tenant_id: Option<Uuid>,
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
            model_id: params.model_id,
            group_id: params.group_id,
            tenant_id: params.tenant_id,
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
    display_name: Option<String>,
    max_context_tokens: u32,
    max_request_bytes: u32,
    pricing: PricingDto,
}

impl From<ModelDefinition> for ModelDefinitionResponse {
    fn from(definition: ModelDefinition) -> Self {
        Self {
            display_name: definition.display_name,
            max_context_tokens: definition.max_context_tokens,
            max_request_bytes: definition.max_request_bytes,
            pricing: definition.pricing.into(),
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
    display_name: Option<String>,
    protocol: ProviderProtocolDto,
    base_url: String,
    models: Vec<ProviderModelResponse>,
}

impl From<ProviderDefinition> for ProviderDefinitionResponse {
    fn from(definition: ProviderDefinition) -> Self {
        Self {
            display_name: definition.display_name,
            protocol: definition.protocol.into(),
            base_url: definition.base_url.as_str().to_owned(),
            models: definition.models.into_iter().map(Into::into).collect(),
        }
    }
}

#[derive(Debug, Serialize, ToSchema)]
pub(crate) struct ChannelModelResponse {
    channel_model_id: Uuid,
    provider_model_id: Uuid,
    upstream_model: String,
    disabled: bool,
    position: u32,
}

impl From<ChannelModelDefinition> for ChannelModelResponse {
    fn from(model: ChannelModelDefinition) -> Self {
        Self {
            channel_model_id: model.channel_model_id,
            provider_model_id: model.provider_model_id,
            upstream_model: model.upstream_model,
            disabled: model.disabled,
            position: model.position,
        }
    }
}

#[derive(Debug, Serialize, ToSchema)]
pub(crate) struct ChannelDefinitionResponse {
    provider_id: Uuid,
    account_label: Option<String>,
    plan_label: Option<String>,
    models: Vec<ChannelModelResponse>,
}

impl From<ChannelDefinition> for ChannelDefinitionResponse {
    fn from(definition: ChannelDefinition) -> Self {
        Self {
            provider_id: definition.provider_id,
            account_label: definition.account_label,
            plan_label: definition.plan_label,
            models: definition.models.into_iter().map(Into::into).collect(),
        }
    }
}

#[derive(Debug, Serialize, ToSchema)]
pub(crate) struct RouteCandidateResponse {
    channel_id: Uuid,
    channel_model_id: Option<Uuid>,
    #[schema(minimum = 1)]
    weight: u32,
}

impl From<RouteCandidate> for RouteCandidateResponse {
    fn from(candidate: RouteCandidate) -> Self {
        Self {
            channel_id: candidate.channel_id,
            channel_model_id: candidate.channel_model_id,
            weight: candidate.weight,
        }
    }
}

#[derive(Debug, Serialize, ToSchema)]
pub(crate) struct RouteDefinitionResponse {
    model_id: Uuid,
    group_id: Option<Uuid>,
    #[schema(minimum = 1, maximum = 10000)]
    priority: Option<u32>,
    candidates: Vec<RouteCandidateResponse>,
}

impl From<RouteDefinition> for RouteDefinitionResponse {
    fn from(definition: RouteDefinition) -> Self {
        Self {
            model_id: definition.model_id,
            group_id: definition.group_id,
            priority: definition.priority,
            candidates: definition.candidates.into_iter().map(Into::into).collect(),
        }
    }
}

#[derive(Debug, Serialize, ToSchema)]
#[serde(untagged)]
pub(crate) enum AssetDefinitionResponse {
    Model(ModelDefinitionResponse),
    Provider(ProviderDefinitionResponse),
    Channel(ChannelDefinitionResponse),
    Route(RouteDefinitionResponse),
}

impl From<AssetDefinition> for AssetDefinitionResponse {
    fn from(definition: AssetDefinition) -> Self {
        match definition {
            AssetDefinition::Model(definition) => Self::Model(definition.into()),
            AssetDefinition::Provider(definition) => Self::Provider(definition.into()),
            AssetDefinition::Channel(definition) => Self::Channel(definition.into()),
            AssetDefinition::Route(definition) => Self::Route(definition.into()),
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
    definition: AssetDefinitionResponse,
    route_group_name: Option<String>,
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
            definition: asset.definition.into(),
            route_group_name: None,
            created_at: format_timestamp(asset.created_at),
            updated_at: format_timestamp(asset.updated_at),
        }
    }
}

impl AssetResponse {
    pub(crate) fn with_route_group_name(mut self, route_group_name: Option<String>) -> Self {
        self.route_group_name = route_group_name;
        self
    }
}

#[derive(Debug, Serialize, ToSchema)]
pub(crate) struct ChannelCredentialStatusResponse {
    id: Uuid,
    channel_id: Uuid,
    label: String,
    disabled_at: Option<String>,
    origin: String,
    created_at: String,
    updated_at: String,
}

impl From<ChannelCredentialStatus> for ChannelCredentialStatusResponse {
    fn from(status: ChannelCredentialStatus) -> Self {
        Self {
            id: status.id,
            channel_id: status.channel_id,
            label: status.label,
            disabled_at: status.disabled_at.map(format_timestamp),
            origin: status.origin,
            created_at: format_timestamp(status.created_at),
            updated_at: format_timestamp(status.updated_at),
        }
    }
}

#[derive(Debug, Serialize, ToSchema)]
pub(crate) struct ChannelCredentialListResponse {
    items: Vec<ChannelCredentialStatusResponse>,
}

impl From<Vec<ChannelCredentialStatus>> for ChannelCredentialListResponse {
    fn from(items: Vec<ChannelCredentialStatus>) -> Self {
        Self {
            items: items.into_iter().map(Into::into).collect(),
        }
    }
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct CreateChannelCredentialRequest {
    label: String,
    api_key: String,
}

impl CreateChannelCredentialRequest {
    pub(crate) fn into_parts(self) -> (String, String) {
        (self.label, self.api_key)
    }
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct RotateChannelCredentialRequest {
    api_key: String,
}

impl RotateChannelCredentialRequest {
    pub(crate) fn into_api_key(self) -> String {
        self.api_key
    }
}

#[derive(Debug, Serialize, ToSchema)]
pub(crate) struct ChannelCredentialMutationResponse {
    credential: ChannelCredentialStatusResponse,
    changed: bool,
}

impl From<ChannelCredentialMutation> for ChannelCredentialMutationResponse {
    fn from(mutation: ChannelCredentialMutation) -> Self {
        Self {
            credential: mutation.credential.into(),
            changed: mutation.changed,
        }
    }
}

#[derive(Debug, Serialize, ToSchema)]
pub(crate) struct AssetSummaryResponse {
    id: Uuid,
    tenant: String,
    kind: AssetKindDto,
    name: String,
    display_name: Option<String>,
    model_id: Option<Uuid>,
    group_id: Option<Uuid>,
    route_group_name: Option<String>,
    #[schema(minimum = 1, maximum = 10000)]
    route_priority: Option<u32>,
    disabled_at: Option<String>,
    status: AssetStatusDto,
    created_at: String,
    updated_at: String,
}

impl From<AssetSummary> for AssetSummaryResponse {
    fn from(summary: AssetSummary) -> Self {
        let status = if summary.disabled_at.is_some() {
            AssetStatusDto::Disabled
        } else {
            AssetStatusDto::Enabled
        };
        Self {
            id: summary.id,
            tenant: summary.tenant,
            kind: summary.kind.into(),
            name: summary.name,
            display_name: summary.display_name,
            model_id: summary.model_id,
            group_id: summary.group_id,
            route_group_name: summary.route_group_name,
            route_priority: summary.route_priority,
            disabled_at: summary.disabled_at.map(format_timestamp),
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
    changed: bool,
}

impl From<AssetMutation> for AssetMutationResponse {
    fn from(mutation: AssetMutation) -> Self {
        Self {
            asset: mutation.asset.into(),
            changed: mutation.changed,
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
    revision: Option<u64>,
    refreshed_at: Option<String>,
    max_staleness_seconds: u64,
    last_failure: Option<SnapshotFailureDto>,
}

impl From<SnapshotStatusView> for AssetSnapshotResponse {
    fn from(status: SnapshotStatusView) -> Self {
        Self {
            health: status.health.into(),
            revision: status.revision,
            refreshed_at: status.refreshed_at.map(format_timestamp),
            max_staleness_seconds: status.max_staleness_seconds,
            last_failure: status.last_failure.map(Into::into),
        }
    }
}
