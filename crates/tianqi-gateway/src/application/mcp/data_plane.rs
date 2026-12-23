use std::{sync::Arc, time::Instant};

use serde_json::{Map, Value};
use time::OffsetDateTime;
use uuid::Uuid;

use super::{
    BeginMcpExecution, FinishMcpExecution, McpError, McpExecutionStore, McpInvocationResult,
    McpRestError, McpRestExecutor, McpRestRequest, McpRestResponse, McpToolDescriptor,
};
use crate::{
    application::{
        asset::{AssetSnapshotService, SnapshotUseError},
        llm::DataPlanePrincipal,
    },
    domain::{
        execution::McpExecutionStatus,
        identity::User,
        mcp::{McpInputSchema, McpRestBaseUrl, McpRestOperationDefinition},
        policy::{McpAction, authorize},
        snapshot::McpSnapshot,
    },
};

#[derive(Clone)]
pub(crate) struct McpDataPlaneService {
    snapshot: Arc<AssetSnapshotService>,
    store: Arc<dyn McpExecutionStore>,
    executor: Arc<dyn McpRestExecutor>,
}

struct ResolvedTool {
    service_id: Uuid,
    service_release_id: Uuid,
    tool_id: Uuid,
    tool_version_id: Uuid,
    tool_name: String,
    input_schema: McpInputSchema,
    operation: McpRestOperationDefinition,
    base_url: McpRestBaseUrl,
    timeout_seconds: u32,
    policy_release_id: Option<Uuid>,
}

impl McpDataPlaneService {
    pub(crate) fn new(
        snapshot: Arc<AssetSnapshotService>,
        store: Arc<dyn McpExecutionStore>,
        executor: Arc<dyn McpRestExecutor>,
    ) -> Self {
        Self {
            snapshot,
            store,
            executor,
        }
    }

    pub(crate) async fn authorize_service(
        &self,
        user: &User,
        service_name: &str,
    ) -> Result<(), McpError> {
        let snapshot = self
            .snapshot
            .current_for_tenant(&user.tenant)
            .map_err(map_snapshot_error)?;
        let mcp = snapshot
            .mcp_for_tenant(&user.tenant)
            .ok_or(McpError::SnapshotUnavailable)?;
        let service = mcp
            .service_by_name(service_name)
            .ok_or(McpError::ToolUnavailable)?;
        if service.disabled || service.current_release.is_none() {
            return Err(McpError::ToolUnavailable);
        }
        if authorize(
            mcp.policy(),
            &user.group_ids,
            service.id,
            McpAction::ServiceUse,
            None,
        ) {
            Ok(())
        } else {
            Err(McpError::Denied)
        }
    }

    pub(crate) async fn list_tools(
        &self,
        user: &User,
        service_name: &str,
    ) -> Result<Vec<McpToolDescriptor>, McpError> {
        let snapshot = self
            .snapshot
            .current_for_tenant(&user.tenant)
            .map_err(map_snapshot_error)?;
        let mcp = snapshot
            .mcp_for_tenant(&user.tenant)
            .ok_or(McpError::SnapshotUnavailable)?;
        let service = mcp
            .service_by_name(service_name)
            .ok_or(McpError::ToolUnavailable)?;
        if service.disabled {
            return Err(McpError::ToolUnavailable);
        }
        let release = service
            .current_release
            .as_ref()
            .ok_or(McpError::ToolUnavailable)?;
        if !authorize(
            mcp.policy(),
            &user.group_ids,
            service.id,
            McpAction::ServiceUse,
            None,
        ) {
            return Err(McpError::Denied);
        }

        let mut tools = Vec::new();
        for exposure in &release.exposures {
            let Some(version) = mcp.tool_version(exposure.tool_version_id) else {
                continue;
            };
            let Some(tool) = mcp.tool(exposure.tool_id) else {
                continue;
            };
            let Some(operation) = mcp.operation(version.definition.rest_operation_id) else {
                continue;
            };
            let Some(api) = mcp.rest_api(operation.rest_api_id) else {
                continue;
            };
            if tool.disabled
                || operation.disabled
                || api.disabled
                || version.tool_id != tool.id
                || !version.published
                || !version.definition.effect.is_read_only()
            {
                continue;
            }
            if !authorize(
                mcp.policy(),
                &user.group_ids,
                service.id,
                McpAction::ToolDiscover,
                Some(exposure.tool_version_id),
            ) {
                continue;
            }
            tools.push(McpToolDescriptor {
                name: exposure.public_name.clone(),
                description: version.definition.description.clone(),
                input_schema: version.definition.input_schema.raw().clone(),
                read_only: true,
            });
        }
        Ok(tools)
    }

    pub(crate) async fn invoke(
        &self,
        principal: &DataPlanePrincipal,
        request_id: String,
        service_name: &str,
        tool_name: &str,
        arguments: &Map<String, Value>,
    ) -> Result<McpInvocationResult, McpError> {
        let snapshot = self
            .snapshot
            .current_for_tenant(&principal.user.tenant)
            .map_err(map_snapshot_error)?;
        let mcp = snapshot
            .mcp_for_tenant(&principal.user.tenant)
            .ok_or(McpError::SnapshotUnavailable)?;
        let target = resolve_tool(mcp, &principal.user, service_name, tool_name)?;
        let arguments = target
            .input_schema
            .validate_arguments(arguments)
            .map_err(|_| McpError::InvalidArguments)?;
        target
            .operation
            .validate_path_arguments(&arguments)
            .map_err(|_| McpError::InvalidArguments)?;

        let created_at = OffsetDateTime::now_utc();
        let execution_id = self
            .store
            .begin_execution(BeginMcpExecution {
                request_id,
                user_id: principal.user.id,
                agent_id: None,
                auth_method: principal.method.as_str().to_owned(),
                api_key_id: principal.api_key_id,
                service_id: target.service_id,
                service_release_id: target.service_release_id,
                tool_id: target.tool_id,
                tool_version_id: target.tool_version_id,
                policy_release_id: target.policy_release_id,
                tool_name: target.tool_name.clone(),
                snapshot_revision: snapshot.revision(),
                created_at,
            })
            .await?;

        let started = Instant::now();
        let upstream_started_at = OffsetDateTime::now_utc();
        let response = self
            .executor
            .execute(McpRestRequest {
                base_url: target.base_url,
                operation: target.operation,
                arguments,
                timeout_seconds: target.timeout_seconds,
            })
            .await;
        let ended_at = OffsetDateTime::now_utc();
        let duration_ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);

        match response {
            Ok(response) => {
                self.store
                    .finish_execution(FinishMcpExecution {
                        id: execution_id,
                        status: McpExecutionStatus::Succeeded,
                        error_code: None,
                        upstream_started_at: Some(upstream_started_at),
                        ended_at,
                        duration_ms,
                    })
                    .await?;
                Ok(match response {
                    McpRestResponse::Json(value) => McpInvocationResult {
                        content: value.to_string(),
                        structured_content: Some(value),
                        is_error: false,
                    },
                    McpRestResponse::Text(text) => McpInvocationResult {
                        content: text,
                        structured_content: None,
                        is_error: false,
                    },
                })
            }
            Err(error) => {
                let (error_code, message) = match error {
                    McpRestError::Rejected => (
                        "upstream_target_rejected",
                        "The configured upstream target was rejected.",
                    ),
                    McpRestError::Timeout => {
                        ("upstream_timeout", "The upstream request timed out.")
                    }
                    McpRestError::Unavailable => (
                        "upstream_unavailable",
                        "The upstream service is unavailable.",
                    ),
                    McpRestError::Status(status) => (
                        "upstream_status",
                        if status >= 500 {
                            "The upstream returned a server error."
                        } else {
                            "The upstream rejected the request."
                        },
                    ),
                    McpRestError::InvalidResponse => (
                        "invalid_upstream_response",
                        "The upstream returned an invalid response.",
                    ),
                    McpRestError::TooLarge => (
                        "upstream_response_too_large",
                        "The upstream response exceeded the size limit.",
                    ),
                };
                self.store
                    .finish_execution(FinishMcpExecution {
                        id: execution_id,
                        status: McpExecutionStatus::Failed,
                        error_code: Some(error_code),
                        upstream_started_at: Some(upstream_started_at),
                        ended_at,
                        duration_ms,
                    })
                    .await?;
                Ok(McpInvocationResult {
                    content: message.to_owned(),
                    structured_content: None,
                    is_error: true,
                })
            }
        }
    }
}

fn resolve_tool(
    mcp: &McpSnapshot,
    user: &User,
    service_name: &str,
    public_name: &str,
) -> Result<ResolvedTool, McpError> {
    let service = mcp
        .service_by_name(service_name)
        .ok_or(McpError::ToolUnavailable)?;
    if service.disabled {
        return Err(McpError::ToolUnavailable);
    }
    let release = service
        .current_release
        .as_ref()
        .ok_or(McpError::ToolUnavailable)?;
    if !authorize(
        mcp.policy(),
        &user.group_ids,
        service.id,
        McpAction::ServiceUse,
        None,
    ) {
        return Err(McpError::Denied);
    }
    let exposure = release
        .exposures
        .iter()
        .find(|exposure| exposure.public_name == public_name)
        .ok_or(McpError::ToolUnavailable)?;
    if !authorize(
        mcp.policy(),
        &user.group_ids,
        service.id,
        McpAction::ToolInvoke,
        Some(exposure.tool_version_id),
    ) {
        return Err(McpError::Denied);
    }
    let version = mcp
        .tool_version(exposure.tool_version_id)
        .ok_or(McpError::ToolUnavailable)?;
    let tool = mcp
        .tool(exposure.tool_id)
        .ok_or(McpError::ToolUnavailable)?;
    let operation = mcp
        .operation(version.definition.rest_operation_id)
        .ok_or(McpError::ToolUnavailable)?;
    let api = mcp
        .rest_api(operation.rest_api_id)
        .ok_or(McpError::ToolUnavailable)?;
    if tool.disabled
        || operation.disabled
        || api.disabled
        || version.tool_id != tool.id
        || !version.published
        || !version.definition.effect.is_read_only()
    {
        return Err(McpError::ToolUnavailable);
    }
    Ok(ResolvedTool {
        service_id: service.id,
        service_release_id: release.id,
        tool_id: tool.id,
        tool_version_id: version.id,
        tool_name: exposure.public_name.clone(),
        input_schema: version.definition.input_schema.clone(),
        operation: operation.definition.clone(),
        base_url: api.base_url.clone(),
        timeout_seconds: version.definition.timeout_seconds,
        policy_release_id: mcp.policy().map(|policy| policy.id),
    })
}

fn map_snapshot_error(error: SnapshotUseError) -> McpError {
    match error {
        SnapshotUseError::Stale => McpError::SnapshotStale,
        SnapshotUseError::Unavailable | SnapshotUseError::NoRoute => McpError::SnapshotUnavailable,
    }
}

#[cfg(test)]
mod tests {
    use std::{collections::BTreeMap, sync::Mutex};

    use async_trait::async_trait;
    use serde_json::{Map, Value, json};
    use uuid::Uuid;

    use super::*;
    use crate::{
        application::llm::DataPlaneAuthMethod,
        domain::{
            identity::UserStatus,
            policy::{McpPolicyEffect, McpPolicyRelease, McpPolicyRule},
        },
        test_support::{
            MCP_TEST_GROUP_ID,
            mcp::{
                MCP_TEST_SERVICE_NAME, POLICY_RELEASE_ID, SERVICE_ID, SERVICE_RELEASE_ID,
                TOOL_VERSION_ID, allow_policy, snapshot_data, snapshot_service_from_data,
            },
        },
    };

    #[derive(Default)]
    struct ExecutionState {
        begins: Vec<BeginMcpExecution>,
        finishes: Vec<FinishMcpExecution>,
    }

    struct FakeExecutionStore {
        state: Arc<Mutex<ExecutionState>>,
        fail_begin: bool,
    }

    #[async_trait]
    impl McpExecutionStore for FakeExecutionStore {
        async fn begin_execution(&self, begin: BeginMcpExecution) -> Result<Uuid, McpError> {
            if self.fail_begin {
                return Err(McpError::StoreUnavailable);
            }
            self.state
                .lock()
                .expect("execution state")
                .begins
                .push(begin);
            Ok(Uuid::from_u128(0x6001))
        }

        async fn finish_execution(&self, finish: FinishMcpExecution) -> Result<(), McpError> {
            self.state
                .lock()
                .expect("execution state")
                .finishes
                .push(finish);
            Ok(())
        }
    }

    struct FakeExecutor {
        calls: Arc<Mutex<Vec<McpRestRequest>>>,
        response: Result<McpRestResponse, McpRestError>,
    }

    #[async_trait]
    impl McpRestExecutor for FakeExecutor {
        async fn execute(&self, request: McpRestRequest) -> Result<McpRestResponse, McpRestError> {
            self.calls.lock().expect("executor calls").push(request);
            self.response.clone()
        }
    }

    struct Fixture {
        service: McpDataPlaneService,
        calls: Arc<Mutex<Vec<McpRestRequest>>>,
        executions: Arc<Mutex<ExecutionState>>,
    }

    async fn fixture_from_snapshot(
        data: crate::domain::snapshot::SnapshotData,
        response: Result<McpRestResponse, McpRestError>,
        fail_begin: bool,
    ) -> Fixture {
        let calls = Arc::new(Mutex::new(Vec::new()));
        let executions = Arc::new(Mutex::new(ExecutionState::default()));
        let service = McpDataPlaneService::new(
            snapshot_service_from_data(data).await,
            Arc::new(FakeExecutionStore {
                state: executions.clone(),
                fail_begin,
            }),
            Arc::new(FakeExecutor {
                calls: calls.clone(),
                response,
            }),
        );
        Fixture {
            service,
            calls,
            executions,
        }
    }

    async fn fixture(
        policy: Option<McpPolicyRelease>,
        response: Result<McpRestResponse, McpRestError>,
    ) -> Fixture {
        fixture_from_snapshot(snapshot_data(policy), response, false).await
    }

    fn principal(group_ids: Vec<Uuid>) -> DataPlanePrincipal {
        DataPlanePrincipal {
            user: User {
                id: Uuid::from_u128(0x5001),
                issuer: "https://dex.example.test".to_owned(),
                subject: "mcp-test".to_owned(),
                email: None,
                display_name: "MCP Test".to_owned(),
                source: "oidc".to_owned(),
                tenant: "default".to_owned(),
                status: UserStatus::Active,
                roles: Default::default(),
                group_ids,
                groups: Vec::new(),
                last_login_at: None,
                session_count: 0,
            },
            method: DataPlaneAuthMethod::Oidc,
            api_key_id: None,
            api_key_route_group_id: None,
        }
    }

    fn arguments(value: Value) -> Map<String, Value> {
        value.as_object().cloned().expect("object arguments")
    }

    fn success_response() -> Result<McpRestResponse, McpRestError> {
        Ok(McpRestResponse::Json(json!({"ok": true})))
    }

    #[tokio::test]
    async fn default_deny_never_calls_the_executor() {
        let fixture = fixture(None, success_response()).await;
        let principal = principal(vec![MCP_TEST_GROUP_ID]);

        assert_eq!(
            fixture
                .service
                .authorize_service(&principal.user, MCP_TEST_SERVICE_NAME)
                .await,
            Err(McpError::Denied)
        );
        assert_eq!(
            fixture
                .service
                .list_tools(&principal.user, MCP_TEST_SERVICE_NAME)
                .await
                .err(),
            Some(McpError::Denied)
        );
        assert_eq!(
            fixture
                .service
                .invoke(
                    &principal,
                    "req-1".to_owned(),
                    MCP_TEST_SERVICE_NAME,
                    "invoice.query",
                    &arguments(json!({"id": 42}))
                )
                .await
                .err(),
            Some(McpError::Denied)
        );
        assert!(fixture.calls.lock().expect("calls").is_empty());
        assert!(
            fixture
                .executions
                .lock()
                .expect("executions")
                .begins
                .is_empty()
        );
    }

    #[tokio::test]
    async fn service_use_without_tool_grants_hides_and_denies_calls() {
        let policy = McpPolicyRelease {
            id: POLICY_RELEASE_ID,
            version: 1,
            rules: vec![McpPolicyRule {
                group_id: MCP_TEST_GROUP_ID,
                service_id: SERVICE_ID,
                tool_version_id: None,
                action: McpAction::ServiceUse,
                effect: McpPolicyEffect::Allow,
            }],
        };
        let fixture = fixture(Some(policy), success_response()).await;
        let principal = principal(vec![MCP_TEST_GROUP_ID]);
        let user = &principal.user;

        fixture
            .service
            .authorize_service(user, MCP_TEST_SERVICE_NAME)
            .await
            .expect("service use is granted");
        assert!(
            fixture
                .service
                .list_tools(user, MCP_TEST_SERVICE_NAME)
                .await
                .expect("list succeeds")
                .is_empty()
        );
        assert_eq!(
            fixture
                .service
                .invoke(
                    &principal,
                    "req-2".to_owned(),
                    MCP_TEST_SERVICE_NAME,
                    "invoice.query",
                    &arguments(json!({"id": 42}))
                )
                .await
                .err(),
            Some(McpError::Denied)
        );
        assert!(fixture.calls.lock().expect("calls").is_empty());
    }

    #[tokio::test]
    async fn valid_invocation_normalizes_arguments_and_records_execution() {
        let fixture = fixture(Some(allow_policy()), success_response()).await;
        let principal = principal(vec![MCP_TEST_GROUP_ID]);

        let result = fixture
            .service
            .invoke(
                &principal,
                "req-3".to_owned(),
                MCP_TEST_SERVICE_NAME,
                "invoice.query",
                &arguments(json!({"id": 42, "status": "open"})),
            )
            .await
            .expect("invocation");
        assert!(!result.is_error);
        assert_eq!(result.structured_content, Some(json!({"ok": true})));

        let calls = fixture.calls.lock().expect("calls");
        assert_eq!(calls.len(), 1);
        assert_eq!(
            calls[0].arguments,
            BTreeMap::from([
                ("id".to_owned(), "42".to_owned()),
                ("status".to_owned(), "open".to_owned()),
            ])
        );
        drop(calls);

        let executions = fixture.executions.lock().expect("executions");
        assert_eq!(executions.begins.len(), 1);
        let begin = &executions.begins[0];
        assert_eq!(begin.service_id, SERVICE_ID);
        assert_eq!(begin.service_release_id, SERVICE_RELEASE_ID);
        assert_eq!(begin.tool_version_id, TOOL_VERSION_ID);
        assert_eq!(begin.policy_release_id, Some(POLICY_RELEASE_ID));
        assert_eq!(begin.auth_method, "oidc");
        assert_eq!(begin.tool_name, "invoice.query");
        assert_eq!(begin.snapshot_revision, 1);
        assert!(begin.agent_id.is_none());
        assert_eq!(executions.finishes.len(), 1);
        assert_eq!(executions.finishes[0].status, McpExecutionStatus::Succeeded);
        assert!(executions.finishes[0].error_code.is_none());
    }

    #[tokio::test]
    async fn invalid_arguments_fail_before_recording_or_calling_upstream() {
        let fixture = fixture(Some(allow_policy()), success_response()).await;
        let principal = principal(vec![MCP_TEST_GROUP_ID]);

        for value in [
            json!({"status": "open"}),
            json!({"id": "42"}),
            json!({"id": 42, "extra": "value"}),
        ] {
            assert_eq!(
                fixture
                    .service
                    .invoke(
                        &principal,
                        "req-4".to_owned(),
                        MCP_TEST_SERVICE_NAME,
                        "invoice.query",
                        &arguments(value)
                    )
                    .await
                    .err(),
                Some(McpError::InvalidArguments)
            );
        }
        assert!(fixture.calls.lock().expect("calls").is_empty());
        assert!(
            fixture
                .executions
                .lock()
                .expect("executions")
                .begins
                .is_empty()
        );
    }

    #[tokio::test]
    async fn upstream_failure_is_a_tool_error_with_a_failed_execution_record() {
        let fixture = fixture(Some(allow_policy()), Err(McpRestError::Status(500))).await;
        let principal = principal(vec![MCP_TEST_GROUP_ID]);

        let result = fixture
            .service
            .invoke(
                &principal,
                "req-5".to_owned(),
                MCP_TEST_SERVICE_NAME,
                "invoice.query",
                &arguments(json!({"id": 42})),
            )
            .await
            .expect("tool-level error");
        assert!(result.is_error);
        assert!(result.structured_content.is_none());
        let executions = fixture.executions.lock().expect("executions");
        assert_eq!(executions.begins.len(), 1);
        assert_eq!(executions.finishes.len(), 1);
        assert_eq!(executions.finishes[0].status, McpExecutionStatus::Failed);
        assert_eq!(executions.finishes[0].error_code, Some("upstream_status"));
    }

    #[tokio::test]
    async fn execution_record_failure_blocks_the_upstream_call() {
        let data = snapshot_data(Some(allow_policy()));
        let fixture = fixture_from_snapshot(data, success_response(), true).await;
        let principal = principal(vec![MCP_TEST_GROUP_ID]);

        assert_eq!(
            fixture
                .service
                .invoke(
                    &principal,
                    "req-6".to_owned(),
                    MCP_TEST_SERVICE_NAME,
                    "invoice.query",
                    &arguments(json!({"id": 42}))
                )
                .await
                .err(),
            Some(McpError::StoreUnavailable)
        );
        assert!(fixture.calls.lock().expect("calls").is_empty());
    }

    #[tokio::test]
    async fn explicit_deny_from_another_group_overrides_allow_for_the_call() {
        let second_group = Uuid::from_u128(0x3002);
        let mut policy = allow_policy();
        policy.rules.push(McpPolicyRule {
            group_id: second_group,
            service_id: SERVICE_ID,
            tool_version_id: Some(TOOL_VERSION_ID),
            action: McpAction::ToolInvoke,
            effect: McpPolicyEffect::Deny,
        });
        let fixture = fixture(Some(policy), success_response()).await;
        let principal = principal(vec![MCP_TEST_GROUP_ID, second_group]);

        assert_eq!(
            fixture
                .service
                .invoke(
                    &principal,
                    "req-7".to_owned(),
                    MCP_TEST_SERVICE_NAME,
                    "invoice.query",
                    &arguments(json!({"id": 42}))
                )
                .await
                .err(),
            Some(McpError::Denied)
        );
        assert!(fixture.calls.lock().expect("calls").is_empty());
        assert!(
            fixture
                .executions
                .lock()
                .expect("executions")
                .begins
                .is_empty()
        );
    }

    #[tokio::test]
    async fn disabled_tool_is_hidden_and_cannot_be_invoked() {
        let mut data = snapshot_data(Some(allow_policy()));
        data.mcp.tools[0].disabled = true;
        let fixture = fixture_from_snapshot(data, success_response(), false).await;
        let principal = principal(vec![MCP_TEST_GROUP_ID]);

        assert!(
            fixture
                .service
                .list_tools(&principal.user, MCP_TEST_SERVICE_NAME)
                .await
                .expect("list succeeds")
                .is_empty()
        );
        assert_eq!(
            fixture
                .service
                .invoke(
                    &principal,
                    "req-8".to_owned(),
                    MCP_TEST_SERVICE_NAME,
                    "invoice.query",
                    &arguments(json!({"id": 42}))
                )
                .await
                .err(),
            Some(McpError::ToolUnavailable)
        );
        assert!(fixture.calls.lock().expect("calls").is_empty());
    }

    #[tokio::test]
    async fn tools_list_filters_by_discover_permission() {
        let fixture = fixture(Some(allow_policy()), success_response()).await;
        let principal = principal(vec![MCP_TEST_GROUP_ID]);
        assert_eq!(
            fixture
                .service
                .list_tools(&principal.user, MCP_TEST_SERVICE_NAME)
                .await
                .expect("list succeeds")
                .iter()
                .map(|tool| tool.name.as_str())
                .collect::<Vec<_>>(),
            vec!["invoice.query"]
        );
    }

    struct TenantMcpIds {
        service_id: Uuid,
        service_release_id: Uuid,
        tool_version_id: Uuid,
        policy_release_id: Uuid,
    }

    fn tenant_mcp_part(
        tenant: &str,
        base: u128,
        service_name: &str,
        base_url: &str,
    ) -> (crate::domain::snapshot::SnapshotData, TenantMcpIds) {
        let mut part = snapshot_data(None);
        let ids = TenantMcpIds {
            service_id: Uuid::from_u128(base + 10),
            service_release_id: Uuid::from_u128(base + 11),
            tool_version_id: Uuid::from_u128(base + 12),
            policy_release_id: Uuid::from_u128(base + 13),
        };
        let rest_api_id = Uuid::from_u128(base + 1);
        let operation_id = Uuid::from_u128(base + 2);
        let tool_id = Uuid::from_u128(base + 3);

        let api = &mut part.mcp.rest_apis[0];
        api.id = rest_api_id;
        api.tenant = tenant.to_owned();
        api.base_url = McpRestBaseUrl::parse(base_url).expect("valid base URL");

        let operation = &mut part.mcp.operations[0];
        operation.id = operation_id;
        operation.rest_api_id = rest_api_id;

        let tool = &mut part.mcp.tools[0];
        tool.id = tool_id;
        tool.tenant = tenant.to_owned();

        let version = &mut part.mcp.tool_versions[0];
        version.id = ids.tool_version_id;
        version.tool_id = tool_id;
        version.definition.rest_operation_id = operation_id;

        let service = &mut part.mcp.services[0];
        service.id = ids.service_id;
        service.tenant = tenant.to_owned();
        service.name = service_name.to_owned();
        let release = service.current_release.as_mut().expect("service release");
        release.id = ids.service_release_id;
        release.exposures[0].tool_id = tool_id;
        release.exposures[0].tool_version_id = ids.tool_version_id;

        part.mcp.policies.clear();
        part.tenants = vec![tenant.to_owned()];
        (part, ids)
    }

    fn merge_mcp_parts(
        mut left: crate::domain::snapshot::SnapshotData,
        right: crate::domain::snapshot::SnapshotData,
    ) -> crate::domain::snapshot::SnapshotData {
        for slug in right.tenants {
            if !left.tenants.contains(&slug) {
                left.tenants.push(slug);
            }
        }
        left.mcp.rest_apis.extend(right.mcp.rest_apis);
        left.mcp.operations.extend(right.mcp.operations);
        left.mcp.tools.extend(right.mcp.tools);
        left.mcp.tool_versions.extend(right.mcp.tool_versions);
        left.mcp.services.extend(right.mcp.services);
        for (slug, policy) in right.mcp.policies {
            left.mcp.policies.insert(slug, policy);
        }
        left
    }

    fn allow_tenant_policy(ids: &TenantMcpIds, group_id: Uuid) -> McpPolicyRelease {
        McpPolicyRelease {
            id: ids.policy_release_id,
            version: 1,
            rules: vec![
                McpPolicyRule {
                    group_id,
                    service_id: ids.service_id,
                    tool_version_id: None,
                    action: McpAction::ServiceUse,
                    effect: McpPolicyEffect::Allow,
                },
                McpPolicyRule {
                    group_id,
                    service_id: ids.service_id,
                    tool_version_id: Some(ids.tool_version_id),
                    action: McpAction::ToolDiscover,
                    effect: McpPolicyEffect::Allow,
                },
                McpPolicyRule {
                    group_id,
                    service_id: ids.service_id,
                    tool_version_id: Some(ids.tool_version_id),
                    action: McpAction::ToolInvoke,
                    effect: McpPolicyEffect::Allow,
                },
            ],
        }
    }

    fn principal_in_tenant(tenant: &str, group_ids: Vec<Uuid>) -> DataPlanePrincipal {
        let mut principal = principal(group_ids);
        principal.user.tenant = tenant.to_owned();
        principal
    }

    #[tokio::test]
    async fn same_named_services_use_callers_tenant_policy_release_and_targets() {
        let group_d = Uuid::from_u128(0xd101);
        let group_b = Uuid::from_u128(0xb101);
        let (default_part, default_ids) = tenant_mcp_part(
            "default",
            0x910_000,
            MCP_TEST_SERVICE_NAME,
            "https://default-erp.example.test",
        );
        let (tenant_b_part, b_ids) = tenant_mcp_part(
            "tenant-b",
            0x920_000,
            MCP_TEST_SERVICE_NAME,
            "https://tenant-b-erp.example.test",
        );
        let policy_d = allow_tenant_policy(&default_ids, group_d);
        let policy_b = allow_tenant_policy(&b_ids, group_b);
        let mut data = merge_mcp_parts(default_part, tenant_b_part);
        data.mcp.policies.insert("default".to_owned(), policy_d);
        data.mcp.policies.insert("tenant-b".to_owned(), policy_b);

        let fixture = fixture_from_snapshot(data, success_response(), false).await;
        let default_principal = principal_in_tenant("default", vec![group_d]);
        let b_principal = principal_in_tenant("tenant-b", vec![group_b]);

        fixture
            .service
            .authorize_service(&default_principal.user, MCP_TEST_SERVICE_NAME)
            .await
            .expect("default service authorized");
        assert_eq!(
            fixture
                .service
                .list_tools(&default_principal.user, MCP_TEST_SERVICE_NAME)
                .await
                .expect("default tools")
                .len(),
            1
        );
        fixture
            .service
            .invoke(
                &default_principal,
                "req-d".to_owned(),
                MCP_TEST_SERVICE_NAME,
                "invoice.query",
                &arguments(json!({"id": 1})),
            )
            .await
            .expect("default invoke");

        fixture
            .service
            .authorize_service(&b_principal.user, MCP_TEST_SERVICE_NAME)
            .await
            .expect("tenant-b service authorized");
        fixture
            .service
            .invoke(
                &b_principal,
                "req-b".to_owned(),
                MCP_TEST_SERVICE_NAME,
                "invoice.query",
                &arguments(json!({"id": 2})),
            )
            .await
            .expect("tenant-b invoke");

        // Holding default's group UUID does not grant access to tenant-b's service release.
        let cross_principal = principal_in_tenant("tenant-b", vec![group_d]);
        assert_eq!(
            fixture
                .service
                .authorize_service(&cross_principal.user, MCP_TEST_SERVICE_NAME)
                .await
                .err(),
            Some(McpError::Denied)
        );
        assert_eq!(
            fixture
                .service
                .invoke(
                    &cross_principal,
                    "req-cross".to_owned(),
                    MCP_TEST_SERVICE_NAME,
                    "invoice.query",
                    &arguments(json!({"id": 3})),
                )
                .await
                .err(),
            Some(McpError::Denied)
        );

        let executions = fixture.executions.lock().expect("executions");
        assert_eq!(executions.begins.len(), 2);
        assert_eq!(executions.begins[0].service_id, default_ids.service_id);
        assert_eq!(
            executions.begins[0].service_release_id,
            default_ids.service_release_id
        );
        assert_eq!(
            executions.begins[0].policy_release_id,
            Some(default_ids.policy_release_id)
        );
        assert_eq!(executions.begins[1].service_id, b_ids.service_id);
        assert_eq!(
            executions.begins[1].service_release_id,
            b_ids.service_release_id
        );
        assert_eq!(
            executions.begins[1].policy_release_id,
            Some(b_ids.policy_release_id)
        );
        drop(executions);

        let calls = fixture.calls.lock().expect("calls");
        assert_eq!(calls.len(), 2);
        assert_ne!(calls[0].base_url.as_str(), calls[1].base_url.as_str());
    }

    #[tokio::test]
    async fn missing_tenant_policy_denies_without_inheriting_default_policy() {
        let group_d = Uuid::from_u128(0xd102);
        let group_b = Uuid::from_u128(0xb102);
        let (default_part, default_ids) = tenant_mcp_part(
            "default",
            0x930_000,
            MCP_TEST_SERVICE_NAME,
            "https://default-erp.example.test",
        );
        let (tenant_b_part, _b_ids) = tenant_mcp_part(
            "tenant-b",
            0x940_000,
            MCP_TEST_SERVICE_NAME,
            "https://tenant-b-erp.example.test",
        );
        let policy_d = allow_tenant_policy(&default_ids, group_d);
        let mut data = merge_mcp_parts(default_part, tenant_b_part);
        data.mcp.policies.insert("default".to_owned(), policy_d);

        let fixture = fixture_from_snapshot(data, success_response(), false).await;
        // Even with the group that default's policy allows, tenant-b has no policy -> deny.
        let b_principal = principal_in_tenant("tenant-b", vec![group_d, group_b]);
        assert_eq!(
            fixture
                .service
                .authorize_service(&b_principal.user, MCP_TEST_SERVICE_NAME)
                .await
                .err(),
            Some(McpError::Denied)
        );
        assert_eq!(
            fixture
                .service
                .list_tools(&b_principal.user, MCP_TEST_SERVICE_NAME)
                .await
                .err(),
            Some(McpError::Denied)
        );
        assert_eq!(
            fixture
                .service
                .invoke(
                    &b_principal,
                    "req-no-policy".to_owned(),
                    MCP_TEST_SERVICE_NAME,
                    "invoice.query",
                    &arguments(json!({"id": 1})),
                )
                .await
                .err(),
            Some(McpError::Denied)
        );
        assert!(fixture.calls.lock().expect("calls").is_empty());
        assert!(
            fixture
                .executions
                .lock()
                .expect("executions")
                .begins
                .is_empty()
        );

        let default_principal = principal_in_tenant("default", vec![group_d]);
        fixture
            .service
            .authorize_service(&default_principal.user, MCP_TEST_SERVICE_NAME)
            .await
            .expect("default still has its own policy");
    }

    #[tokio::test]
    async fn services_from_another_tenant_are_unavailable_not_resolved_cross_tenant() {
        let group_d = Uuid::from_u128(0xd103);
        let group_b = Uuid::from_u128(0xb103);
        let (default_part, default_ids) = tenant_mcp_part(
            "default",
            0x950_000,
            MCP_TEST_SERVICE_NAME,
            "https://default-erp.example.test",
        );
        let (tenant_b_part, b_ids) = tenant_mcp_part(
            "tenant-b",
            0x960_000,
            "b-only-service",
            "https://tenant-b-erp.example.test",
        );
        let policy_d = allow_tenant_policy(&default_ids, group_d);
        let policy_b = allow_tenant_policy(&b_ids, group_b);
        let mut data = merge_mcp_parts(default_part, tenant_b_part);
        data.mcp.policies.insert("default".to_owned(), policy_d);
        data.mcp.policies.insert("tenant-b".to_owned(), policy_b);

        let fixture = fixture_from_snapshot(data, success_response(), false).await;
        let default_principal = principal_in_tenant("default", vec![group_d]);
        assert_eq!(
            fixture
                .service
                .authorize_service(&default_principal.user, "b-only-service")
                .await
                .err(),
            Some(McpError::ToolUnavailable)
        );

        // B does not expose "erp" itself, so B cannot reach default's "erp".
        let b_principal = principal_in_tenant("tenant-b", vec![group_b]);
        assert_eq!(
            fixture
                .service
                .authorize_service(&b_principal.user, MCP_TEST_SERVICE_NAME)
                .await
                .err(),
            Some(McpError::ToolUnavailable)
        );
        assert_eq!(
            fixture
                .service
                .invoke(
                    &b_principal,
                    "req-other-svc".to_owned(),
                    MCP_TEST_SERVICE_NAME,
                    "invoice.query",
                    &arguments(json!({"id": 1})),
                )
                .await
                .err(),
            Some(McpError::ToolUnavailable)
        );
        assert!(fixture.calls.lock().expect("calls").is_empty());
    }

    #[tokio::test]
    async fn declared_empty_tenant_is_tool_unavailable_while_unknown_tenant_is_unavailable() {
        let group_d = Uuid::from_u128(0xd104);
        let (mut default_part, default_ids) = tenant_mcp_part(
            "default",
            0x970_000,
            MCP_TEST_SERVICE_NAME,
            "https://default-erp.example.test",
        );
        let policy_d = allow_tenant_policy(&default_ids, group_d);
        default_part
            .mcp
            .policies
            .insert("default".to_owned(), policy_d);
        default_part.tenants.push("tenant-empty".to_owned());

        let fixture = fixture_from_snapshot(default_part, success_response(), false).await;
        let empty_principal = principal_in_tenant("tenant-empty", vec![group_d]);
        assert_eq!(
            fixture
                .service
                .authorize_service(&empty_principal.user, MCP_TEST_SERVICE_NAME)
                .await
                .err(),
            Some(McpError::ToolUnavailable)
        );
        assert_eq!(
            fixture
                .service
                .invoke(
                    &empty_principal,
                    "req-empty".to_owned(),
                    MCP_TEST_SERVICE_NAME,
                    "invoice.query",
                    &arguments(json!({"id": 1})),
                )
                .await
                .err(),
            Some(McpError::ToolUnavailable)
        );

        let undeclared = principal_in_tenant("tenant-not-in-loader", vec![group_d]);
        assert_eq!(
            fixture
                .service
                .authorize_service(&undeclared.user, MCP_TEST_SERVICE_NAME)
                .await
                .err(),
            Some(McpError::SnapshotUnavailable)
        );
        assert!(fixture.calls.lock().expect("calls").is_empty());
        assert!(
            fixture
                .executions
                .lock()
                .expect("executions")
                .begins
                .is_empty()
        );
    }

    #[tokio::test]
    async fn disabled_tenant_b_assets_do_not_disable_same_named_default_service() {
        let group_d = Uuid::from_u128(0xd105);
        let group_b = Uuid::from_u128(0xb105);
        let (default_part, default_ids) = tenant_mcp_part(
            "default",
            0x980_000,
            MCP_TEST_SERVICE_NAME,
            "https://default-erp.example.test",
        );
        let (tenant_b_part, b_ids) = tenant_mcp_part(
            "tenant-b",
            0x990_000,
            MCP_TEST_SERVICE_NAME,
            "https://tenant-b-erp.example.test",
        );
        let policy_d = allow_tenant_policy(&default_ids, group_d);
        let policy_b = allow_tenant_policy(&b_ids, group_b);
        let mut data = merge_mcp_parts(default_part, tenant_b_part);
        data.mcp.policies.insert("default".to_owned(), policy_d);
        data.mcp.policies.insert("tenant-b".to_owned(), policy_b);

        let mut disabled_tool = data.clone();
        disabled_tool
            .mcp
            .tools
            .iter_mut()
            .find(|tool| tool.tenant == "tenant-b")
            .expect("tenant-b tool")
            .disabled = true;
        let tool_fixture = fixture_from_snapshot(disabled_tool, success_response(), false).await;
        let default_principal = principal_in_tenant("default", vec![group_d]);
        let b_principal = principal_in_tenant("tenant-b", vec![group_b]);
        assert!(
            tool_fixture
                .service
                .list_tools(&b_principal.user, MCP_TEST_SERVICE_NAME)
                .await
                .expect("b list")
                .is_empty()
        );
        assert_eq!(
            tool_fixture
                .service
                .invoke(
                    &b_principal,
                    "req-b-tool".to_owned(),
                    MCP_TEST_SERVICE_NAME,
                    "invoice.query",
                    &arguments(json!({"id": 1})),
                )
                .await
                .err(),
            Some(McpError::ToolUnavailable)
        );
        assert_eq!(
            tool_fixture
                .service
                .list_tools(&default_principal.user, MCP_TEST_SERVICE_NAME)
                .await
                .expect("default list")
                .len(),
            1
        );

        let mut disabled_service = data;
        disabled_service
            .mcp
            .services
            .iter_mut()
            .find(|service| service.tenant == "tenant-b")
            .expect("tenant-b service")
            .disabled = true;
        let service_fixture =
            fixture_from_snapshot(disabled_service, success_response(), false).await;
        assert_eq!(
            service_fixture
                .service
                .authorize_service(&b_principal.user, MCP_TEST_SERVICE_NAME)
                .await
                .err(),
            Some(McpError::ToolUnavailable)
        );
        service_fixture
            .service
            .authorize_service(&default_principal.user, MCP_TEST_SERVICE_NAME)
            .await
            .expect("default service unaffected by tenant-b disable");
    }
}
