use serde::{Deserialize, Serialize};
use serde_json::Value;
use utoipa::{IntoParams, ToSchema};
use uuid::Uuid;

use super::super::dto::format_timestamp;
use crate::{
    application::mcp::{
        McpPolicyReleaseView, McpRestApiView, McpRestOperationView, McpServiceVersionView,
        McpServiceView, McpToolExposureView, McpToolVersionView, McpToolView,
    },
    domain::{
        mcp::{McpHttpMethod, McpRiskLevel, McpToolEffect},
        policy::{McpAction, McpPolicyEffect, McpPolicyRule},
    },
};

#[derive(Clone, Copy, Debug, Deserialize, Serialize, ToSchema)]
pub(crate) enum HttpMethodDto {
    #[serde(rename = "GET")]
    Get,
}

impl HttpMethodDto {
    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            Self::Get => "GET",
        }
    }
}

impl From<McpHttpMethod> for HttpMethodDto {
    fn from(method: McpHttpMethod) -> Self {
        match method {
            McpHttpMethod::Get => Self::Get,
        }
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub(crate) enum ToolEffectDto {
    Read,
    Write,
}

impl ToolEffectDto {
    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            Self::Read => "read",
            Self::Write => "write",
        }
    }
}

impl From<McpToolEffect> for ToolEffectDto {
    fn from(effect: McpToolEffect) -> Self {
        match effect {
            McpToolEffect::Read => Self::Read,
            McpToolEffect::Write => Self::Write,
        }
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub(crate) enum RiskLevelDto {
    Low,
    Medium,
    High,
}

impl RiskLevelDto {
    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            Self::Low => "low",
            Self::Medium => "medium",
            Self::High => "high",
        }
    }
}

impl From<McpRiskLevel> for RiskLevelDto {
    fn from(risk: McpRiskLevel) -> Self {
        match risk {
            McpRiskLevel::Low => Self::Low,
            McpRiskLevel::Medium => Self::Medium,
            McpRiskLevel::High => Self::High,
        }
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, ToSchema)]
pub(crate) enum PolicyActionDto {
    #[serde(rename = "service.use")]
    ServiceUse,
    #[serde(rename = "tool.discover")]
    ToolDiscover,
    #[serde(rename = "tool.invoke")]
    ToolInvoke,
}

impl From<McpAction> for PolicyActionDto {
    fn from(action: McpAction) -> Self {
        match action {
            McpAction::ServiceUse => Self::ServiceUse,
            McpAction::ToolDiscover => Self::ToolDiscover,
            McpAction::ToolInvoke => Self::ToolInvoke,
        }
    }
}

impl From<PolicyActionDto> for McpAction {
    fn from(action: PolicyActionDto) -> Self {
        match action {
            PolicyActionDto::ServiceUse => Self::ServiceUse,
            PolicyActionDto::ToolDiscover => Self::ToolDiscover,
            PolicyActionDto::ToolInvoke => Self::ToolInvoke,
        }
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub(crate) enum PolicyEffectDto {
    Allow,
    Deny,
}

impl From<McpPolicyEffect> for PolicyEffectDto {
    fn from(effect: McpPolicyEffect) -> Self {
        match effect {
            McpPolicyEffect::Allow => Self::Allow,
            McpPolicyEffect::Deny => Self::Deny,
        }
    }
}

impl From<PolicyEffectDto> for McpPolicyEffect {
    fn from(effect: PolicyEffectDto) -> Self {
        match effect {
            PolicyEffectDto::Allow => Self::Allow,
            PolicyEffectDto::Deny => Self::Deny,
        }
    }
}

#[derive(Clone, Debug, Serialize, ToSchema)]
pub(crate) struct RestOperationResponse {
    pub(crate) id: Uuid,
    pub(crate) rest_api_id: Uuid,
    pub(crate) name: String,
    pub(crate) method: HttpMethodDto,
    pub(crate) path_template: String,
    pub(crate) query_parameters: Vec<String>,
    pub(crate) disabled: bool,
    pub(crate) created_at: String,
}

impl From<McpRestOperationView> for RestOperationResponse {
    fn from(operation: McpRestOperationView) -> Self {
        Self {
            id: operation.id,
            rest_api_id: operation.rest_api_id,
            name: operation.name,
            method: operation.method.into(),
            path_template: operation.path_template.as_str().to_owned(),
            query_parameters: operation.query_parameters,
            disabled: operation.disabled,
            created_at: format_timestamp(operation.created_at),
        }
    }
}

#[derive(Clone, Debug, Serialize, ToSchema)]
pub(crate) struct RestApiResponse {
    pub(crate) id: Uuid,
    pub(crate) name: String,
    pub(crate) base_url: String,
    pub(crate) disabled: bool,
    pub(crate) created_at: String,
    pub(crate) updated_at: String,
    pub(crate) operations: Vec<RestOperationResponse>,
}

impl From<McpRestApiView> for RestApiResponse {
    fn from(api: McpRestApiView) -> Self {
        Self {
            id: api.id,
            name: api.name,
            base_url: api.base_url.as_str().to_owned(),
            disabled: api.disabled,
            created_at: format_timestamp(api.created_at),
            updated_at: format_timestamp(api.updated_at),
            operations: api.operations.into_iter().map(Into::into).collect(),
        }
    }
}

#[derive(Clone, Debug, Serialize, ToSchema)]
pub(crate) struct RestApiListResponse {
    pub(crate) items: Vec<RestApiResponse>,
}

impl From<Vec<McpRestApiView>> for RestApiListResponse {
    fn from(apis: Vec<McpRestApiView>) -> Self {
        Self {
            items: apis.into_iter().map(Into::into).collect(),
        }
    }
}

#[derive(Clone, Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct CreateRestApiRequest {
    pub(crate) name: String,
    pub(crate) base_url: String,
    #[serde(default)]
    pub(crate) tenant_id: Option<Uuid>,
}

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub(crate) struct TenantQueryParams {
    #[param(required = false)]
    pub(crate) tenant_id: Option<Uuid>,
}

#[derive(Clone, Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct CreateOperationRequest {
    pub(crate) name: String,
    pub(crate) method: HttpMethodDto,
    pub(crate) path_template: String,
    #[serde(default)]
    pub(crate) query_parameters: Vec<String>,
}

#[derive(Clone, Debug, Serialize, ToSchema)]
pub(crate) struct ToolVersionResponse {
    pub(crate) id: Uuid,
    pub(crate) tool_id: Uuid,
    pub(crate) version: u32,
    pub(crate) description: Option<String>,
    pub(crate) input_schema: Value,
    pub(crate) effect: ToolEffectDto,
    pub(crate) risk_level: RiskLevelDto,
    pub(crate) rest_operation_id: Uuid,
    pub(crate) timeout_seconds: u32,
    pub(crate) created_at: String,
    pub(crate) published_at: Option<String>,
}

impl From<McpToolVersionView> for ToolVersionResponse {
    fn from(version: McpToolVersionView) -> Self {
        Self {
            id: version.id,
            tool_id: version.tool_id,
            version: version.version,
            description: version.description,
            input_schema: version.input_schema.raw().clone(),
            effect: version.effect.into(),
            risk_level: version.risk_level.into(),
            rest_operation_id: version.rest_operation_id,
            timeout_seconds: version.timeout_seconds,
            created_at: format_timestamp(version.created_at),
            published_at: version.published_at.map(format_timestamp),
        }
    }
}

#[derive(Clone, Debug, Serialize, ToSchema)]
pub(crate) struct ToolResponse {
    pub(crate) id: Uuid,
    pub(crate) name: String,
    pub(crate) disabled: bool,
    pub(crate) created_at: String,
    pub(crate) updated_at: String,
    pub(crate) versions: Vec<ToolVersionResponse>,
}

impl From<McpToolView> for ToolResponse {
    fn from(tool: McpToolView) -> Self {
        Self {
            id: tool.id,
            name: tool.name,
            disabled: tool.disabled,
            created_at: format_timestamp(tool.created_at),
            updated_at: format_timestamp(tool.updated_at),
            versions: tool.versions.into_iter().map(Into::into).collect(),
        }
    }
}

#[derive(Clone, Debug, Serialize, ToSchema)]
pub(crate) struct ToolListResponse {
    pub(crate) items: Vec<ToolResponse>,
}

impl From<Vec<McpToolView>> for ToolListResponse {
    fn from(tools: Vec<McpToolView>) -> Self {
        Self {
            items: tools.into_iter().map(Into::into).collect(),
        }
    }
}

#[derive(Clone, Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct CreateToolRequest {
    pub(crate) name: String,
    #[serde(default)]
    pub(crate) tenant_id: Option<Uuid>,
}

#[derive(Clone, Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct CreateToolVersionRequest {
    pub(crate) description: Option<String>,
    pub(crate) input_schema: Value,
    pub(crate) effect: ToolEffectDto,
    pub(crate) risk_level: RiskLevelDto,
    pub(crate) rest_operation_id: Uuid,
    pub(crate) timeout_seconds: u32,
}

#[derive(Clone, Debug, Serialize, ToSchema)]
pub(crate) struct ToolExposureResponse {
    pub(crate) tool_id: Uuid,
    pub(crate) tool_version_id: Uuid,
    pub(crate) public_name: String,
    pub(crate) position: u32,
}

impl From<McpToolExposureView> for ToolExposureResponse {
    fn from(exposure: McpToolExposureView) -> Self {
        Self {
            tool_id: exposure.tool_id,
            tool_version_id: exposure.tool_version_id,
            public_name: exposure.public_name,
            position: exposure.position,
        }
    }
}

#[derive(Clone, Debug, Serialize, ToSchema)]
pub(crate) struct ServiceVersionResponse {
    pub(crate) id: Uuid,
    pub(crate) service_id: Uuid,
    pub(crate) version: u32,
    pub(crate) created_at: String,
    pub(crate) published_at: Option<String>,
    pub(crate) retired_at: Option<String>,
    pub(crate) tools: Vec<ToolExposureResponse>,
}

impl From<McpServiceVersionView> for ServiceVersionResponse {
    fn from(version: McpServiceVersionView) -> Self {
        Self {
            id: version.id,
            service_id: version.service_id,
            version: version.version,
            created_at: format_timestamp(version.created_at),
            published_at: version.published_at.map(format_timestamp),
            retired_at: version.retired_at.map(format_timestamp),
            tools: version.exposures.into_iter().map(Into::into).collect(),
        }
    }
}

#[derive(Clone, Debug, Serialize, ToSchema)]
pub(crate) struct ServiceResponse {
    pub(crate) id: Uuid,
    pub(crate) name: String,
    pub(crate) disabled: bool,
    pub(crate) current_release_id: Option<Uuid>,
    pub(crate) created_at: String,
    pub(crate) updated_at: String,
    pub(crate) versions: Vec<ServiceVersionResponse>,
}

impl From<McpServiceView> for ServiceResponse {
    fn from(service: McpServiceView) -> Self {
        Self {
            id: service.id,
            name: service.name,
            disabled: service.disabled,
            current_release_id: service.current_release_id,
            created_at: format_timestamp(service.created_at),
            updated_at: format_timestamp(service.updated_at),
            versions: service.versions.into_iter().map(Into::into).collect(),
        }
    }
}

#[derive(Clone, Debug, Serialize, ToSchema)]
pub(crate) struct ServiceListResponse {
    pub(crate) items: Vec<ServiceResponse>,
}

impl From<Vec<McpServiceView>> for ServiceListResponse {
    fn from(services: Vec<McpServiceView>) -> Self {
        Self {
            items: services.into_iter().map(Into::into).collect(),
        }
    }
}

#[derive(Clone, Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct CreateServiceRequest {
    pub(crate) name: String,
    #[serde(default)]
    pub(crate) tenant_id: Option<Uuid>,
}

#[derive(Clone, Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct ToolExposureRequest {
    pub(crate) tool_version_id: Uuid,
    pub(crate) public_name: String,
}

#[derive(Clone, Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct CreateServiceVersionRequest {
    pub(crate) tools: Vec<ToolExposureRequest>,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct PolicyRuleDto {
    pub(crate) group_id: Uuid,
    pub(crate) service_id: Uuid,
    pub(crate) tool_version_id: Option<Uuid>,
    pub(crate) action: PolicyActionDto,
    pub(crate) effect: PolicyEffectDto,
}

impl From<PolicyRuleDto> for McpPolicyRule {
    fn from(rule: PolicyRuleDto) -> Self {
        Self {
            group_id: rule.group_id,
            service_id: rule.service_id,
            tool_version_id: rule.tool_version_id,
            action: rule.action.into(),
            effect: rule.effect.into(),
        }
    }
}

impl From<McpPolicyRule> for PolicyRuleDto {
    fn from(rule: McpPolicyRule) -> Self {
        Self {
            group_id: rule.group_id,
            service_id: rule.service_id,
            tool_version_id: rule.tool_version_id,
            action: rule.action.into(),
            effect: rule.effect.into(),
        }
    }
}

#[derive(Clone, Debug, Serialize, ToSchema)]
pub(crate) struct PolicyReleaseResponse {
    pub(crate) id: Uuid,
    pub(crate) version: u64,
    pub(crate) published_at: String,
    pub(crate) rules: Vec<PolicyRuleDto>,
}

impl From<McpPolicyReleaseView> for PolicyReleaseResponse {
    fn from(release: McpPolicyReleaseView) -> Self {
        Self {
            id: release.id,
            version: release.version,
            published_at: format_timestamp(release.published_at),
            rules: release.rules.into_iter().map(Into::into).collect(),
        }
    }
}

#[derive(Clone, Debug, Serialize, ToSchema)]
pub(crate) struct CurrentPolicyResponse {
    pub(crate) release: Option<PolicyReleaseResponse>,
}

#[derive(Clone, Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct PublishPolicyRequest {
    pub(crate) rules: Vec<PolicyRuleDto>,
}
