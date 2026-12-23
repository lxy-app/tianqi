use async_trait::async_trait;
use time::OffsetDateTime;
use uuid::Uuid;

use super::{
    BeginMcpExecution, FinishMcpExecution, McpError, McpPolicyReleaseView, McpRestApiView,
    McpRestError, McpRestOperationView, McpRestRequest, McpRestResponse, McpServiceVersionView,
    McpServiceView, McpToolExposureInput, McpToolVersionView, McpToolView,
};
use crate::domain::{
    mcp::{McpRestBaseUrl, McpRestOperationDefinition, McpToolVersionDefinition},
    policy::McpPolicyRule,
};

#[derive(Clone, Copy, Debug, Eq, PartialEq, thiserror::Error)]
pub(crate) enum McpTargetError {
    #[error("the REST target was rejected")]
    Rejected,
    #[error("the REST target could not be validated")]
    Unavailable,
}

#[async_trait]
pub(crate) trait McpTargetValidator: Send + Sync {
    async fn validate(&self, target: &McpRestBaseUrl) -> Result<(), McpTargetError>;
}

#[async_trait]
pub(crate) trait McpControlStore: Send + Sync {
    async fn list_rest_apis(
        &self,
        tenant_id: Option<Uuid>,
    ) -> Result<Vec<McpRestApiView>, McpError>;

    async fn create_rest_api(
        &self,
        actor_user_id: Uuid,
        request_id: String,
        name: String,
        base_url: McpRestBaseUrl,
        tenant_id: Option<Uuid>,
        now: OffsetDateTime,
    ) -> Result<McpRestApiView, McpError>;

    async fn disable_rest_api(
        &self,
        actor_user_id: Uuid,
        request_id: String,
        rest_api_id: Uuid,
        now: OffsetDateTime,
    ) -> Result<McpRestApiView, McpError>;

    async fn enable_rest_api(
        &self,
        actor_user_id: Uuid,
        request_id: String,
        rest_api_id: Uuid,
        now: OffsetDateTime,
    ) -> Result<McpRestApiView, McpError>;

    async fn create_operation(
        &self,
        actor_user_id: Uuid,
        request_id: String,
        rest_api_id: Uuid,
        definition: McpRestOperationDefinition,
        now: OffsetDateTime,
    ) -> Result<McpRestOperationView, McpError>;

    async fn list_tools(&self, tenant_id: Option<Uuid>) -> Result<Vec<McpToolView>, McpError>;

    async fn create_tool(
        &self,
        actor_user_id: Uuid,
        request_id: String,
        name: String,
        tenant_id: Option<Uuid>,
        now: OffsetDateTime,
    ) -> Result<McpToolView, McpError>;

    async fn create_tool_version(
        &self,
        actor_user_id: Uuid,
        request_id: String,
        tool_id: Uuid,
        definition: McpToolVersionDefinition,
        now: OffsetDateTime,
    ) -> Result<McpToolVersionView, McpError>;

    async fn publish_tool_version(
        &self,
        actor_user_id: Uuid,
        request_id: String,
        tool_id: Uuid,
        version: u32,
        now: OffsetDateTime,
    ) -> Result<McpToolView, McpError>;

    async fn disable_tool(
        &self,
        actor_user_id: Uuid,
        request_id: String,
        tool_id: Uuid,
        now: OffsetDateTime,
    ) -> Result<McpToolView, McpError>;

    async fn enable_tool(
        &self,
        actor_user_id: Uuid,
        request_id: String,
        tool_id: Uuid,
        now: OffsetDateTime,
    ) -> Result<McpToolView, McpError>;

    async fn list_services(&self, tenant_id: Option<Uuid>)
    -> Result<Vec<McpServiceView>, McpError>;

    async fn create_service(
        &self,
        actor_user_id: Uuid,
        request_id: String,
        name: String,
        tenant_id: Option<Uuid>,
        now: OffsetDateTime,
    ) -> Result<McpServiceView, McpError>;

    async fn create_service_version(
        &self,
        actor_user_id: Uuid,
        request_id: String,
        service_id: Uuid,
        exposures: Vec<McpToolExposureInput>,
        now: OffsetDateTime,
    ) -> Result<McpServiceVersionView, McpError>;

    async fn publish_service_version(
        &self,
        actor_user_id: Uuid,
        request_id: String,
        service_id: Uuid,
        version: u32,
        now: OffsetDateTime,
    ) -> Result<McpServiceView, McpError>;

    async fn disable_service(
        &self,
        actor_user_id: Uuid,
        request_id: String,
        service_id: Uuid,
        now: OffsetDateTime,
    ) -> Result<McpServiceView, McpError>;

    async fn enable_service(
        &self,
        actor_user_id: Uuid,
        request_id: String,
        service_id: Uuid,
        now: OffsetDateTime,
    ) -> Result<McpServiceView, McpError>;

    async fn current_policy(
        &self,
        tenant_id: Option<Uuid>,
    ) -> Result<Option<McpPolicyReleaseView>, McpError>;

    async fn publish_policy(
        &self,
        actor_user_id: Uuid,
        request_id: String,
        rules: Vec<McpPolicyRule>,
        tenant_id: Option<Uuid>,
        now: OffsetDateTime,
    ) -> Result<McpPolicyReleaseView, McpError>;
}

#[async_trait]
pub(crate) trait McpExecutionStore: Send + Sync {
    async fn begin_execution(&self, begin: BeginMcpExecution) -> Result<Uuid, McpError>;

    async fn finish_execution(&self, finish: FinishMcpExecution) -> Result<(), McpError>;
}

#[async_trait]
pub(crate) trait McpRestExecutor: Send + Sync {
    async fn execute(&self, request: McpRestRequest) -> Result<McpRestResponse, McpRestError>;
}
