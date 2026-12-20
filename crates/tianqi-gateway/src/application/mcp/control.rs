use std::sync::Arc;

use time::OffsetDateTime;
use uuid::Uuid;

use super::{
    McpControlStore, McpError, McpOperationInput, McpPolicyReleaseView, McpRestApiView,
    McpRestOperationView, McpServiceVersionView, McpServiceView, McpTargetError,
    McpTargetValidator, McpToolExposureInput, McpToolVersionInput, McpToolVersionView, McpToolView,
};
use crate::{
    application::asset::AssetChangeNotifier,
    domain::{
        identity::{ManagementRole, Principal},
        mcp::{
            McpHttpMethod, McpInputSchema, McpPathTemplate, McpRestBaseUrl,
            McpRestOperationDefinition, McpRiskLevel, McpToolEffect, McpToolVersionDefinition,
            validate_mcp_name,
        },
        policy::{McpPolicyRule, validate_policy_rules},
    },
};

#[derive(Clone)]
pub(crate) struct McpControlService {
    store: Arc<dyn McpControlStore>,
    target_validator: Arc<dyn McpTargetValidator>,
    notifier: Arc<dyn AssetChangeNotifier>,
}

impl McpControlService {
    pub(crate) fn new(
        store: Arc<dyn McpControlStore>,
        target_validator: Arc<dyn McpTargetValidator>,
        notifier: Arc<dyn AssetChangeNotifier>,
    ) -> Self {
        Self {
            store,
            target_validator,
            notifier,
        }
    }

    pub(crate) async fn list_rest_apis(
        &self,
        principal: &Principal,
    ) -> Result<Vec<McpRestApiView>, McpError> {
        require_reader(principal)?;
        self.store.list_rest_apis().await
    }

    pub(crate) async fn create_rest_api(
        &self,
        principal: &Principal,
        name: String,
        base_url: String,
        request_id: String,
    ) -> Result<McpRestApiView, McpError> {
        require_administrator(principal)?;
        validate_mcp_name(&name).map_err(McpError::InvalidDefinition)?;
        let base_url = McpRestBaseUrl::parse(&base_url).map_err(McpError::InvalidDefinition)?;
        self.target_validator
            .validate(&base_url)
            .await
            .map_err(|error| match error {
                McpTargetError::Rejected => McpError::TargetRejected,
                McpTargetError::Unavailable => McpError::TargetUnavailable,
            })?;
        let view = self
            .store
            .create_rest_api(
                principal.user_id,
                request_id,
                name,
                base_url,
                OffsetDateTime::now_utc(),
            )
            .await?;
        self.notify();
        Ok(view)
    }

    pub(crate) async fn disable_rest_api(
        &self,
        principal: &Principal,
        rest_api_id: Uuid,
        request_id: String,
    ) -> Result<McpRestApiView, McpError> {
        require_administrator(principal)?;
        let view = self
            .store
            .disable_rest_api(
                principal.user_id,
                request_id,
                rest_api_id,
                OffsetDateTime::now_utc(),
            )
            .await?;
        self.notify();
        Ok(view)
    }

    pub(crate) async fn enable_rest_api(
        &self,
        principal: &Principal,
        rest_api_id: Uuid,
        request_id: String,
    ) -> Result<McpRestApiView, McpError> {
        require_administrator(principal)?;
        let view = self
            .store
            .enable_rest_api(
                principal.user_id,
                request_id,
                rest_api_id,
                OffsetDateTime::now_utc(),
            )
            .await?;
        self.notify();
        Ok(view)
    }

    pub(crate) async fn create_operation(
        &self,
        principal: &Principal,
        rest_api_id: Uuid,
        input: McpOperationInput,
        request_id: String,
    ) -> Result<McpRestOperationView, McpError> {
        require_administrator(principal)?;
        let method = McpHttpMethod::from_str(&input.method).ok_or(McpError::Unsupported)?;
        let definition = McpRestOperationDefinition {
            name: input.name,
            method,
            path_template: McpPathTemplate::parse(&input.path_template)
                .map_err(McpError::InvalidDefinition)?,
            query_parameters: input.query_parameters,
        };
        definition.validate().map_err(McpError::InvalidDefinition)?;
        let view = self
            .store
            .create_operation(
                principal.user_id,
                request_id,
                rest_api_id,
                definition,
                OffsetDateTime::now_utc(),
            )
            .await?;
        self.notify();
        Ok(view)
    }

    pub(crate) async fn list_tools(
        &self,
        principal: &Principal,
    ) -> Result<Vec<McpToolView>, McpError> {
        require_reader(principal)?;
        self.store.list_tools().await
    }

    pub(crate) async fn create_tool(
        &self,
        principal: &Principal,
        name: String,
        request_id: String,
    ) -> Result<McpToolView, McpError> {
        require_administrator(principal)?;
        validate_mcp_name(&name).map_err(McpError::InvalidDefinition)?;
        let view = self
            .store
            .create_tool(
                principal.user_id,
                request_id,
                name,
                OffsetDateTime::now_utc(),
            )
            .await?;
        self.notify();
        Ok(view)
    }

    pub(crate) async fn create_tool_version(
        &self,
        principal: &Principal,
        tool_id: Uuid,
        input: McpToolVersionInput,
        request_id: String,
    ) -> Result<McpToolVersionView, McpError> {
        require_administrator(principal)?;
        if input.effect != McpToolEffect::Read.as_str() {
            return Err(McpError::Unsupported);
        }
        let effect = McpToolEffect::from_str(&input.effect).ok_or(McpError::InvalidInput)?;
        let risk_level = McpRiskLevel::from_str(&input.risk_level).ok_or(McpError::InvalidInput)?;
        let input_schema =
            McpInputSchema::parse(input.input_schema).map_err(McpError::InvalidDefinition)?;
        let definition = McpToolVersionDefinition {
            description: input.description,
            input_schema,
            effect,
            risk_level,
            rest_operation_id: input.rest_operation_id,
            timeout_seconds: input.timeout_seconds,
        };
        definition.validate().map_err(McpError::InvalidDefinition)?;
        let view = self
            .store
            .create_tool_version(
                principal.user_id,
                request_id,
                tool_id,
                definition,
                OffsetDateTime::now_utc(),
            )
            .await?;
        self.notify();
        Ok(view)
    }

    pub(crate) async fn publish_tool_version(
        &self,
        principal: &Principal,
        tool_id: Uuid,
        version: u32,
        request_id: String,
    ) -> Result<McpToolView, McpError> {
        require_administrator(principal)?;
        let view = self
            .store
            .publish_tool_version(
                principal.user_id,
                request_id,
                tool_id,
                version,
                OffsetDateTime::now_utc(),
            )
            .await?;
        self.notify();
        Ok(view)
    }

    pub(crate) async fn disable_tool(
        &self,
        principal: &Principal,
        tool_id: Uuid,
        request_id: String,
    ) -> Result<McpToolView, McpError> {
        require_administrator(principal)?;
        let view = self
            .store
            .disable_tool(
                principal.user_id,
                request_id,
                tool_id,
                OffsetDateTime::now_utc(),
            )
            .await?;
        self.notify();
        Ok(view)
    }

    pub(crate) async fn enable_tool(
        &self,
        principal: &Principal,
        tool_id: Uuid,
        request_id: String,
    ) -> Result<McpToolView, McpError> {
        require_administrator(principal)?;
        let view = self
            .store
            .enable_tool(
                principal.user_id,
                request_id,
                tool_id,
                OffsetDateTime::now_utc(),
            )
            .await?;
        self.notify();
        Ok(view)
    }

    pub(crate) async fn list_services(
        &self,
        principal: &Principal,
    ) -> Result<Vec<McpServiceView>, McpError> {
        require_reader(principal)?;
        self.store.list_services().await
    }

    pub(crate) async fn create_service(
        &self,
        principal: &Principal,
        name: String,
        request_id: String,
    ) -> Result<McpServiceView, McpError> {
        require_administrator(principal)?;
        validate_mcp_name(&name).map_err(McpError::InvalidDefinition)?;
        let view = self
            .store
            .create_service(
                principal.user_id,
                request_id,
                name,
                OffsetDateTime::now_utc(),
            )
            .await?;
        self.notify();
        Ok(view)
    }

    pub(crate) async fn create_service_version(
        &self,
        principal: &Principal,
        service_id: Uuid,
        exposures: Vec<McpToolExposureInput>,
        request_id: String,
    ) -> Result<McpServiceVersionView, McpError> {
        require_administrator(principal)?;
        for exposure in &exposures {
            validate_mcp_name(&exposure.public_name).map_err(McpError::InvalidDefinition)?;
        }
        let view = self
            .store
            .create_service_version(
                principal.user_id,
                request_id,
                service_id,
                exposures,
                OffsetDateTime::now_utc(),
            )
            .await?;
        self.notify();
        Ok(view)
    }

    pub(crate) async fn publish_service_version(
        &self,
        principal: &Principal,
        service_id: Uuid,
        version: u32,
        request_id: String,
    ) -> Result<McpServiceView, McpError> {
        require_administrator(principal)?;
        let view = self
            .store
            .publish_service_version(
                principal.user_id,
                request_id,
                service_id,
                version,
                OffsetDateTime::now_utc(),
            )
            .await?;
        self.notify();
        Ok(view)
    }

    pub(crate) async fn disable_service(
        &self,
        principal: &Principal,
        service_id: Uuid,
        request_id: String,
    ) -> Result<McpServiceView, McpError> {
        require_administrator(principal)?;
        let view = self
            .store
            .disable_service(
                principal.user_id,
                request_id,
                service_id,
                OffsetDateTime::now_utc(),
            )
            .await?;
        self.notify();
        Ok(view)
    }

    pub(crate) async fn enable_service(
        &self,
        principal: &Principal,
        service_id: Uuid,
        request_id: String,
    ) -> Result<McpServiceView, McpError> {
        require_administrator(principal)?;
        let view = self
            .store
            .enable_service(
                principal.user_id,
                request_id,
                service_id,
                OffsetDateTime::now_utc(),
            )
            .await?;
        self.notify();
        Ok(view)
    }

    pub(crate) async fn current_policy(
        &self,
        principal: &Principal,
    ) -> Result<Option<McpPolicyReleaseView>, McpError> {
        require_reader(principal)?;
        self.store.current_policy().await
    }

    pub(crate) async fn publish_policy(
        &self,
        principal: &Principal,
        rules: Vec<McpPolicyRule>,
        request_id: String,
    ) -> Result<McpPolicyReleaseView, McpError> {
        require_administrator(principal)?;
        validate_policy_rules(&rules).map_err(McpError::InvalidPolicy)?;
        let view = self
            .store
            .publish_policy(
                principal.user_id,
                request_id,
                rules,
                OffsetDateTime::now_utc(),
            )
            .await?;
        self.notify();
        Ok(view)
    }

    fn notify(&self) {
        if self.notifier.notify().is_err() {
            tracing::warn!("MCP change committed but local refresh notification failed");
        }
    }
}

fn require_reader(principal: &Principal) -> Result<(), McpError> {
    if principal.has_management_access() {
        Ok(())
    } else {
        Err(McpError::Forbidden)
    }
}

fn require_administrator(principal: &Principal) -> Result<(), McpError> {
    if principal.has_role(ManagementRole::PlatformAdmin) {
        Ok(())
    } else {
        Err(McpError::Forbidden)
    }
}
