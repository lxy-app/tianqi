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
        snapshot::AssetSnapshot,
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
        let snapshot = self.snapshot.current().map_err(map_snapshot_error)?;
        let mcp = snapshot.mcp();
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
        let snapshot = self.snapshot.current().map_err(map_snapshot_error)?;
        let mcp = snapshot.mcp();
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
        let snapshot = self.snapshot.current().map_err(map_snapshot_error)?;
        let target = resolve_tool(&snapshot, &principal.user, service_name, tool_name)?;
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
    snapshot: &AssetSnapshot,
    user: &User,
    service_name: &str,
    public_name: &str,
) -> Result<ResolvedTool, McpError> {
    let mcp = snapshot.mcp();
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
}
