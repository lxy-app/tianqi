use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex},
    time::Duration,
};

use async_trait::async_trait;
use serde_json::json;
use time::OffsetDateTime;
use uuid::Uuid;

use super::{MCP_TEST_GROUP_ID, authenticated_data_plane_state};
use crate::{
    application::{
        asset::{
            AssetApplicationError, AssetChangeNotifier, AssetSnapshotService, AssetSnapshotStore,
            ChannelTargetError, ChannelTargetValidator, NotificationError,
        },
        mcp::{
            BeginMcpExecution, FinishMcpExecution, McpControlService, McpControlStore,
            McpDataPlaneService, McpError, McpExecutionStore, McpPolicyReleaseView, McpRestApiView,
            McpRestError, McpRestExecutor, McpRestOperationView, McpRestRequest, McpRestResponse,
            McpServiceVersionView, McpServiceView, McpTargetError, McpTargetValidator,
            McpToolExposureInput, McpToolVersionView, McpToolView,
        },
    },
    domain::{
        asset::ProviderBaseUrl,
        mcp::{
            McpHttpMethod, McpInputSchema, McpPathTemplate, McpRestBaseUrl,
            McpRestOperationDefinition, McpRiskLevel, McpToolEffect, McpToolVersionDefinition,
        },
        policy::{McpAction, McpPolicyEffect, McpPolicyRelease, McpPolicyRule},
        snapshot::{
            McpSnapshotData, McpSnapshotExposure, McpSnapshotOperation, McpSnapshotRestApi,
            McpSnapshotService, McpSnapshotServiceRelease, McpSnapshotTool, McpSnapshotToolVersion,
            SnapshotData,
        },
    },
    state::AppState,
};

pub const MCP_TEST_SERVICE_NAME: &str = "erp";
pub const MCP_TEST_TOOL_NAME: &str = "invoice.query";

pub(crate) const SERVICE_ID: Uuid = Uuid::from_u128(0x3101);
pub(crate) const SERVICE_RELEASE_ID: Uuid = Uuid::from_u128(0x3102);
pub(crate) const TOOL_ID: Uuid = Uuid::from_u128(0x3201);
pub(crate) const TOOL_VERSION_ID: Uuid = Uuid::from_u128(0x3202);
pub(crate) const OPERATION_ID: Uuid = Uuid::from_u128(0x3301);
pub(crate) const REST_API_ID: Uuid = Uuid::from_u128(0x3302);
pub(crate) const POLICY_RELEASE_ID: Uuid = Uuid::from_u128(0x3401);

struct TestSnapshotStore {
    data: SnapshotData,
}

#[async_trait]
impl AssetSnapshotStore for TestSnapshotStore {
    async fn load_snapshot(&self) -> Result<SnapshotData, AssetApplicationError> {
        Ok(self.data.clone())
    }
}

struct AllowTargets;

#[async_trait]
impl ChannelTargetValidator for AllowTargets {
    async fn validate(&self, _: &ProviderBaseUrl) -> Result<(), ChannelTargetError> {
        Ok(())
    }
}

struct EchoExecutor;

#[async_trait]
impl McpRestExecutor for EchoExecutor {
    async fn execute(&self, request: McpRestRequest) -> Result<McpRestResponse, McpRestError> {
        Ok(McpRestResponse::Json(json!({
            "operation": request.operation.name,
            "arguments": request.arguments,
        })))
    }
}

struct TestExecutionStore;

struct FakeMcpControlStore {
    rest_apis: Mutex<Vec<(Option<Uuid>, McpRestApiView)>>,
    tools: Mutex<Vec<(Option<Uuid>, McpToolView)>>,
    services: Mutex<Vec<(Option<Uuid>, McpServiceView)>>,
    policies: Mutex<BTreeMap<Option<Uuid>, McpPolicyReleaseView>>,
}

impl Default for FakeMcpControlStore {
    fn default() -> Self {
        Self {
            rest_apis: Mutex::new(vec![(None, rest_api_view())]),
            tools: Mutex::new(Vec::new()),
            services: Mutex::new(Vec::new()),
            policies: Mutex::new(BTreeMap::new()),
        }
    }
}

#[async_trait]
impl McpControlStore for FakeMcpControlStore {
    async fn list_rest_apis(
        &self,
        tenant_id: Option<Uuid>,
    ) -> Result<Vec<McpRestApiView>, McpError> {
        Ok(self
            .rest_apis
            .lock()
            .expect("rest_apis")
            .iter()
            .filter(|(owner, _)| *owner == tenant_id)
            .map(|(_, view)| view.clone())
            .collect())
    }

    async fn create_rest_api(
        &self,
        _: Uuid,
        _: String,
        name: String,
        base_url: McpRestBaseUrl,
        tenant_id: Option<Uuid>,
        now: OffsetDateTime,
    ) -> Result<McpRestApiView, McpError> {
        let view = McpRestApiView {
            id: Uuid::new_v4(),
            name,
            base_url,
            disabled: false,
            created_at: now,
            updated_at: now,
            operations: Vec::new(),
        };
        self.rest_apis
            .lock()
            .expect("rest_apis")
            .push((tenant_id, view.clone()));
        Ok(view)
    }

    async fn disable_rest_api(
        &self,
        _: Uuid,
        _: String,
        _: Uuid,
        _: OffsetDateTime,
    ) -> Result<McpRestApiView, McpError> {
        Err(McpError::StoreUnavailable)
    }

    async fn enable_rest_api(
        &self,
        _: Uuid,
        _: String,
        _: Uuid,
        _: OffsetDateTime,
    ) -> Result<McpRestApiView, McpError> {
        Ok(rest_api_view())
    }

    async fn create_operation(
        &self,
        _: Uuid,
        _: String,
        rest_api_id: Uuid,
        definition: McpRestOperationDefinition,
        now: OffsetDateTime,
    ) -> Result<McpRestOperationView, McpError> {
        Ok(McpRestOperationView {
            id: Uuid::from_u128(0x3502),
            rest_api_id,
            name: definition.name,
            method: definition.method,
            path_template: definition.path_template,
            query_parameters: definition.query_parameters,
            disabled: false,
            created_at: now,
        })
    }

    async fn list_tools(&self, tenant_id: Option<Uuid>) -> Result<Vec<McpToolView>, McpError> {
        Ok(self
            .tools
            .lock()
            .expect("tools")
            .iter()
            .filter(|(owner, _)| *owner == tenant_id)
            .map(|(_, view)| view.clone())
            .collect())
    }

    async fn create_tool(
        &self,
        _: Uuid,
        _: String,
        name: String,
        tenant_id: Option<Uuid>,
        now: OffsetDateTime,
    ) -> Result<McpToolView, McpError> {
        let view = McpToolView {
            id: Uuid::new_v4(),
            name,
            disabled: false,
            created_at: now,
            updated_at: now,
            versions: Vec::new(),
        };
        self.tools
            .lock()
            .expect("tools")
            .push((tenant_id, view.clone()));
        Ok(view)
    }

    async fn create_tool_version(
        &self,
        _: Uuid,
        _: String,
        _: Uuid,
        _: McpToolVersionDefinition,
        _: OffsetDateTime,
    ) -> Result<McpToolVersionView, McpError> {
        Err(McpError::StoreUnavailable)
    }

    async fn publish_tool_version(
        &self,
        _: Uuid,
        _: String,
        _: Uuid,
        _: u32,
        _: OffsetDateTime,
    ) -> Result<McpToolView, McpError> {
        Err(McpError::StoreUnavailable)
    }

    async fn disable_tool(
        &self,
        _: Uuid,
        _: String,
        _: Uuid,
        _: OffsetDateTime,
    ) -> Result<McpToolView, McpError> {
        Err(McpError::StoreUnavailable)
    }

    async fn enable_tool(
        &self,
        _: Uuid,
        _: String,
        _: Uuid,
        _: OffsetDateTime,
    ) -> Result<McpToolView, McpError> {
        Err(McpError::StoreUnavailable)
    }

    async fn list_services(
        &self,
        tenant_id: Option<Uuid>,
    ) -> Result<Vec<McpServiceView>, McpError> {
        Ok(self
            .services
            .lock()
            .expect("services")
            .iter()
            .filter(|(owner, _)| *owner == tenant_id)
            .map(|(_, view)| view.clone())
            .collect())
    }

    async fn create_service(
        &self,
        _: Uuid,
        _: String,
        name: String,
        tenant_id: Option<Uuid>,
        now: OffsetDateTime,
    ) -> Result<McpServiceView, McpError> {
        let view = McpServiceView {
            id: Uuid::new_v4(),
            name,
            disabled: false,
            current_release_id: None,
            created_at: now,
            updated_at: now,
            versions: Vec::new(),
        };
        self.services
            .lock()
            .expect("services")
            .push((tenant_id, view.clone()));
        Ok(view)
    }

    async fn create_service_version(
        &self,
        _: Uuid,
        _: String,
        _: Uuid,
        _: Vec<McpToolExposureInput>,
        _: OffsetDateTime,
    ) -> Result<McpServiceVersionView, McpError> {
        Err(McpError::StoreUnavailable)
    }

    async fn publish_service_version(
        &self,
        _: Uuid,
        _: String,
        _: Uuid,
        _: u32,
        _: OffsetDateTime,
    ) -> Result<McpServiceView, McpError> {
        Err(McpError::StoreUnavailable)
    }

    async fn disable_service(
        &self,
        _: Uuid,
        _: String,
        _: Uuid,
        _: OffsetDateTime,
    ) -> Result<McpServiceView, McpError> {
        Err(McpError::StoreUnavailable)
    }

    async fn enable_service(
        &self,
        _: Uuid,
        _: String,
        _: Uuid,
        _: OffsetDateTime,
    ) -> Result<McpServiceView, McpError> {
        Err(McpError::StoreUnavailable)
    }

    async fn current_policy(
        &self,
        tenant_id: Option<Uuid>,
    ) -> Result<Option<McpPolicyReleaseView>, McpError> {
        Ok(self
            .policies
            .lock()
            .expect("policies")
            .get(&tenant_id)
            .cloned())
    }

    async fn publish_policy(
        &self,
        _: Uuid,
        _: String,
        rules: Vec<crate::domain::policy::McpPolicyRule>,
        tenant_id: Option<Uuid>,
        now: OffsetDateTime,
    ) -> Result<McpPolicyReleaseView, McpError> {
        let mut policies = self.policies.lock().expect("policies");
        let version = policies
            .get(&tenant_id)
            .map_or(7, |previous| previous.version + 1);
        let view = McpPolicyReleaseView {
            id: Uuid::new_v4(),
            version,
            published_at: now,
            rules,
        };
        policies.insert(tenant_id, view.clone());
        Ok(view)
    }
}

struct AcceptMcpTargets;

#[async_trait]
impl McpTargetValidator for AcceptMcpTargets {
    async fn validate(&self, _: &McpRestBaseUrl) -> Result<(), McpTargetError> {
        Ok(())
    }
}

struct AcceptMcpNotifier;

impl AssetChangeNotifier for AcceptMcpNotifier {
    fn notify(&self) -> Result<(), NotificationError> {
        Ok(())
    }
}

fn rest_api_view() -> McpRestApiView {
    let now = OffsetDateTime::now_utc();
    McpRestApiView {
        id: Uuid::from_u128(0x3501),
        name: "erp".to_owned(),
        base_url: McpRestBaseUrl::parse("http://127.0.0.1:18081").expect("base URL"),
        disabled: false,
        created_at: now,
        updated_at: now,
        operations: Vec::new(),
    }
}

pub async fn authenticated_mcp_admin_state(roles: &[&str]) -> (AppState, String) {
    let (state, token) = super::authenticated_state(roles);
    let control = McpControlService::new(
        Arc::new(FakeMcpControlStore::default()),
        Arc::new(AcceptMcpTargets),
        Arc::new(AcceptMcpNotifier),
    );
    (state.with_mcp_control(control), token)
}

#[async_trait]
impl McpExecutionStore for TestExecutionStore {
    async fn begin_execution(
        &self,
        _: BeginMcpExecution,
    ) -> Result<Uuid, crate::application::mcp::McpError> {
        Ok(Uuid::new_v4())
    }

    async fn finish_execution(
        &self,
        _: FinishMcpExecution,
    ) -> Result<(), crate::application::mcp::McpError> {
        Ok(())
    }
}

fn tool_version_definition() -> McpToolVersionDefinition {
    McpToolVersionDefinition {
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
        .expect("valid test schema"),
        effect: McpToolEffect::Read,
        risk_level: McpRiskLevel::Low,
        rest_operation_id: OPERATION_ID,
        timeout_seconds: 5,
    }
}

pub(crate) fn snapshot_data(policy: Option<McpPolicyRelease>) -> SnapshotData {
    let operation = McpRestOperationDefinition {
        name: "invoice.get".to_owned(),
        method: McpHttpMethod::Get,
        path_template: McpPathTemplate::parse("/invoices/{id}").expect("valid path"),
        query_parameters: vec!["status".to_owned()],
    };
    SnapshotData {
        revision: 1,
        tenants: vec!["default".to_owned()],
        assets: Vec::new(),
        mcp: McpSnapshotData {
            rest_apis: vec![McpSnapshotRestApi {
                id: REST_API_ID,
                tenant: "default".to_owned(),
                name: "erp-api".to_owned(),
                base_url: McpRestBaseUrl::parse("http://127.0.0.1:18080/api")
                    .expect("valid test base URL"),
                disabled: false,
            }],
            operations: vec![McpSnapshotOperation {
                id: OPERATION_ID,
                rest_api_id: REST_API_ID,
                definition: operation,
                disabled: false,
            }],
            tools: vec![McpSnapshotTool {
                id: TOOL_ID,
                tenant: "default".to_owned(),
                name: MCP_TEST_TOOL_NAME.to_owned(),
                disabled: false,
            }],
            tool_versions: vec![McpSnapshotToolVersion {
                id: TOOL_VERSION_ID,
                tool_id: TOOL_ID,
                version: 1,
                definition: tool_version_definition(),
                published: true,
            }],
            services: vec![McpSnapshotService {
                id: SERVICE_ID,
                tenant: "default".to_owned(),
                name: MCP_TEST_SERVICE_NAME.to_owned(),
                disabled: false,
                current_release: Some(McpSnapshotServiceRelease {
                    id: SERVICE_RELEASE_ID,
                    version: 1,
                    published: true,
                    exposures: vec![McpSnapshotExposure {
                        public_name: MCP_TEST_TOOL_NAME.to_owned(),
                        tool_id: TOOL_ID,
                        tool_version_id: TOOL_VERSION_ID,
                    }],
                }),
            }],
            policies: policy
                .map(|policy| BTreeMap::from([("default".to_owned(), policy)]))
                .unwrap_or_default(),
        },
    }
}

pub(crate) fn allow_policy() -> McpPolicyRelease {
    let service = McpPolicyRule {
        group_id: MCP_TEST_GROUP_ID,
        service_id: SERVICE_ID,
        tool_version_id: None,
        action: McpAction::ServiceUse,
        effect: McpPolicyEffect::Allow,
    };
    let discover = McpPolicyRule {
        group_id: MCP_TEST_GROUP_ID,
        service_id: SERVICE_ID,
        tool_version_id: Some(TOOL_VERSION_ID),
        action: McpAction::ToolDiscover,
        effect: McpPolicyEffect::Allow,
    };
    let invoke = McpPolicyRule {
        tool_version_id: Some(TOOL_VERSION_ID),
        action: McpAction::ToolInvoke,
        ..discover
    };
    McpPolicyRelease {
        id: POLICY_RELEASE_ID,
        version: 1,
        rules: vec![service, discover, invoke],
    }
}

pub(crate) async fn mcp_snapshot_service(
    policy: Option<McpPolicyRelease>,
) -> Arc<AssetSnapshotService> {
    snapshot_service_from_data(snapshot_data(policy)).await
}

pub(crate) async fn snapshot_service_from_data(data: SnapshotData) -> Arc<AssetSnapshotService> {
    let snapshot = Arc::new(AssetSnapshotService::new(
        Arc::new(TestSnapshotStore { data }),
        Arc::new(AllowTargets),
        Duration::from_secs(120),
    ));
    snapshot.refresh().await.expect("valid test snapshot");
    snapshot
}

async fn state_with_policy(policy: Option<McpPolicyRelease>) -> (AppState, String) {
    let (state, token) = authenticated_data_plane_state();
    let snapshot = mcp_snapshot_service(policy).await;
    let data_plane = McpDataPlaneService::new(
        snapshot,
        Arc::new(TestExecutionStore),
        Arc::new(EchoExecutor),
    );
    (state.with_mcp_data_plane(data_plane), token)
}

pub async fn authenticated_mcp_state() -> (AppState, String) {
    state_with_policy(Some(allow_policy())).await
}

pub async fn authenticated_mcp_denied_state() -> (AppState, String) {
    state_with_policy(None).await
}
