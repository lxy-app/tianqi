use std::collections::BTreeMap;

use serde_json::Value;
use time::OffsetDateTime;
use uuid::Uuid;

use crate::domain::{
    mcp::{
        McpHttpMethod, McpInputSchema, McpPathTemplate, McpRestBaseUrl, McpRestOperationDefinition,
        McpRiskLevel, McpToolEffect,
    },
    policy::McpPolicyRule,
};

#[derive(Clone, Debug)]
pub(crate) struct McpRestOperationView {
    pub(crate) id: Uuid,
    pub(crate) rest_api_id: Uuid,
    pub(crate) name: String,
    pub(crate) method: McpHttpMethod,
    pub(crate) path_template: McpPathTemplate,
    pub(crate) query_parameters: Vec<String>,
    pub(crate) disabled: bool,
    pub(crate) created_at: OffsetDateTime,
}

#[derive(Clone, Debug)]
pub(crate) struct McpRestApiView {
    pub(crate) id: Uuid,
    pub(crate) name: String,
    pub(crate) base_url: McpRestBaseUrl,
    pub(crate) disabled: bool,
    pub(crate) created_at: OffsetDateTime,
    pub(crate) updated_at: OffsetDateTime,
    pub(crate) operations: Vec<McpRestOperationView>,
}

#[derive(Clone, Debug)]
pub(crate) struct McpToolVersionView {
    pub(crate) id: Uuid,
    pub(crate) tool_id: Uuid,
    pub(crate) version: u32,
    pub(crate) description: Option<String>,
    pub(crate) input_schema: McpInputSchema,
    pub(crate) effect: McpToolEffect,
    pub(crate) risk_level: McpRiskLevel,
    pub(crate) rest_operation_id: Uuid,
    pub(crate) timeout_seconds: u32,
    pub(crate) created_at: OffsetDateTime,
    pub(crate) published_at: Option<OffsetDateTime>,
}

#[derive(Clone, Debug)]
pub(crate) struct McpToolView {
    pub(crate) id: Uuid,
    pub(crate) name: String,
    pub(crate) disabled: bool,
    pub(crate) created_at: OffsetDateTime,
    pub(crate) updated_at: OffsetDateTime,
    pub(crate) versions: Vec<McpToolVersionView>,
}

#[derive(Clone, Debug)]
pub(crate) struct McpToolExposureView {
    pub(crate) tool_id: Uuid,
    pub(crate) tool_version_id: Uuid,
    pub(crate) public_name: String,
    pub(crate) position: u32,
}

#[derive(Clone, Debug)]
pub(crate) struct McpServiceVersionView {
    pub(crate) id: Uuid,
    pub(crate) service_id: Uuid,
    pub(crate) version: u32,
    pub(crate) created_at: OffsetDateTime,
    pub(crate) published_at: Option<OffsetDateTime>,
    pub(crate) retired_at: Option<OffsetDateTime>,
    pub(crate) exposures: Vec<McpToolExposureView>,
}

#[derive(Clone, Debug)]
pub(crate) struct McpServiceView {
    pub(crate) id: Uuid,
    pub(crate) name: String,
    pub(crate) disabled: bool,
    pub(crate) current_release_id: Option<Uuid>,
    pub(crate) created_at: OffsetDateTime,
    pub(crate) updated_at: OffsetDateTime,
    pub(crate) versions: Vec<McpServiceVersionView>,
}

#[derive(Clone, Debug)]
pub(crate) struct McpPolicyReleaseView {
    pub(crate) id: Uuid,
    pub(crate) version: u64,
    pub(crate) published_at: OffsetDateTime,
    pub(crate) rules: Vec<McpPolicyRule>,
}

#[derive(Clone, Debug)]
pub(crate) struct McpToolExposureInput {
    pub(crate) tool_version_id: Uuid,
    pub(crate) public_name: String,
}

#[derive(Clone, Debug)]
pub(crate) struct McpToolVersionInput {
    pub(crate) description: Option<String>,
    pub(crate) input_schema: Value,
    pub(crate) effect: String,
    pub(crate) risk_level: String,
    pub(crate) rest_operation_id: Uuid,
    pub(crate) timeout_seconds: u32,
}

#[derive(Clone, Debug)]
pub(crate) struct McpOperationInput {
    pub(crate) name: String,
    pub(crate) method: String,
    pub(crate) path_template: String,
    pub(crate) query_parameters: Vec<String>,
}

#[derive(Clone, Debug)]
pub(crate) struct McpToolDescriptor {
    pub(crate) name: String,
    pub(crate) description: Option<String>,
    pub(crate) input_schema: Value,
    pub(crate) read_only: bool,
}

#[derive(Clone, Debug)]
pub(crate) struct McpInvocationResult {
    pub(crate) content: String,
    pub(crate) structured_content: Option<Value>,
    pub(crate) is_error: bool,
}

#[derive(Clone, Debug)]
pub(crate) struct BeginMcpExecution {
    pub(crate) request_id: String,
    pub(crate) user_id: Uuid,
    pub(crate) agent_id: Option<String>,
    pub(crate) auth_method: String,
    pub(crate) api_key_id: Option<Uuid>,
    pub(crate) service_id: Uuid,
    pub(crate) service_release_id: Uuid,
    pub(crate) tool_id: Uuid,
    pub(crate) tool_version_id: Uuid,
    pub(crate) policy_release_id: Option<Uuid>,
    pub(crate) tool_name: String,
    pub(crate) snapshot_revision: u64,
    pub(crate) created_at: OffsetDateTime,
}

#[derive(Clone, Debug)]
pub(crate) struct FinishMcpExecution {
    pub(crate) id: Uuid,
    pub(crate) status: crate::domain::execution::McpExecutionStatus,
    pub(crate) error_code: Option<&'static str>,
    pub(crate) upstream_started_at: Option<OffsetDateTime>,
    pub(crate) ended_at: OffsetDateTime,
    pub(crate) duration_ms: u64,
}

#[derive(Clone, Debug)]
pub(crate) struct McpRestRequest {
    pub(crate) base_url: McpRestBaseUrl,
    pub(crate) operation: McpRestOperationDefinition,
    pub(crate) arguments: BTreeMap<String, String>,
    pub(crate) timeout_seconds: u32,
}

#[derive(Clone, Debug)]
pub(crate) enum McpRestResponse {
    Json(Value),
    Text(String),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, thiserror::Error)]
pub(crate) enum McpRestError {
    #[error("the fixed REST target was rejected")]
    Rejected,
    #[error("the fixed REST request timed out")]
    Timeout,
    #[error("the fixed REST upstream is unavailable")]
    Unavailable,
    #[error("the fixed REST upstream returned HTTP {0}")]
    Status(u16),
    #[error("the fixed REST upstream returned an invalid response")]
    InvalidResponse,
    #[error("the fixed REST upstream response exceeded the size limit")]
    TooLarge,
}
