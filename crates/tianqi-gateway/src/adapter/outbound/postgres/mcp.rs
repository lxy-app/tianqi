use std::collections::{BTreeMap, BTreeSet};

use async_trait::async_trait;
use serde_json::Value;
use sqlx::{FromRow, PgConnection, Postgres, Transaction};
use time::OffsetDateTime;
use uuid::Uuid;

use super::{NewAuditEvent, PostgresStore, insert_audit_event_for_tenant};
use crate::{
    application::asset::AssetApplicationError,
    application::mcp::{
        BeginMcpExecution, FinishMcpExecution, McpControlStore, McpError, McpExecutionStore,
        McpPolicyReleaseView, McpRestApiView, McpRestOperationView, McpServiceVersionView,
        McpServiceView, McpToolExposureInput, McpToolExposureView, McpToolVersionView, McpToolView,
    },
    domain::{
        execution::McpExecutionStatus,
        mcp::{
            McpHttpMethod, McpInputSchema, McpPathTemplate, McpRestBaseUrl,
            McpRestOperationDefinition, McpRiskLevel, McpToolEffect, McpToolVersionDefinition,
            validate_mcp_name,
        },
        policy::{
            McpAction, McpPolicyEffect, McpPolicyRelease, McpPolicyRule, validate_policy_rules,
        },
        snapshot::{
            McpSnapshotData, McpSnapshotExposure, McpSnapshotOperation, McpSnapshotRestApi,
            McpSnapshotService, McpSnapshotServiceRelease, McpSnapshotTool, McpSnapshotToolVersion,
        },
    },
};

const MAX_SERVICE_TOOLS: usize = 100;
const MAX_POLICY_RULES: usize = 1000;

type PgTransaction = Transaction<'static, Postgres>;

#[derive(FromRow)]
struct RestApiRow {
    id: Uuid,
    name: String,
    base_url: String,
    disabled_at: Option<OffsetDateTime>,
    created_at: OffsetDateTime,
    updated_at: OffsetDateTime,
}

#[derive(FromRow)]
struct OperationRow {
    id: Uuid,
    rest_api_id: Uuid,
    name: String,
    method: String,
    path_template: String,
    query_parameters: Vec<String>,
    disabled_at: Option<OffsetDateTime>,
    created_at: OffsetDateTime,
}

#[derive(FromRow)]
struct ToolRow {
    id: Uuid,
    name: String,
    disabled_at: Option<OffsetDateTime>,
    created_at: OffsetDateTime,
    updated_at: OffsetDateTime,
}

#[derive(FromRow)]
struct ToolVersionRow {
    id: Uuid,
    tool_id: Uuid,
    version: i32,
    description: Option<String>,
    input_schema: String,
    effect: String,
    risk_level: String,
    rest_operation_id: Uuid,
    timeout_seconds: i32,
    created_at: OffsetDateTime,
    published_at: Option<OffsetDateTime>,
}

#[derive(FromRow)]
struct ServiceRow {
    id: Uuid,
    name: String,
    current_release_id: Option<Uuid>,
    disabled_at: Option<OffsetDateTime>,
    created_at: OffsetDateTime,
    updated_at: OffsetDateTime,
}

#[derive(FromRow)]
struct ServiceVersionRow {
    id: Uuid,
    service_id: Uuid,
    version: i32,
    created_at: OffsetDateTime,
    published_at: Option<OffsetDateTime>,
    retired_at: Option<OffsetDateTime>,
}

#[derive(FromRow)]
struct ExposureRow {
    tool_id: Uuid,
    tool_version_id: Uuid,
    public_name: String,
    position: i32,
}

#[derive(FromRow)]
struct PolicyReleaseRow {
    id: Uuid,
    version: i64,
    published_at: OffsetDateTime,
}

#[derive(FromRow)]
struct PolicyRuleRow {
    group_id: Uuid,
    service_id: Uuid,
    tool_version_id: Option<Uuid>,
    action: String,
    effect: String,
}

#[derive(FromRow)]
struct SnapshotRestApiRow {
    id: Uuid,
    tenant: String,
    name: String,
    base_url: String,
    disabled_at: Option<OffsetDateTime>,
}

#[derive(FromRow)]
struct SnapshotToolRow {
    id: Uuid,
    tenant: String,
    name: String,
    disabled_at: Option<OffsetDateTime>,
}

#[derive(FromRow)]
struct SnapshotServiceRow {
    id: Uuid,
    tenant: String,
    name: String,
    current_release_id: Option<Uuid>,
    disabled_at: Option<OffsetDateTime>,
}

#[derive(Clone)]
struct StoredOperation {
    id: Uuid,
    rest_api_id: Uuid,
    definition: McpRestOperationDefinition,
    disabled: bool,
    created_at: OffsetDateTime,
}

impl StoredOperation {
    fn view(&self) -> McpRestOperationView {
        McpRestOperationView {
            id: self.id,
            rest_api_id: self.rest_api_id,
            name: self.definition.name.clone(),
            method: self.definition.method,
            path_template: self.definition.path_template.clone(),
            query_parameters: self.definition.query_parameters.clone(),
            disabled: self.disabled,
            created_at: self.created_at,
        }
    }
}

#[derive(Clone)]
struct StoredToolVersion {
    id: Uuid,
    tool_id: Uuid,
    version: u32,
    description: Option<String>,
    input_schema: McpInputSchema,
    effect: McpToolEffect,
    risk_level: McpRiskLevel,
    rest_operation_id: Uuid,
    timeout_seconds: u32,
    created_at: OffsetDateTime,
    published_at: Option<OffsetDateTime>,
}

impl StoredToolVersion {
    fn definition(&self) -> McpToolVersionDefinition {
        McpToolVersionDefinition {
            description: self.description.clone(),
            input_schema: self.input_schema.clone(),
            effect: self.effect,
            risk_level: self.risk_level,
            rest_operation_id: self.rest_operation_id,
            timeout_seconds: self.timeout_seconds,
        }
    }

    fn view(&self) -> McpToolVersionView {
        McpToolVersionView {
            id: self.id,
            tool_id: self.tool_id,
            version: self.version,
            description: self.description.clone(),
            input_schema: self.input_schema.clone(),
            effect: self.effect,
            risk_level: self.risk_level,
            rest_operation_id: self.rest_operation_id,
            timeout_seconds: self.timeout_seconds,
            created_at: self.created_at,
            published_at: self.published_at,
        }
    }
}

fn is_constraint_violation(error: &sqlx::Error, constraint: &str) -> bool {
    error
        .as_database_error()
        .is_some_and(|database| database.constraint() == Some(constraint))
}

fn parse_operation(row: OperationRow) -> Result<StoredOperation, McpError> {
    let method = McpHttpMethod::from_str(&row.method).ok_or(McpError::StoreUnavailable)?;
    let path_template =
        McpPathTemplate::parse(&row.path_template).map_err(|_| McpError::StoreUnavailable)?;
    let definition = McpRestOperationDefinition {
        name: row.name,
        method,
        path_template,
        query_parameters: row.query_parameters,
    };
    definition
        .validate()
        .map_err(|_| McpError::StoreUnavailable)?;
    Ok(StoredOperation {
        id: row.id,
        rest_api_id: row.rest_api_id,
        definition,
        disabled: row.disabled_at.is_some(),
        created_at: row.created_at,
    })
}

fn parse_tool_version(row: ToolVersionRow) -> Result<StoredToolVersion, McpError> {
    let version = u32::try_from(row.version).map_err(|_| McpError::StoreUnavailable)?;
    let timeout_seconds =
        u32::try_from(row.timeout_seconds).map_err(|_| McpError::StoreUnavailable)?;
    let schema_value: Value =
        serde_json::from_str(&row.input_schema).map_err(|_| McpError::StoreUnavailable)?;
    let input_schema =
        McpInputSchema::parse(schema_value).map_err(|_| McpError::StoreUnavailable)?;
    let effect = McpToolEffect::from_str(&row.effect).ok_or(McpError::StoreUnavailable)?;
    let risk_level = McpRiskLevel::from_str(&row.risk_level).ok_or(McpError::StoreUnavailable)?;
    let description = row.description;
    let definition = McpToolVersionDefinition {
        description: description.clone(),
        input_schema: input_schema.clone(),
        effect,
        risk_level,
        rest_operation_id: row.rest_operation_id,
        timeout_seconds,
    };
    definition
        .validate()
        .map_err(|_| McpError::StoreUnavailable)?;
    Ok(StoredToolVersion {
        id: row.id,
        tool_id: row.tool_id,
        version,
        description,
        input_schema,
        effect,
        risk_level,
        rest_operation_id: row.rest_operation_id,
        timeout_seconds,
        created_at: row.created_at,
        published_at: row.published_at,
    })
}

fn parse_policy_rule(row: PolicyRuleRow) -> Result<McpPolicyRule, McpError> {
    let action = McpAction::from_str(&row.action).ok_or(McpError::StoreUnavailable)?;
    let effect = McpPolicyEffect::from_str(&row.effect).ok_or(McpError::StoreUnavailable)?;
    let rule = McpPolicyRule {
        group_id: row.group_id,
        service_id: row.service_id,
        tool_version_id: row.tool_version_id,
        action,
        effect,
    };
    rule.validate().map_err(|_| McpError::StoreUnavailable)?;
    Ok(rule)
}

async fn fetch_operation(
    connection: &mut PgConnection,
    operation_id: Uuid,
) -> Result<Option<StoredOperation>, McpError> {
    let row = sqlx::query_as::<_, OperationRow>(
        "SELECT id, rest_api_id, name, method, path_template, query_parameters,
                disabled_at, created_at
         FROM mcp_rest_operations WHERE id = $1",
    )
    .bind(operation_id)
    .fetch_optional(&mut *connection)
    .await
    .map_err(|_| McpError::StoreUnavailable)?;
    row.map(parse_operation).transpose()
}

async fn fetch_tool_version_by_id(
    connection: &mut PgConnection,
    tool_version_id: Uuid,
) -> Result<Option<StoredToolVersion>, McpError> {
    let row = sqlx::query_as::<_, ToolVersionRow>(
        "SELECT id, tool_id, version, description, input_schema::text AS input_schema,
                effect, risk_level, rest_operation_id, timeout_seconds, created_at, published_at
         FROM mcp_tool_versions WHERE id = $1",
    )
    .bind(tool_version_id)
    .fetch_optional(&mut *connection)
    .await
    .map_err(|_| McpError::StoreUnavailable)?;
    row.map(parse_tool_version).transpose()
}

async fn fetch_operation_for_tool_version(
    connection: &mut PgConnection,
    operation_id: Uuid,
) -> Result<(StoredOperation, Uuid, bool), McpError> {
    let operation = fetch_operation(connection, operation_id)
        .await?
        .ok_or(McpError::NotFound)?;
    let api = sqlx::query_as::<_, (Uuid, Option<OffsetDateTime>)>(
        "SELECT tenant_id, disabled_at FROM mcp_rest_apis WHERE id = $1",
    )
    .bind(operation.rest_api_id)
    .fetch_optional(&mut *connection)
    .await
    .map_err(|_| McpError::StoreUnavailable)?
    .ok_or(McpError::StoreUnavailable)?;
    Ok((operation, api.0, api.1.is_some()))
}

async fn validate_operation_and_api(
    connection: &mut PgConnection,
    definition: &McpToolVersionDefinition,
    expected_tenant_id: Uuid,
) -> Result<(), McpError> {
    let (operation, api_tenant_id, api_disabled) =
        fetch_operation_for_tool_version(connection, definition.rest_operation_id).await?;
    if api_tenant_id != expected_tenant_id {
        return Err(McpError::InvalidInput);
    }
    if operation.disabled || api_disabled {
        return Err(McpError::Conflict);
    }
    operation
        .definition
        .validate_binding(&definition.input_schema)
        .map_err(McpError::InvalidDefinition)?;
    Ok(())
}

async fn lock_tool(
    connection: &mut PgConnection,
    tool_id: Uuid,
) -> Result<Option<(Uuid, bool)>, McpError> {
    let row = sqlx::query_as::<_, (Uuid, Option<OffsetDateTime>)>(
        "SELECT tenant_id, disabled_at FROM mcp_tools WHERE id = $1 FOR UPDATE",
    )
    .bind(tool_id)
    .fetch_optional(&mut *connection)
    .await
    .map_err(|_| McpError::StoreUnavailable)?;
    Ok(row.map(|(tenant_id, disabled_at)| (tenant_id, disabled_at.is_some())))
}

async fn load_rest_api_view(
    connection: &mut PgConnection,
    rest_api_id: Uuid,
) -> Result<McpRestApiView, McpError> {
    let row = sqlx::query_as::<_, RestApiRow>(
        "SELECT id, name, base_url, disabled_at, created_at, updated_at
         FROM mcp_rest_apis WHERE id = $1",
    )
    .bind(rest_api_id)
    .fetch_optional(&mut *connection)
    .await
    .map_err(|_| McpError::StoreUnavailable)?
    .ok_or(McpError::NotFound)?;
    let base_url = McpRestBaseUrl::parse(&row.base_url).map_err(|_| McpError::StoreUnavailable)?;
    let operations = sqlx::query_as::<_, OperationRow>(
        "SELECT id, rest_api_id, name, method, path_template, query_parameters,
                disabled_at, created_at
         FROM mcp_rest_operations WHERE rest_api_id = $1 ORDER BY created_at, id",
    )
    .bind(rest_api_id)
    .fetch_all(&mut *connection)
    .await
    .map_err(|_| McpError::StoreUnavailable)?
    .into_iter()
    .map(parse_operation)
    .map(|operation| operation.map(|operation| operation.view()))
    .collect::<Result<Vec<_>, _>>()?;
    Ok(McpRestApiView {
        id: row.id,
        name: row.name,
        base_url,
        disabled: row.disabled_at.is_some(),
        created_at: row.created_at,
        updated_at: row.updated_at,
        operations,
    })
}

async fn load_tool_view(
    connection: &mut PgConnection,
    tool_id: Uuid,
) -> Result<McpToolView, McpError> {
    let row = sqlx::query_as::<_, ToolRow>(
        "SELECT id, name, disabled_at, created_at, updated_at
         FROM mcp_tools WHERE id = $1",
    )
    .bind(tool_id)
    .fetch_optional(&mut *connection)
    .await
    .map_err(|_| McpError::StoreUnavailable)?
    .ok_or(McpError::NotFound)?;
    let versions = sqlx::query_as::<_, ToolVersionRow>(
        "SELECT id, tool_id, version, description, input_schema::text AS input_schema,
                effect, risk_level, rest_operation_id, timeout_seconds, created_at, published_at
         FROM mcp_tool_versions WHERE tool_id = $1 ORDER BY version DESC",
    )
    .bind(tool_id)
    .fetch_all(&mut *connection)
    .await
    .map_err(|_| McpError::StoreUnavailable)?
    .into_iter()
    .map(parse_tool_version)
    .map(|version| version.map(|version| version.view()))
    .collect::<Result<Vec<_>, _>>()?;
    Ok(McpToolView {
        id: row.id,
        name: row.name,
        disabled: row.disabled_at.is_some(),
        created_at: row.created_at,
        updated_at: row.updated_at,
        versions,
    })
}

async fn load_exposures(
    connection: &mut PgConnection,
    service_version_id: Uuid,
) -> Result<Vec<McpToolExposureView>, McpError> {
    let rows = sqlx::query_as::<_, ExposureRow>(
        "SELECT tool_id, tool_version_id, public_name, position
         FROM mcp_service_tool_exposures
         WHERE service_version_id = $1 ORDER BY position",
    )
    .bind(service_version_id)
    .fetch_all(&mut *connection)
    .await
    .map_err(|_| McpError::StoreUnavailable)?;
    rows.into_iter()
        .map(|row| {
            let position = u32::try_from(row.position).map_err(|_| McpError::StoreUnavailable)?;
            Ok(McpToolExposureView {
                tool_id: row.tool_id,
                tool_version_id: row.tool_version_id,
                public_name: row.public_name,
                position,
            })
        })
        .collect()
}

async fn load_service_version_view(
    connection: &mut PgConnection,
    service_version_id: Uuid,
) -> Result<McpServiceVersionView, McpError> {
    let row = sqlx::query_as::<_, ServiceVersionRow>(
        "SELECT id, service_id, version, created_at, published_at, retired_at
         FROM mcp_service_versions WHERE id = $1",
    )
    .bind(service_version_id)
    .fetch_optional(&mut *connection)
    .await
    .map_err(|_| McpError::StoreUnavailable)?
    .ok_or(McpError::NotFound)?;
    let version = u32::try_from(row.version).map_err(|_| McpError::StoreUnavailable)?;
    let exposures = load_exposures(connection, service_version_id).await?;
    Ok(McpServiceVersionView {
        id: row.id,
        service_id: row.service_id,
        version,
        created_at: row.created_at,
        published_at: row.published_at,
        retired_at: row.retired_at,
        exposures,
    })
}

async fn load_service_view(
    connection: &mut PgConnection,
    service_id: Uuid,
) -> Result<McpServiceView, McpError> {
    let row = sqlx::query_as::<_, ServiceRow>(
        "SELECT id, name, current_release_id, disabled_at, created_at, updated_at
         FROM mcp_services WHERE id = $1",
    )
    .bind(service_id)
    .fetch_optional(&mut *connection)
    .await
    .map_err(|_| McpError::StoreUnavailable)?
    .ok_or(McpError::NotFound)?;
    let version_rows = sqlx::query_as::<_, ServiceVersionRow>(
        "SELECT id, service_id, version, created_at, published_at, retired_at
         FROM mcp_service_versions WHERE service_id = $1 ORDER BY version DESC",
    )
    .bind(service_id)
    .fetch_all(&mut *connection)
    .await
    .map_err(|_| McpError::StoreUnavailable)?;
    let mut versions = Vec::with_capacity(version_rows.len());
    for row in version_rows {
        let version = u32::try_from(row.version).map_err(|_| McpError::StoreUnavailable)?;
        let exposures = load_exposures(connection, row.id).await?;
        versions.push(McpServiceVersionView {
            id: row.id,
            service_id: row.service_id,
            version,
            created_at: row.created_at,
            published_at: row.published_at,
            retired_at: row.retired_at,
            exposures,
        });
    }
    Ok(McpServiceView {
        id: row.id,
        name: row.name,
        disabled: row.disabled_at.is_some(),
        current_release_id: row.current_release_id,
        created_at: row.created_at,
        updated_at: row.updated_at,
        versions,
    })
}

async fn load_policy_release_view(
    connection: &mut PgConnection,
    release_id: Uuid,
) -> Result<McpPolicyReleaseView, McpError> {
    let row = sqlx::query_as::<_, PolicyReleaseRow>(
        "SELECT id, version, published_at FROM mcp_policy_releases WHERE id = $1",
    )
    .bind(release_id)
    .fetch_optional(&mut *connection)
    .await
    .map_err(|_| McpError::StoreUnavailable)?
    .ok_or(McpError::StoreUnavailable)?;
    let version = u64::try_from(row.version).map_err(|_| McpError::StoreUnavailable)?;
    let rules = sqlx::query_as::<_, PolicyRuleRow>(
        "SELECT group_id, service_id, tool_version_id, action, effect
         FROM mcp_policy_rules WHERE release_id = $1
         ORDER BY group_id, service_id, action, tool_version_id",
    )
    .bind(release_id)
    .fetch_all(&mut *connection)
    .await
    .map_err(|_| McpError::StoreUnavailable)?
    .into_iter()
    .map(parse_policy_rule)
    .collect::<Result<Vec<_>, _>>()?;
    validate_policy_rules(&rules).map_err(|_| McpError::StoreUnavailable)?;
    Ok(McpPolicyReleaseView {
        id: row.id,
        version,
        published_at: row.published_at,
        rules,
    })
}

async fn audit(
    connection: &mut PgConnection,
    actor_user_id: Uuid,
    request_id: &str,
    event_type: &'static str,
    tenant_id: Uuid,
    occurred_at: OffsetDateTime,
    mut details: BTreeMap<String, Value>,
) -> Result<(), McpError> {
    details.insert("actor_user_id".to_owned(), actor_user_id.to_string().into());
    details.insert("request_id".to_owned(), request_id.to_owned().into());
    insert_audit_event_for_tenant(
        &mut *connection,
        NewAuditEvent {
            event_type,
            actor_user_id: Some(actor_user_id),
            subject_user_id: None,
            result: "success",
            request_id: request_id.to_owned(),
            occurred_at,
            details,
        },
        tenant_id,
    )
    .await
    .map_err(|_| McpError::StoreUnavailable)
}

async fn advance_revision(connection: &mut PgConnection) -> Result<(), McpError> {
    sqlx::query("UPDATE asset_change_state SET revision = revision + 1 WHERE singleton = true")
        .execute(&mut *connection)
        .await
        .map_err(|_| McpError::StoreUnavailable)?;
    Ok(())
}

fn audit_details(id_name: &str, id: Uuid, name: Option<&str>) -> BTreeMap<String, Value> {
    let mut details = BTreeMap::new();
    details.insert(id_name.to_owned(), id.to_string().into());
    if let Some(name) = name {
        details.insert("name".to_owned(), name.to_owned().into());
    }
    details
}

async fn default_tenant_id(connection: &mut PgConnection) -> Result<Uuid, McpError> {
    sqlx::query_scalar::<_, Uuid>("SELECT id FROM tenants WHERE slug = 'default'")
        .fetch_optional(&mut *connection)
        .await
        .map_err(|_| McpError::StoreUnavailable)?
        .ok_or(McpError::StoreUnavailable)
}

async fn target_tenant_id(
    connection: &mut PgConnection,
    tenant_id: Option<Uuid>,
    require_active: bool,
) -> Result<Uuid, McpError> {
    match tenant_id {
        None => default_tenant_id(connection).await,
        Some(tenant_id) => {
            let found = if require_active {
                sqlx::query_scalar::<_, Uuid>(
                    "SELECT id FROM tenants
                     WHERE id = $1 AND status = 'active' AND disabled_at IS NULL",
                )
                .bind(tenant_id)
                .fetch_optional(&mut *connection)
                .await
            } else {
                sqlx::query_scalar::<_, Uuid>("SELECT id FROM tenants WHERE id = $1")
                    .bind(tenant_id)
                    .fetch_optional(&mut *connection)
                    .await
            };
            found
                .map_err(|_| McpError::StoreUnavailable)?
                .ok_or(McpError::NotFound)
        }
    }
}

async fn begin_mcp_transaction(store: &PostgresStore) -> Result<PgTransaction, McpError> {
    store
        .pool
        .begin()
        .await
        .map_err(|_| McpError::StoreUnavailable)
}

async fn commit(transaction: PgTransaction) -> Result<(), McpError> {
    transaction
        .commit()
        .await
        .map_err(|_| McpError::StoreUnavailable)
}

/// Loads the MCP portion of the complete runtime snapshot inside the caller's
/// read-only, repeatable-read transaction.
pub(super) async fn load_mcp_snapshot(
    connection: &mut PgConnection,
) -> Result<McpSnapshotData, AssetApplicationError> {
    let rest_api_rows = sqlx::query_as::<_, SnapshotRestApiRow>(
        "SELECT api.id, tenant.slug AS tenant, api.name, api.base_url, api.disabled_at
         FROM mcp_rest_apis api
         JOIN tenants tenant ON tenant.id = api.tenant_id
         ORDER BY api.id",
    )
    .fetch_all(&mut *connection)
    .await
    .map_err(|_| AssetApplicationError::StoreUnavailable)?;
    let mut rest_apis = Vec::with_capacity(rest_api_rows.len());
    for row in rest_api_rows {
        let base_url = McpRestBaseUrl::parse(&row.base_url)
            .map_err(|_| AssetApplicationError::StoreUnavailable)?;
        rest_apis.push(McpSnapshotRestApi {
            id: row.id,
            tenant: row.tenant,
            name: row.name,
            base_url,
            disabled: row.disabled_at.is_some(),
        });
    }

    let operation_rows = sqlx::query_as::<_, OperationRow>(
        "SELECT id, rest_api_id, name, method, path_template, query_parameters,
                disabled_at, created_at
         FROM mcp_rest_operations ORDER BY id",
    )
    .fetch_all(&mut *connection)
    .await
    .map_err(|_| AssetApplicationError::StoreUnavailable)?;
    let mut operations = Vec::with_capacity(operation_rows.len());
    for row in operation_rows {
        let operation =
            parse_operation(row).map_err(|_| AssetApplicationError::StoreUnavailable)?;
        operations.push(McpSnapshotOperation {
            id: operation.id,
            rest_api_id: operation.rest_api_id,
            definition: operation.definition,
            disabled: operation.disabled,
        });
    }

    let tool_rows = sqlx::query_as::<_, SnapshotToolRow>(
        "SELECT tool.id, tenant.slug AS tenant, tool.name, tool.disabled_at
         FROM mcp_tools tool
         JOIN tenants tenant ON tenant.id = tool.tenant_id
         ORDER BY tool.id",
    )
    .fetch_all(&mut *connection)
    .await
    .map_err(|_| AssetApplicationError::StoreUnavailable)?;
    let tools = tool_rows
        .into_iter()
        .map(|row| McpSnapshotTool {
            id: row.id,
            tenant: row.tenant,
            name: row.name,
            disabled: row.disabled_at.is_some(),
        })
        .collect();

    let version_rows = sqlx::query_as::<_, ToolVersionRow>(
        "SELECT id, tool_id, version, description, input_schema::text AS input_schema,
                effect, risk_level, rest_operation_id, timeout_seconds, created_at, published_at
         FROM mcp_tool_versions ORDER BY tool_id, version",
    )
    .fetch_all(&mut *connection)
    .await
    .map_err(|_| AssetApplicationError::StoreUnavailable)?;
    let mut tool_versions = Vec::with_capacity(version_rows.len());
    for row in version_rows {
        let stored =
            parse_tool_version(row).map_err(|_| AssetApplicationError::StoreUnavailable)?;
        let definition = stored.definition();
        tool_versions.push(McpSnapshotToolVersion {
            id: stored.id,
            tool_id: stored.tool_id,
            version: stored.version,
            definition,
            published: stored.published_at.is_some(),
        });
    }

    let service_rows = sqlx::query_as::<_, SnapshotServiceRow>(
        "SELECT service.id, tenant.slug AS tenant, service.name,
                service.current_release_id, service.disabled_at
         FROM mcp_services service
         JOIN tenants tenant ON tenant.id = service.tenant_id
         ORDER BY service.id",
    )
    .fetch_all(&mut *connection)
    .await
    .map_err(|_| AssetApplicationError::StoreUnavailable)?;
    let mut services = Vec::with_capacity(service_rows.len());
    for row in service_rows {
        let current_release = match row.current_release_id {
            Some(release_id) => {
                let version_row = sqlx::query_as::<_, (i32, Option<OffsetDateTime>)>(
                    "SELECT version, published_at
                     FROM mcp_service_versions
                     WHERE id = $1 AND service_id = $2",
                )
                .bind(release_id)
                .bind(row.id)
                .fetch_optional(&mut *connection)
                .await
                .map_err(|_| AssetApplicationError::StoreUnavailable)?
                .ok_or(AssetApplicationError::StoreUnavailable)?;
                let version = u32::try_from(version_row.0)
                    .map_err(|_| AssetApplicationError::StoreUnavailable)?;
                let exposures = load_exposures(&mut *connection, release_id)
                    .await
                    .map_err(|_| AssetApplicationError::StoreUnavailable)?
                    .into_iter()
                    .map(|exposure| McpSnapshotExposure {
                        public_name: exposure.public_name,
                        tool_id: exposure.tool_id,
                        tool_version_id: exposure.tool_version_id,
                    })
                    .collect();
                Some(McpSnapshotServiceRelease {
                    id: release_id,
                    version,
                    published: version_row.1.is_some(),
                    exposures,
                })
            }
            None => None,
        };
        services.push(McpSnapshotService {
            id: row.id,
            tenant: row.tenant,
            name: row.name,
            disabled: row.disabled_at.is_some(),
            current_release,
        });
    }

    let policy_rows = sqlx::query_as::<_, (String, Uuid)>(
        "SELECT tenant.slug, state.current_release_id
         FROM mcp_policy_state state
         JOIN tenants tenant ON tenant.id = state.tenant_id
         JOIN mcp_policy_releases release
           ON release.id = state.current_release_id
          AND release.tenant_id = state.tenant_id
         WHERE state.current_release_id IS NOT NULL
         ORDER BY tenant.slug",
    )
    .fetch_all(&mut *connection)
    .await
    .map_err(|_| AssetApplicationError::StoreUnavailable)?;

    let mut policies = BTreeMap::new();
    for (tenant_slug, release_id) in policy_rows {
        let view = load_policy_release_view(&mut *connection, release_id)
            .await
            .map_err(|_| AssetApplicationError::StoreUnavailable)?;
        if policies
            .insert(
                tenant_slug,
                McpPolicyRelease {
                    id: view.id,
                    version: view.version,
                    rules: view.rules,
                },
            )
            .is_some()
        {
            return Err(AssetApplicationError::StoreUnavailable);
        }
    }

    Ok(McpSnapshotData {
        rest_apis,
        operations,
        tools,
        tool_versions,
        services,
        policies,
    })
}

#[async_trait]
impl McpControlStore for PostgresStore {
    async fn list_rest_apis(
        &self,
        tenant_id: Option<Uuid>,
    ) -> Result<Vec<McpRestApiView>, McpError> {
        let mut connection = self
            .pool
            .acquire()
            .await
            .map_err(|_| McpError::StoreUnavailable)?;
        let tenant_id = match tenant_id {
            Some(tenant_id) => tenant_id,
            None => default_tenant_id(&mut connection).await?,
        };
        let ids = sqlx::query_scalar::<_, Uuid>(
            "SELECT id FROM mcp_rest_apis WHERE tenant_id = $1 ORDER BY lower(name), id",
        )
        .bind(tenant_id)
        .fetch_all(&mut *connection)
        .await
        .map_err(|_| McpError::StoreUnavailable)?;
        let mut views = Vec::with_capacity(ids.len());
        for id in ids {
            views.push(load_rest_api_view(&mut connection, id).await?);
        }
        Ok(views)
    }

    async fn create_rest_api(
        &self,
        actor_user_id: Uuid,
        request_id: String,
        name: String,
        base_url: McpRestBaseUrl,
        tenant_id: Option<Uuid>,
        now: OffsetDateTime,
    ) -> Result<McpRestApiView, McpError> {
        validate_mcp_name(&name).map_err(McpError::InvalidDefinition)?;
        let mut transaction = begin_mcp_transaction(self).await?;
        let tenant_id = target_tenant_id(&mut transaction, tenant_id, true).await?;
        let id = sqlx::query_scalar::<_, Uuid>(
            "INSERT INTO mcp_rest_apis (
                tenant_id, name, base_url, created_at, updated_at
             ) VALUES ($1, $2, $3, $4, $4)
             RETURNING id",
        )
        .bind(tenant_id)
        .bind(&name)
        .bind(base_url.as_str())
        .bind(now)
        .fetch_one(&mut *transaction)
        .await
        .map_err(|error| {
            if is_constraint_violation(&error, "mcp_rest_apis_name_idx") {
                McpError::NameConflict
            } else {
                McpError::StoreUnavailable
            }
        })?;
        let view = load_rest_api_view(&mut transaction, id).await?;
        audit(
            &mut transaction,
            actor_user_id,
            &request_id,
            "mcp.rest_api.create",
            tenant_id,
            now,
            audit_details("rest_api_id", id, Some(&name)),
        )
        .await?;
        advance_revision(&mut transaction).await?;
        commit(transaction).await?;
        Ok(view)
    }

    async fn disable_rest_api(
        &self,
        actor_user_id: Uuid,
        request_id: String,
        rest_api_id: Uuid,
        now: OffsetDateTime,
    ) -> Result<McpRestApiView, McpError> {
        let mut transaction = begin_mcp_transaction(self).await?;
        let (tenant_id, disabled_at) = sqlx::query_as::<_, (Uuid, Option<OffsetDateTime>)>(
            "SELECT tenant_id, disabled_at FROM mcp_rest_apis WHERE id = $1 FOR UPDATE",
        )
        .bind(rest_api_id)
        .fetch_optional(&mut *transaction)
        .await
        .map_err(|_| McpError::StoreUnavailable)?
        .ok_or(McpError::NotFound)?;
        if disabled_at.is_some() {
            let view = load_rest_api_view(&mut transaction, rest_api_id).await?;
            commit(transaction).await?;
            return Ok(view);
        }
        sqlx::query("UPDATE mcp_rest_apis SET disabled_at = $2, updated_at = $2 WHERE id = $1")
            .bind(rest_api_id)
            .bind(now)
            .execute(&mut *transaction)
            .await
            .map_err(|_| McpError::StoreUnavailable)?;
        let view = load_rest_api_view(&mut transaction, rest_api_id).await?;
        let mut details = audit_details("rest_api_id", rest_api_id, Some(&view.name));
        details.insert("disabled".to_owned(), true.into());
        audit(
            &mut transaction,
            actor_user_id,
            &request_id,
            "mcp.rest_api.disable",
            tenant_id,
            now,
            details,
        )
        .await?;
        advance_revision(&mut transaction).await?;
        commit(transaction).await?;
        Ok(view)
    }

    async fn enable_rest_api(
        &self,
        actor_user_id: Uuid,
        request_id: String,
        rest_api_id: Uuid,
        now: OffsetDateTime,
    ) -> Result<McpRestApiView, McpError> {
        let mut transaction = begin_mcp_transaction(self).await?;
        let (tenant_id, disabled_at) = sqlx::query_as::<_, (Uuid, Option<OffsetDateTime>)>(
            "SELECT tenant_id, disabled_at FROM mcp_rest_apis WHERE id = $1 FOR UPDATE",
        )
        .bind(rest_api_id)
        .fetch_optional(&mut *transaction)
        .await
        .map_err(|_| McpError::StoreUnavailable)?
        .ok_or(McpError::NotFound)?;
        if disabled_at.is_none() {
            let view = load_rest_api_view(&mut transaction, rest_api_id).await?;
            commit(transaction).await?;
            return Ok(view);
        }
        sqlx::query("UPDATE mcp_rest_apis SET disabled_at = NULL, updated_at = $2 WHERE id = $1")
            .bind(rest_api_id)
            .bind(now)
            .execute(&mut *transaction)
            .await
            .map_err(|_| McpError::StoreUnavailable)?;
        let view = load_rest_api_view(&mut transaction, rest_api_id).await?;
        let mut details = audit_details("rest_api_id", rest_api_id, Some(&view.name));
        details.insert("disabled".to_owned(), false.into());
        audit(
            &mut transaction,
            actor_user_id,
            &request_id,
            "mcp.rest_api.enable",
            tenant_id,
            now,
            details,
        )
        .await?;
        advance_revision(&mut transaction).await?;
        commit(transaction).await?;
        Ok(view)
    }

    async fn create_operation(
        &self,
        actor_user_id: Uuid,
        request_id: String,
        rest_api_id: Uuid,
        definition: McpRestOperationDefinition,
        now: OffsetDateTime,
    ) -> Result<McpRestOperationView, McpError> {
        definition.validate().map_err(McpError::InvalidDefinition)?;
        let mut transaction = begin_mcp_transaction(self).await?;
        let (tenant_id, disabled_at) = sqlx::query_as::<_, (Uuid, Option<OffsetDateTime>)>(
            "SELECT tenant_id, disabled_at FROM mcp_rest_apis WHERE id = $1 FOR UPDATE",
        )
        .bind(rest_api_id)
        .fetch_optional(&mut *transaction)
        .await
        .map_err(|_| McpError::StoreUnavailable)?
        .ok_or(McpError::NotFound)?;
        if disabled_at.is_some() {
            return Err(McpError::Conflict);
        }
        let id = sqlx::query_scalar::<_, Uuid>(
            "INSERT INTO mcp_rest_operations (
                rest_api_id, name, method, path_template, query_parameters, created_at
             ) VALUES ($1, $2, $3, $4, $5, $6)
             RETURNING id",
        )
        .bind(rest_api_id)
        .bind(&definition.name)
        .bind(definition.method.as_str())
        .bind(definition.path_template.as_str())
        .bind(&definition.query_parameters)
        .bind(now)
        .fetch_one(&mut *transaction)
        .await
        .map_err(|error| {
            if is_constraint_violation(&error, "mcp_rest_operations_name_idx") {
                McpError::NameConflict
            } else {
                McpError::StoreUnavailable
            }
        })?;
        let operation = StoredOperation {
            id,
            rest_api_id,
            definition: definition.clone(),
            disabled: false,
            created_at: now,
        };
        audit(
            &mut transaction,
            actor_user_id,
            &request_id,
            "mcp.rest_operation.create",
            tenant_id,
            now,
            audit_details("operation_id", id, Some(&definition.name)),
        )
        .await?;
        advance_revision(&mut transaction).await?;
        commit(transaction).await?;
        Ok(operation.view())
    }

    async fn list_tools(&self, tenant_id: Option<Uuid>) -> Result<Vec<McpToolView>, McpError> {
        let mut connection = self
            .pool
            .acquire()
            .await
            .map_err(|_| McpError::StoreUnavailable)?;
        let tenant_id = match tenant_id {
            Some(tenant_id) => tenant_id,
            None => default_tenant_id(&mut connection).await?,
        };
        let ids = sqlx::query_scalar::<_, Uuid>(
            "SELECT id FROM mcp_tools WHERE tenant_id = $1 ORDER BY lower(name), id",
        )
        .bind(tenant_id)
        .fetch_all(&mut *connection)
        .await
        .map_err(|_| McpError::StoreUnavailable)?;
        let mut views = Vec::with_capacity(ids.len());
        for id in ids {
            views.push(load_tool_view(&mut connection, id).await?);
        }
        Ok(views)
    }

    async fn create_tool(
        &self,
        actor_user_id: Uuid,
        request_id: String,
        name: String,
        tenant_id: Option<Uuid>,
        now: OffsetDateTime,
    ) -> Result<McpToolView, McpError> {
        validate_mcp_name(&name).map_err(McpError::InvalidDefinition)?;
        let mut transaction = begin_mcp_transaction(self).await?;
        let tenant_id = target_tenant_id(&mut transaction, tenant_id, true).await?;
        let id = sqlx::query_scalar::<_, Uuid>(
            "INSERT INTO mcp_tools (tenant_id, name, created_at, updated_at)
             VALUES ($1, $2, $3, $3)
             RETURNING id",
        )
        .bind(tenant_id)
        .bind(&name)
        .bind(now)
        .fetch_one(&mut *transaction)
        .await
        .map_err(|error| {
            if is_constraint_violation(&error, "mcp_tools_name_idx") {
                McpError::NameConflict
            } else {
                McpError::StoreUnavailable
            }
        })?;
        let view = load_tool_view(&mut transaction, id).await?;
        audit(
            &mut transaction,
            actor_user_id,
            &request_id,
            "mcp.tool.create",
            tenant_id,
            now,
            audit_details("tool_id", id, Some(&name)),
        )
        .await?;
        advance_revision(&mut transaction).await?;
        commit(transaction).await?;
        Ok(view)
    }

    async fn create_tool_version(
        &self,
        actor_user_id: Uuid,
        request_id: String,
        tool_id: Uuid,
        definition: McpToolVersionDefinition,
        now: OffsetDateTime,
    ) -> Result<McpToolVersionView, McpError> {
        definition.validate().map_err(McpError::InvalidDefinition)?;
        if !definition.effect.is_read_only() {
            return Err(McpError::Unsupported);
        }
        let mut transaction = begin_mcp_transaction(self).await?;
        let tenant_id = match lock_tool(&mut transaction, tool_id).await? {
            None => return Err(McpError::NotFound),
            Some((_, true)) => return Err(McpError::Conflict),
            Some((tenant_id, false)) => tenant_id,
        };
        validate_operation_and_api(&mut transaction, &definition, tenant_id).await?;
        let version = sqlx::query_scalar::<_, i32>(
            "SELECT COALESCE(MAX(version), 0) + 1
             FROM mcp_tool_versions WHERE tool_id = $1",
        )
        .bind(tool_id)
        .fetch_one(&mut *transaction)
        .await
        .map_err(|_| McpError::StoreUnavailable)?;
        let version = u32::try_from(version).map_err(|_| McpError::StoreUnavailable)?;
        let input_schema = serde_json::to_string(definition.input_schema.raw())
            .map_err(|_| McpError::StoreUnavailable)?;
        let id = sqlx::query_scalar::<_, Uuid>(
            "INSERT INTO mcp_tool_versions (
                tool_id, version, description, input_schema, effect, risk_level,
                rest_operation_id, timeout_seconds, created_at
             ) VALUES ($1, $2, $3, $4::jsonb, $5, $6, $7, $8, $9)
             RETURNING id",
        )
        .bind(tool_id)
        .bind(i32::try_from(version).map_err(|_| McpError::StoreUnavailable)?)
        .bind(&definition.description)
        .bind(input_schema)
        .bind(definition.effect.as_str())
        .bind(definition.risk_level.as_str())
        .bind(definition.rest_operation_id)
        .bind(i32::try_from(definition.timeout_seconds).map_err(|_| McpError::StoreUnavailable)?)
        .bind(now)
        .fetch_one(&mut *transaction)
        .await
        .map_err(|error| {
            if is_constraint_violation(&error, "mcp_tool_versions_tool_id_version_key") {
                McpError::Conflict
            } else {
                McpError::StoreUnavailable
            }
        })?;
        let view = McpToolVersionView {
            id,
            tool_id,
            version,
            description: definition.description.clone(),
            input_schema: definition.input_schema.clone(),
            effect: definition.effect,
            risk_level: definition.risk_level,
            rest_operation_id: definition.rest_operation_id,
            timeout_seconds: definition.timeout_seconds,
            created_at: now,
            published_at: None,
        };
        let mut details = audit_details("tool_id", tool_id, None);
        details.insert("tool_version_id".to_owned(), id.to_string().into());
        details.insert("version".to_owned(), version.into());
        details.insert("effect".to_owned(), definition.effect.as_str().into());
        details.insert(
            "risk_level".to_owned(),
            definition.risk_level.as_str().into(),
        );
        audit(
            &mut transaction,
            actor_user_id,
            &request_id,
            "mcp.tool_version.create",
            tenant_id,
            now,
            details,
        )
        .await?;
        advance_revision(&mut transaction).await?;
        commit(transaction).await?;
        Ok(view)
    }

    async fn publish_tool_version(
        &self,
        actor_user_id: Uuid,
        request_id: String,
        tool_id: Uuid,
        version: u32,
        now: OffsetDateTime,
    ) -> Result<McpToolView, McpError> {
        let mut transaction = begin_mcp_transaction(self).await?;
        let tenant_id = match lock_tool(&mut transaction, tool_id).await? {
            None => return Err(McpError::NotFound),
            Some((_, true)) => return Err(McpError::Conflict),
            Some((tenant_id, false)) => tenant_id,
        };
        let version_id = sqlx::query_scalar::<_, Uuid>(
            "SELECT id FROM mcp_tool_versions
             WHERE tool_id = $1 AND version = $2 FOR UPDATE",
        )
        .bind(tool_id)
        .bind(i32::try_from(version).map_err(|_| McpError::InvalidInput)?)
        .fetch_optional(&mut *transaction)
        .await
        .map_err(|_| McpError::StoreUnavailable)?
        .ok_or(McpError::NotFound)?;
        let stored = fetch_tool_version_by_id(&mut transaction, version_id)
            .await?
            .ok_or(McpError::StoreUnavailable)?;
        if stored.published_at.is_some() {
            let view = load_tool_view(&mut transaction, tool_id).await?;
            commit(transaction).await?;
            return Ok(view);
        }
        validate_operation_and_api(&mut transaction, &stored.definition(), tenant_id).await?;
        let updated = sqlx::query(
            "UPDATE mcp_tool_versions SET published_at = $2
             WHERE id = $1 AND published_at IS NULL",
        )
        .bind(version_id)
        .bind(now)
        .execute(&mut *transaction)
        .await
        .map_err(|_| McpError::StoreUnavailable)?
        .rows_affected();
        if updated != 1 {
            return Err(McpError::Conflict);
        }
        let view = load_tool_view(&mut transaction, tool_id).await?;
        let mut details = audit_details("tool_id", tool_id, Some(&view.name));
        details.insert("tool_version_id".to_owned(), version_id.to_string().into());
        details.insert("version".to_owned(), version.into());
        audit(
            &mut transaction,
            actor_user_id,
            &request_id,
            "mcp.tool_version.publish",
            tenant_id,
            now,
            details,
        )
        .await?;
        advance_revision(&mut transaction).await?;
        commit(transaction).await?;
        Ok(view)
    }

    async fn disable_tool(
        &self,
        actor_user_id: Uuid,
        request_id: String,
        tool_id: Uuid,
        now: OffsetDateTime,
    ) -> Result<McpToolView, McpError> {
        let mut transaction = begin_mcp_transaction(self).await?;
        let (tenant_id, disabled) = match lock_tool(&mut transaction, tool_id).await? {
            None => return Err(McpError::NotFound),
            Some((tenant_id, disabled)) => (tenant_id, disabled),
        };
        if disabled {
            let view = load_tool_view(&mut transaction, tool_id).await?;
            commit(transaction).await?;
            return Ok(view);
        }
        sqlx::query("UPDATE mcp_tools SET disabled_at = $2, updated_at = $2 WHERE id = $1")
            .bind(tool_id)
            .bind(now)
            .execute(&mut *transaction)
            .await
            .map_err(|_| McpError::StoreUnavailable)?;
        let view = load_tool_view(&mut transaction, tool_id).await?;
        let mut details = audit_details("tool_id", tool_id, Some(&view.name));
        details.insert("disabled".to_owned(), true.into());
        audit(
            &mut transaction,
            actor_user_id,
            &request_id,
            "mcp.tool.disable",
            tenant_id,
            now,
            details,
        )
        .await?;
        advance_revision(&mut transaction).await?;
        commit(transaction).await?;
        Ok(view)
    }

    async fn enable_tool(
        &self,
        actor_user_id: Uuid,
        request_id: String,
        tool_id: Uuid,
        now: OffsetDateTime,
    ) -> Result<McpToolView, McpError> {
        let mut transaction = begin_mcp_transaction(self).await?;
        let (tenant_id, disabled_at) = sqlx::query_as::<_, (Uuid, Option<OffsetDateTime>)>(
            "SELECT tenant_id, disabled_at FROM mcp_tools WHERE id = $1 FOR UPDATE",
        )
        .bind(tool_id)
        .fetch_optional(&mut *transaction)
        .await
        .map_err(|_| McpError::StoreUnavailable)?
        .ok_or(McpError::NotFound)?;
        if disabled_at.is_none() {
            let view = load_tool_view(&mut transaction, tool_id).await?;
            commit(transaction).await?;
            return Ok(view);
        }
        sqlx::query("UPDATE mcp_tools SET disabled_at = NULL, updated_at = $2 WHERE id = $1")
            .bind(tool_id)
            .bind(now)
            .execute(&mut *transaction)
            .await
            .map_err(|_| McpError::StoreUnavailable)?;
        let view = load_tool_view(&mut transaction, tool_id).await?;
        let mut details = audit_details("tool_id", tool_id, Some(&view.name));
        details.insert("disabled".to_owned(), false.into());
        audit(
            &mut transaction,
            actor_user_id,
            &request_id,
            "mcp.tool.enable",
            tenant_id,
            now,
            details,
        )
        .await?;
        advance_revision(&mut transaction).await?;
        commit(transaction).await?;
        Ok(view)
    }

    async fn list_services(
        &self,
        tenant_id: Option<Uuid>,
    ) -> Result<Vec<McpServiceView>, McpError> {
        let mut connection = self
            .pool
            .acquire()
            .await
            .map_err(|_| McpError::StoreUnavailable)?;
        let tenant_id = match tenant_id {
            Some(tenant_id) => tenant_id,
            None => default_tenant_id(&mut connection).await?,
        };
        let ids = sqlx::query_scalar::<_, Uuid>(
            "SELECT id FROM mcp_services WHERE tenant_id = $1 ORDER BY lower(name), id",
        )
        .bind(tenant_id)
        .fetch_all(&mut *connection)
        .await
        .map_err(|_| McpError::StoreUnavailable)?;
        let mut views = Vec::with_capacity(ids.len());
        for id in ids {
            views.push(load_service_view(&mut connection, id).await?);
        }
        Ok(views)
    }

    async fn create_service(
        &self,
        actor_user_id: Uuid,
        request_id: String,
        name: String,
        tenant_id: Option<Uuid>,
        now: OffsetDateTime,
    ) -> Result<McpServiceView, McpError> {
        validate_mcp_name(&name).map_err(McpError::InvalidDefinition)?;
        let mut transaction = begin_mcp_transaction(self).await?;
        let tenant_id = target_tenant_id(&mut transaction, tenant_id, true).await?;
        let id = sqlx::query_scalar::<_, Uuid>(
            "INSERT INTO mcp_services (tenant_id, name, created_at, updated_at)
             VALUES ($1, $2, $3, $3)
             RETURNING id",
        )
        .bind(tenant_id)
        .bind(&name)
        .bind(now)
        .fetch_one(&mut *transaction)
        .await
        .map_err(|error| {
            if is_constraint_violation(&error, "mcp_services_name_idx") {
                McpError::NameConflict
            } else {
                McpError::StoreUnavailable
            }
        })?;
        let view = load_service_view(&mut transaction, id).await?;
        audit(
            &mut transaction,
            actor_user_id,
            &request_id,
            "mcp.service.create",
            tenant_id,
            now,
            audit_details("service_id", id, Some(&name)),
        )
        .await?;
        advance_revision(&mut transaction).await?;
        commit(transaction).await?;
        Ok(view)
    }

    async fn create_service_version(
        &self,
        actor_user_id: Uuid,
        request_id: String,
        service_id: Uuid,
        exposures: Vec<McpToolExposureInput>,
        now: OffsetDateTime,
    ) -> Result<McpServiceVersionView, McpError> {
        if exposures.is_empty() || exposures.len() > MAX_SERVICE_TOOLS {
            return Err(McpError::InvalidInput);
        }
        let mut public_names = BTreeSet::new();
        for exposure in &exposures {
            validate_mcp_name(&exposure.public_name).map_err(McpError::InvalidDefinition)?;
            if !public_names.insert(exposure.public_name.clone()) {
                return Err(McpError::InvalidInput);
            }
        }
        let mut transaction = begin_mcp_transaction(self).await?;
        let (tenant_id, disabled_at) = sqlx::query_as::<_, (Uuid, Option<OffsetDateTime>)>(
            "SELECT tenant_id, disabled_at FROM mcp_services
             WHERE id = $1 FOR UPDATE",
        )
        .bind(service_id)
        .fetch_optional(&mut *transaction)
        .await
        .map_err(|_| McpError::StoreUnavailable)?
        .ok_or(McpError::NotFound)?;
        if disabled_at.is_some() {
            return Err(McpError::Conflict);
        }
        let mut exposed_tools = BTreeSet::new();
        let mut resolved = Vec::with_capacity(exposures.len());
        for exposure in &exposures {
            let tool_version = fetch_tool_version_by_id(&mut transaction, exposure.tool_version_id)
                .await?
                .ok_or(McpError::NotFound)?;
            if tool_version.published_at.is_none() {
                return Err(McpError::Conflict);
            }
            let tool = sqlx::query_as::<_, (Uuid, Option<OffsetDateTime>)>(
                "SELECT tenant_id, disabled_at FROM mcp_tools WHERE id = $1",
            )
            .bind(tool_version.tool_id)
            .fetch_optional(&mut *transaction)
            .await
            .map_err(|_| McpError::StoreUnavailable)?
            .ok_or(McpError::StoreUnavailable)?;
            if tool.0 != tenant_id {
                return Err(McpError::InvalidInput);
            }
            if tool.1.is_some() {
                return Err(McpError::Conflict);
            }
            if !exposed_tools.insert(tool_version.tool_id) {
                return Err(McpError::InvalidInput);
            }
            resolved.push((tool_version, exposure.public_name.clone()));
        }
        let version = sqlx::query_scalar::<_, i32>(
            "SELECT COALESCE(MAX(version), 0) + 1
             FROM mcp_service_versions WHERE service_id = $1",
        )
        .bind(service_id)
        .fetch_one(&mut *transaction)
        .await
        .map_err(|_| McpError::StoreUnavailable)?;
        let version = u32::try_from(version).map_err(|_| McpError::StoreUnavailable)?;
        let version_id = sqlx::query_scalar::<_, Uuid>(
            "INSERT INTO mcp_service_versions (service_id, version, created_at)
             VALUES ($1, $2, $3)
             RETURNING id",
        )
        .bind(service_id)
        .bind(i32::try_from(version).map_err(|_| McpError::StoreUnavailable)?)
        .bind(now)
        .fetch_one(&mut *transaction)
        .await
        .map_err(|error| {
            if is_constraint_violation(&error, "mcp_service_versions_service_id_version_key") {
                McpError::Conflict
            } else {
                McpError::StoreUnavailable
            }
        })?;
        for (position, (tool_version, public_name)) in resolved.into_iter().enumerate() {
            sqlx::query(
                "INSERT INTO mcp_service_tool_exposures (
                    service_version_id, tool_id, tool_version_id, public_name, position
                 ) VALUES ($1, $2, $3, $4, $5)",
            )
            .bind(version_id)
            .bind(tool_version.tool_id)
            .bind(tool_version.id)
            .bind(public_name)
            .bind(i32::try_from(position).map_err(|_| McpError::StoreUnavailable)?)
            .execute(&mut *transaction)
            .await
            .map_err(|error| {
                if is_constraint_violation(&error, "mcp_service_tool_exposures_pkey")
                    || is_constraint_violation(&error, "mcp_service_tool_exposures_tool_id_key")
                    || is_constraint_violation(&error, "mcp_service_tool_exposures_position_key")
                {
                    McpError::InvalidInput
                } else {
                    McpError::StoreUnavailable
                }
            })?;
        }
        let view = load_service_version_view(&mut transaction, version_id).await?;
        let mut details = audit_details("service_id", service_id, None);
        details.insert(
            "service_version_id".to_owned(),
            version_id.to_string().into(),
        );
        details.insert("version".to_owned(), version.into());
        details.insert("tool_count".to_owned(), exposures.len().to_string().into());
        audit(
            &mut transaction,
            actor_user_id,
            &request_id,
            "mcp.service_version.create",
            tenant_id,
            now,
            details,
        )
        .await?;
        advance_revision(&mut transaction).await?;
        commit(transaction).await?;
        Ok(view)
    }

    async fn publish_service_version(
        &self,
        actor_user_id: Uuid,
        request_id: String,
        service_id: Uuid,
        version: u32,
        now: OffsetDateTime,
    ) -> Result<McpServiceView, McpError> {
        let mut transaction = begin_mcp_transaction(self).await?;
        let (tenant_id, disabled_at, current_release_id) =
            sqlx::query_as::<_, (Uuid, Option<OffsetDateTime>, Option<Uuid>)>(
                "SELECT tenant_id, disabled_at, current_release_id
                 FROM mcp_services WHERE id = $1 FOR UPDATE",
            )
            .bind(service_id)
            .fetch_optional(&mut *transaction)
            .await
            .map_err(|_| McpError::StoreUnavailable)?
            .ok_or(McpError::NotFound)?;
        if disabled_at.is_some() {
            return Err(McpError::Conflict);
        }
        let version_row = sqlx::query_as::<_, ServiceVersionRow>(
            "SELECT id, service_id, version, created_at, published_at, retired_at
             FROM mcp_service_versions
             WHERE service_id = $1 AND version = $2 FOR UPDATE",
        )
        .bind(service_id)
        .bind(i32::try_from(version).map_err(|_| McpError::InvalidInput)?)
        .fetch_optional(&mut *transaction)
        .await
        .map_err(|_| McpError::StoreUnavailable)?
        .ok_or(McpError::NotFound)?;
        if current_release_id == Some(version_row.id) {
            let view = load_service_view(&mut transaction, service_id).await?;
            commit(transaction).await?;
            return Ok(view);
        }
        let exposures = load_exposures(&mut transaction, version_row.id).await?;
        if exposures.is_empty() {
            return Err(McpError::Conflict);
        }
        let mut exposed_tools = BTreeSet::new();
        let mut public_names = BTreeSet::new();
        for exposure in &exposures {
            if !public_names.insert(exposure.public_name.clone())
                || !exposed_tools.insert(exposure.tool_id)
            {
                return Err(McpError::StoreUnavailable);
            }
            let tool_version = fetch_tool_version_by_id(&mut transaction, exposure.tool_version_id)
                .await?
                .ok_or(McpError::StoreUnavailable)?;
            if tool_version.tool_id != exposure.tool_id
                || tool_version.published_at.is_none()
                || !tool_version.effect.is_read_only()
            {
                return Err(McpError::Conflict);
            }
            let tool = sqlx::query_as::<_, (Uuid, Option<OffsetDateTime>)>(
                "SELECT tenant_id, disabled_at FROM mcp_tools WHERE id = $1",
            )
            .bind(tool_version.tool_id)
            .fetch_optional(&mut *transaction)
            .await
            .map_err(|_| McpError::StoreUnavailable)?
            .ok_or(McpError::StoreUnavailable)?;
            if tool.0 != tenant_id {
                return Err(McpError::InvalidInput);
            }
            if tool.1.is_some() {
                return Err(McpError::Conflict);
            }
            validate_operation_and_api(&mut transaction, &tool_version.definition(), tenant_id)
                .await?;
        }
        if let Some(previous) = current_release_id {
            sqlx::query(
                "UPDATE mcp_service_versions
                 SET retired_at = $2
                 WHERE id = $1 AND retired_at IS NULL",
            )
            .bind(previous)
            .bind(now)
            .execute(&mut *transaction)
            .await
            .map_err(|_| McpError::StoreUnavailable)?;
        }
        sqlx::query(
            "UPDATE mcp_service_versions
             SET published_at = COALESCE(published_at, $2), retired_at = NULL
             WHERE id = $1",
        )
        .bind(version_row.id)
        .bind(now)
        .execute(&mut *transaction)
        .await
        .map_err(|_| McpError::StoreUnavailable)?;
        sqlx::query(
            "UPDATE mcp_services
             SET current_release_id = $2, updated_at = $3
             WHERE id = $1",
        )
        .bind(service_id)
        .bind(version_row.id)
        .bind(now)
        .execute(&mut *transaction)
        .await
        .map_err(|_| McpError::StoreUnavailable)?;
        let view = load_service_view(&mut transaction, service_id).await?;
        let mut details = audit_details("service_id", service_id, Some(&view.name));
        details.insert(
            "service_version_id".to_owned(),
            version_row.id.to_string().into(),
        );
        details.insert("version".to_owned(), version.into());
        audit(
            &mut transaction,
            actor_user_id,
            &request_id,
            "mcp.service_version.publish",
            tenant_id,
            now,
            details,
        )
        .await?;
        advance_revision(&mut transaction).await?;
        commit(transaction).await?;
        Ok(view)
    }

    async fn disable_service(
        &self,
        actor_user_id: Uuid,
        request_id: String,
        service_id: Uuid,
        now: OffsetDateTime,
    ) -> Result<McpServiceView, McpError> {
        let mut transaction = begin_mcp_transaction(self).await?;
        let (tenant_id, disabled_at) = sqlx::query_as::<_, (Uuid, Option<OffsetDateTime>)>(
            "SELECT tenant_id, disabled_at FROM mcp_services WHERE id = $1 FOR UPDATE",
        )
        .bind(service_id)
        .fetch_optional(&mut *transaction)
        .await
        .map_err(|_| McpError::StoreUnavailable)?
        .ok_or(McpError::NotFound)?;
        if disabled_at.is_some() {
            let view = load_service_view(&mut transaction, service_id).await?;
            commit(transaction).await?;
            return Ok(view);
        }
        sqlx::query("UPDATE mcp_services SET disabled_at = $2, updated_at = $2 WHERE id = $1")
            .bind(service_id)
            .bind(now)
            .execute(&mut *transaction)
            .await
            .map_err(|_| McpError::StoreUnavailable)?;
        let view = load_service_view(&mut transaction, service_id).await?;
        let mut details = audit_details("service_id", service_id, Some(&view.name));
        details.insert("disabled".to_owned(), true.into());
        audit(
            &mut transaction,
            actor_user_id,
            &request_id,
            "mcp.service.disable",
            tenant_id,
            now,
            details,
        )
        .await?;
        advance_revision(&mut transaction).await?;
        commit(transaction).await?;
        Ok(view)
    }

    async fn enable_service(
        &self,
        actor_user_id: Uuid,
        request_id: String,
        service_id: Uuid,
        now: OffsetDateTime,
    ) -> Result<McpServiceView, McpError> {
        let mut transaction = begin_mcp_transaction(self).await?;
        let (tenant_id, disabled_at) = sqlx::query_as::<_, (Uuid, Option<OffsetDateTime>)>(
            "SELECT tenant_id, disabled_at FROM mcp_services WHERE id = $1 FOR UPDATE",
        )
        .bind(service_id)
        .fetch_optional(&mut *transaction)
        .await
        .map_err(|_| McpError::StoreUnavailable)?
        .ok_or(McpError::NotFound)?;
        if disabled_at.is_none() {
            let view = load_service_view(&mut transaction, service_id).await?;
            commit(transaction).await?;
            return Ok(view);
        }
        sqlx::query("UPDATE mcp_services SET disabled_at = NULL, updated_at = $2 WHERE id = $1")
            .bind(service_id)
            .bind(now)
            .execute(&mut *transaction)
            .await
            .map_err(|_| McpError::StoreUnavailable)?;
        let view = load_service_view(&mut transaction, service_id).await?;
        let mut details = audit_details("service_id", service_id, Some(&view.name));
        details.insert("disabled".to_owned(), false.into());
        audit(
            &mut transaction,
            actor_user_id,
            &request_id,
            "mcp.service.enable",
            tenant_id,
            now,
            details,
        )
        .await?;
        advance_revision(&mut transaction).await?;
        commit(transaction).await?;
        Ok(view)
    }

    async fn current_policy(
        &self,
        tenant_id: Option<Uuid>,
    ) -> Result<Option<McpPolicyReleaseView>, McpError> {
        let mut connection = self
            .pool
            .acquire()
            .await
            .map_err(|_| McpError::StoreUnavailable)?;
        let tenant_id = target_tenant_id(&mut connection, tenant_id, false).await?;
        let current = sqlx::query_scalar::<_, Option<Uuid>>(
            "SELECT current_release_id FROM mcp_policy_state WHERE tenant_id = $1",
        )
        .bind(tenant_id)
        .fetch_optional(&mut *connection)
        .await
        .map_err(|_| McpError::StoreUnavailable)?;
        let Some(Some(current)) = current else {
            return Ok(None);
        };
        let view = load_policy_release_view(&mut connection, current).await?;
        Ok(Some(view))
    }

    async fn publish_policy(
        &self,
        actor_user_id: Uuid,
        request_id: String,
        rules: Vec<McpPolicyRule>,
        tenant_id: Option<Uuid>,
        now: OffsetDateTime,
    ) -> Result<McpPolicyReleaseView, McpError> {
        if rules.len() > MAX_POLICY_RULES {
            return Err(McpError::InvalidInput);
        }
        validate_policy_rules(&rules).map_err(McpError::InvalidPolicy)?;
        let mut transaction = begin_mcp_transaction(self).await?;
        let tenant_id = target_tenant_id(&mut transaction, tenant_id, false).await?;
        sqlx::query(
            "INSERT INTO mcp_policy_state (tenant_id, current_release_id, updated_at)
             VALUES ($1, NULL, $2)
             ON CONFLICT (tenant_id) DO NOTHING",
        )
        .bind(tenant_id)
        .bind(now)
        .execute(&mut *transaction)
        .await
        .map_err(|_| McpError::StoreUnavailable)?;
        let tenant_id = sqlx::query_scalar::<_, Uuid>(
            "SELECT tenant_id FROM mcp_policy_state WHERE tenant_id = $1 FOR UPDATE",
        )
        .bind(tenant_id)
        .fetch_optional(&mut *transaction)
        .await
        .map_err(|_| McpError::StoreUnavailable)?
        .ok_or(McpError::StoreUnavailable)?;

        let group_ids = rules
            .iter()
            .map(|rule| rule.group_id)
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect::<Vec<_>>();
        let service_ids = rules
            .iter()
            .map(|rule| rule.service_id)
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect::<Vec<_>>();
        let tool_version_ids = rules
            .iter()
            .filter_map(|rule| rule.tool_version_id)
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect::<Vec<_>>();

        if !group_ids.is_empty() {
            let found = sqlx::query_scalar::<_, i64>(
                "SELECT COUNT(*) FROM \"groups\"
                 WHERE id = ANY($1) AND tenant_id = $2",
            )
            .bind(&group_ids)
            .bind(tenant_id)
            .fetch_one(&mut *transaction)
            .await
            .map_err(|_| McpError::StoreUnavailable)?;
            if usize::try_from(found).ok() != Some(group_ids.len()) {
                return Err(McpError::InvalidInput);
            }
        }
        if !service_ids.is_empty() {
            let found = sqlx::query_scalar::<_, i64>(
                "SELECT COUNT(*) FROM mcp_services
                 WHERE id = ANY($1) AND tenant_id = $2",
            )
            .bind(&service_ids)
            .bind(tenant_id)
            .fetch_one(&mut *transaction)
            .await
            .map_err(|_| McpError::StoreUnavailable)?;
            if usize::try_from(found).ok() != Some(service_ids.len()) {
                return Err(McpError::InvalidInput);
            }
        }
        if !tool_version_ids.is_empty() {
            let found = sqlx::query_scalar::<_, i64>(
                "SELECT COUNT(*)
                 FROM mcp_tool_versions version
                 JOIN mcp_tools tool ON tool.id = version.tool_id
                 WHERE version.id = ANY($1) AND tool.tenant_id = $2",
            )
            .bind(&tool_version_ids)
            .bind(tenant_id)
            .fetch_one(&mut *transaction)
            .await
            .map_err(|_| McpError::StoreUnavailable)?;
            if usize::try_from(found).ok() != Some(tool_version_ids.len()) {
                return Err(McpError::InvalidInput);
            }
        }

        let version = sqlx::query_scalar::<_, i64>(
            "SELECT COALESCE(MAX(version), 0) + 1
             FROM mcp_policy_releases WHERE tenant_id = $1",
        )
        .bind(tenant_id)
        .fetch_one(&mut *transaction)
        .await
        .map_err(|_| McpError::StoreUnavailable)?;
        let release_id = sqlx::query_scalar::<_, Uuid>(
            "INSERT INTO mcp_policy_releases (
                tenant_id, version, created_at, published_at
             ) VALUES ($1, $2, $3, $3)
             RETURNING id",
        )
        .bind(tenant_id)
        .bind(version)
        .bind(now)
        .fetch_one(&mut *transaction)
        .await
        .map_err(|_| McpError::StoreUnavailable)?;
        for rule in &rules {
            sqlx::query(
                "INSERT INTO mcp_policy_rules (
                    release_id, group_id, service_id, tool_version_id, action, effect
                 ) VALUES ($1, $2, $3, $4, $5, $6)",
            )
            .bind(release_id)
            .bind(rule.group_id)
            .bind(rule.service_id)
            .bind(rule.tool_version_id)
            .bind(rule.action.as_str())
            .bind(rule.effect.as_str())
            .execute(&mut *transaction)
            .await
            .map_err(|_| McpError::StoreUnavailable)?;
        }
        sqlx::query(
            "UPDATE mcp_policy_state
             SET current_release_id = $2, updated_at = $3
             WHERE tenant_id = $1",
        )
        .bind(tenant_id)
        .bind(release_id)
        .bind(now)
        .execute(&mut *transaction)
        .await
        .map_err(|_| McpError::StoreUnavailable)?;
        let view = load_policy_release_view(&mut transaction, release_id).await?;
        let mut details = BTreeMap::new();
        details.insert(
            "policy_release_id".to_owned(),
            release_id.to_string().into(),
        );
        details.insert("version".to_owned(), version.into());
        details.insert("rule_count".to_owned(), rules.len().to_string().into());
        audit(
            &mut transaction,
            actor_user_id,
            &request_id,
            "mcp.policy.publish",
            tenant_id,
            now,
            details,
        )
        .await?;
        advance_revision(&mut transaction).await?;
        commit(transaction).await?;
        Ok(view)
    }
}

#[async_trait]
impl McpExecutionStore for PostgresStore {
    async fn begin_execution(&self, begin: BeginMcpExecution) -> Result<Uuid, McpError> {
        let snapshot_revision =
            i64::try_from(begin.snapshot_revision).map_err(|_| McpError::StoreUnavailable)?;
        sqlx::query_scalar::<_, Uuid>(
            "INSERT INTO mcp_execution_records (
                tenant_id, request_id, user_id, agent_id, auth_method, api_key_id,
                service_id, service_release_id, tool_id, tool_version_id,
                policy_release_id, tool_name, status, snapshot_revision, created_at
             ) VALUES (
                (SELECT tenant_id FROM mcp_services WHERE id = $6),
                $1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14
             )
             RETURNING id",
        )
        .bind(begin.request_id)
        .bind(begin.user_id)
        .bind(begin.agent_id)
        .bind(begin.auth_method)
        .bind(begin.api_key_id)
        .bind(begin.service_id)
        .bind(begin.service_release_id)
        .bind(begin.tool_id)
        .bind(begin.tool_version_id)
        .bind(begin.policy_release_id)
        .bind(begin.tool_name)
        .bind(McpExecutionStatus::Pending.as_str())
        .bind(snapshot_revision)
        .bind(begin.created_at)
        .fetch_one(&self.pool)
        .await
        .map_err(|_| McpError::StoreUnavailable)
    }

    async fn finish_execution(&self, finish: FinishMcpExecution) -> Result<(), McpError> {
        let duration_ms =
            i64::try_from(finish.duration_ms).map_err(|_| McpError::StoreUnavailable)?;
        let updated = sqlx::query(
            "UPDATE mcp_execution_records
             SET status = $2, error_code = $3, upstream_started_at = $4,
                 ended_at = $5, duration_ms = $6
             WHERE id = $1 AND status = 'pending'",
        )
        .bind(finish.id)
        .bind(finish.status.as_str())
        .bind(finish.error_code)
        .bind(finish.upstream_started_at)
        .bind(finish.ended_at)
        .bind(duration_ms)
        .execute(&self.pool)
        .await
        .map_err(|_| McpError::StoreUnavailable)?
        .rows_affected();
        if updated == 1 {
            Ok(())
        } else {
            Err(McpError::StoreUnavailable)
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use serde_json::json;
    use sqlx::{PgPool, postgres::PgPoolOptions};

    use super::*;
    use crate::{
        application::{asset::AssetSnapshotStore, mcp::McpControlStore},
        domain::{
            mcp::{
                McpInputSchema, McpPathTemplate, McpRestBaseUrl, McpRestOperationDefinition,
                McpRiskLevel, McpToolEffect, McpToolVersionDefinition,
            },
            policy::{McpAction, McpPolicyEffect, McpPolicyRule},
            snapshot::AssetSnapshot,
        },
    };

    struct TestDatabase {
        store: Arc<PostgresStore>,
        admin: PgPool,
        schema: String,
    }

    impl TestDatabase {
        async fn new() -> Self {
            let url = std::env::var("TIANQI_TEST_DATABASE_URL").expect(
                "TIANQI_TEST_DATABASE_URL must point to an isolated PostgreSQL 18 database",
            );
            let admin = PgPool::connect(&url).await.expect("connect test database");
            let schema = format!("mcp_test_{}", Uuid::new_v4().simple());
            sqlx::query(sqlx::AssertSqlSafe(format!("CREATE SCHEMA {schema}")))
                .execute(&admin)
                .await
                .expect("create isolated schema");
            let connection_schema = schema.clone();
            let pool = PgPoolOptions::new()
                .max_connections(4)
                .after_connect(move |connection, _| {
                    let schema = connection_schema.clone();
                    Box::pin(async move {
                        sqlx::query(sqlx::AssertSqlSafe(format!(
                            "SET search_path TO {schema}, public"
                        )))
                        .execute(connection)
                        .await?;
                        Ok(())
                    })
                })
                .connect(&url)
                .await
                .expect("connect schema pool");
            let store = Arc::new(PostgresStore::new(pool));
            store.migrate().await.expect("run all migrations");
            Self {
                store,
                admin,
                schema,
            }
        }

        async fn actor(&self) -> Uuid {
            sqlx::query_scalar::<_, Uuid>(
                "INSERT INTO users (
                    tenant_id, issuer, subject, display_name, source, status, created_at, updated_at
                 ) SELECT id, 'test', $1, 'MCP Admin', 'test', 'active', NOW(), NOW()
                 FROM tenants WHERE slug = 'default'
                 RETURNING id",
            )
            .bind(format!("mcp-admin-{}", Uuid::new_v4()))
            .fetch_one(&self.store.pool)
            .await
            .expect("insert actor")
        }

        async fn group(&self, name: &str) -> Uuid {
            sqlx::query_scalar::<_, Uuid>(
                "INSERT INTO \"groups\" (tenant_id, name, created_at)
                 SELECT id, $1, NOW() FROM tenants WHERE slug = 'default'
                 RETURNING id",
            )
            .bind(name)
            .fetch_one(&self.store.pool)
            .await
            .expect("insert group")
        }

        async fn tenant(&self, slug: &str) -> Uuid {
            let tenant_id = sqlx::query_scalar::<_, Uuid>(
                "INSERT INTO tenants (slug, name, status, created_at, updated_at)
                 VALUES ($1, $1, 'active', NOW(), NOW())
                 RETURNING id",
            )
            .bind(slug)
            .fetch_one(&self.store.pool)
            .await
            .expect("insert tenant");
            sqlx::query(
                "INSERT INTO mcp_policy_state (tenant_id, current_release_id, updated_at)
                 VALUES ($1, NULL, NOW())",
            )
            .bind(tenant_id)
            .execute(&self.store.pool)
            .await
            .expect("insert tenant mcp policy state");
            tenant_id
        }

        async fn group_for(&self, tenant_id: Uuid, name: &str) -> Uuid {
            sqlx::query_scalar::<_, Uuid>(
                "INSERT INTO \"groups\" (tenant_id, name, created_at)
                 VALUES ($1, $2, NOW())
                 RETURNING id",
            )
            .bind(tenant_id)
            .bind(name)
            .fetch_one(&self.store.pool)
            .await
            .expect("insert tenant group")
        }

        async fn tenant_fixture(
            &self,
            actor: Uuid,
            tenant_id: Option<Uuid>,
            prefix: &str,
        ) -> TenantFixture {
            let now = OffsetDateTime::now_utc();
            let rest_api = self
                .store
                .create_rest_api(
                    actor,
                    format!("req-{}", Uuid::new_v4()),
                    format!("{prefix}-api"),
                    McpRestBaseUrl::parse("http://127.0.0.1:18081").expect("base URL"),
                    tenant_id,
                    now,
                )
                .await
                .expect("create fixture rest api");
            let operation = self
                .store
                .create_operation(
                    actor,
                    format!("req-{}", Uuid::new_v4()),
                    rest_api.id,
                    McpRestOperationDefinition {
                        name: format!("{prefix}.get"),
                        method: McpHttpMethod::Get,
                        path_template: McpPathTemplate::parse("/invoices/{id}").expect("path"),
                        query_parameters: vec!["status".to_owned()],
                    },
                    now,
                )
                .await
                .expect("create fixture operation");
            let tool = self
                .store
                .create_tool(
                    actor,
                    format!("req-{}", Uuid::new_v4()),
                    format!("{prefix}-tool"),
                    tenant_id,
                    now,
                )
                .await
                .expect("create fixture tool");
            let version = self
                .store
                .create_tool_version(
                    actor,
                    format!("req-{}", Uuid::new_v4()),
                    tool.id,
                    tool_version_definition(operation.id),
                    now,
                )
                .await
                .expect("create fixture tool version");
            self.store
                .publish_tool_version(
                    actor,
                    format!("req-{}", Uuid::new_v4()),
                    tool.id,
                    version.version,
                    now,
                )
                .await
                .expect("publish fixture tool version");
            let service = self
                .store
                .create_service(
                    actor,
                    format!("req-{}", Uuid::new_v4()),
                    format!("{prefix}-svc"),
                    tenant_id,
                    now,
                )
                .await
                .expect("create fixture service");
            let service_version = self
                .store
                .create_service_version(
                    actor,
                    format!("req-{}", Uuid::new_v4()),
                    service.id,
                    vec![McpToolExposureInput {
                        tool_version_id: version.id,
                        public_name: format!("{prefix}-tool"),
                    }],
                    now,
                )
                .await
                .expect("create fixture service version");
            self.store
                .publish_service_version(
                    actor,
                    format!("req-{}", Uuid::new_v4()),
                    service.id,
                    service_version.version,
                    now,
                )
                .await
                .expect("publish fixture service version");
            TenantFixture {
                rest_api_id: rest_api.id,
                operation_id: operation.id,
                tool_id: tool.id,
                tool_version_id: version.id,
                service_id: service.id,
                service_version_id: service_version.id,
            }
        }

        async fn cleanup(self) {
            sqlx::query(sqlx::AssertSqlSafe(format!(
                "DROP SCHEMA {} CASCADE",
                self.schema
            )))
            .execute(&self.admin)
            .await
            .expect("drop isolated schema");
        }
    }

    struct TenantFixture {
        rest_api_id: Uuid,
        operation_id: Uuid,
        tool_id: Uuid,
        tool_version_id: Uuid,
        service_id: Uuid,
        service_version_id: Uuid,
    }

    fn tool_version_definition(rest_operation_id: Uuid) -> McpToolVersionDefinition {
        McpToolVersionDefinition {
            description: Some("Query invoices".to_owned()),
            input_schema: McpInputSchema::parse(json!({
                "type": "object",
                "properties": {
                    "id": {"type": "integer", "minimum": 1},
                    "status": {"type": "string", "enum": ["open", "closed"]}
                },
                "required": ["id"],
                "additionalProperties": false
            }))
            .expect("schema"),
            effect: McpToolEffect::Read,
            risk_level: McpRiskLevel::Low,
            rest_operation_id,
            timeout_seconds: 5,
        }
    }

    fn service_use_rule(group_id: Uuid, service_id: Uuid) -> McpPolicyRule {
        McpPolicyRule {
            group_id,
            service_id,
            tool_version_id: None,
            action: McpAction::ServiceUse,
            effect: McpPolicyEffect::Allow,
        }
    }

    #[ignore = "requires an isolated PostgreSQL 18 TIANQI_TEST_DATABASE_URL"]
    #[tokio::test]
    async fn mcp_publication_execution_and_policy_lifecycle_are_atomic() {
        let database = TestDatabase::new().await;
        let actor = database.actor().await;
        let group = database.group("mcp-readers").await;
        let now = OffsetDateTime::now_utc();
        let request_id = || format!("req-{}", Uuid::new_v4());

        let rest_api = database
            .store
            .create_rest_api(
                actor,
                request_id(),
                "erp".to_owned(),
                McpRestBaseUrl::parse("http://127.0.0.1:18081").expect("base URL"),
                None,
                now,
            )
            .await
            .expect("create REST API");
        assert!(rest_api.operations.is_empty());

        let operation = database
            .store
            .create_operation(
                actor,
                request_id(),
                rest_api.id,
                McpRestOperationDefinition {
                    name: "invoice.get".to_owned(),
                    method: McpHttpMethod::Get,
                    path_template: McpPathTemplate::parse("/invoices/{id}").expect("path"),
                    query_parameters: vec!["status".to_owned()],
                },
                now,
            )
            .await
            .expect("create operation");

        let tool = database
            .store
            .create_tool(actor, request_id(), "invoice.query".to_owned(), None, now)
            .await
            .expect("create tool");
        let definition = McpToolVersionDefinition {
            description: Some("Query invoices".to_owned()),
            input_schema: McpInputSchema::parse(json!({
                "type": "object",
                "properties": {
                    "id": {"type": "integer", "minimum": 1},
                    "status": {"type": "string", "enum": ["open", "closed"]}
                },
                "required": ["id"],
                "additionalProperties": false
            }))
            .expect("schema"),
            effect: McpToolEffect::Read,
            risk_level: McpRiskLevel::Low,
            rest_operation_id: operation.id,
            timeout_seconds: 5,
        };
        let version = database
            .store
            .create_tool_version(actor, request_id(), tool.id, definition, now)
            .await
            .expect("create tool version");
        assert_eq!(version.version, 1);
        assert!(version.published_at.is_none());

        let published_tool = database
            .store
            .publish_tool_version(actor, request_id(), tool.id, 1, now)
            .await
            .expect("publish tool version");
        assert!(published_tool.versions[0].published_at.is_some());
        let immutable_tool =
            sqlx::query("UPDATE mcp_tool_versions SET description = 'changed' WHERE id = $1")
                .bind(version.id)
                .execute(&database.store.pool)
                .await;
        assert!(
            immutable_tool.is_err(),
            "published tool version content must be immutable"
        );

        let service = database
            .store
            .create_service(actor, request_id(), "erp".to_owned(), None, now)
            .await
            .expect("create service");
        let service_version = database
            .store
            .create_service_version(
                actor,
                request_id(),
                service.id,
                vec![McpToolExposureInput {
                    tool_version_id: version.id,
                    public_name: "invoice.query".to_owned(),
                }],
                now,
            )
            .await
            .expect("create service version");
        assert_eq!(service_version.version, 1);
        assert!(service_version.published_at.is_none());

        let published_service = database
            .store
            .publish_service_version(actor, request_id(), service.id, 1, now)
            .await
            .expect("publish service version");
        assert_eq!(
            published_service.current_release_id,
            Some(service_version.id)
        );
        let immutable_exposure = sqlx::query(
            "UPDATE mcp_service_tool_exposures
             SET public_name = 'changed'
             WHERE service_version_id = $1",
        )
        .bind(service_version.id)
        .execute(&database.store.pool)
        .await;
        assert!(
            immutable_exposure.is_err(),
            "published service exposures must be immutable"
        );

        let rules = vec![
            McpPolicyRule {
                group_id: group,
                service_id: service.id,
                tool_version_id: None,
                action: McpAction::ServiceUse,
                effect: McpPolicyEffect::Allow,
            },
            McpPolicyRule {
                group_id: group,
                service_id: service.id,
                tool_version_id: Some(version.id),
                action: McpAction::ToolDiscover,
                effect: McpPolicyEffect::Allow,
            },
            McpPolicyRule {
                group_id: group,
                service_id: service.id,
                tool_version_id: Some(version.id),
                action: McpAction::ToolInvoke,
                effect: McpPolicyEffect::Allow,
            },
        ];
        let policy = database
            .store
            .publish_policy(actor, request_id(), rules, None, now)
            .await
            .expect("publish policy");
        assert_eq!(policy.version, 1);
        assert_eq!(policy.rules.len(), 3);
        assert_eq!(
            database
                .store
                .current_policy(None)
                .await
                .expect("current policy")
                .expect("policy exists")
                .id,
            policy.id
        );

        let execution_id = database
            .store
            .begin_execution(BeginMcpExecution {
                request_id: "exec-request".to_owned(),
                user_id: actor,
                agent_id: None,
                auth_method: "oidc".to_owned(),
                api_key_id: None,
                service_id: service.id,
                service_release_id: service_version.id,
                tool_id: tool.id,
                tool_version_id: version.id,
                policy_release_id: Some(policy.id),
                tool_name: "invoice.query".to_owned(),
                snapshot_revision: 1,
                created_at: now,
            })
            .await
            .expect("begin execution");
        database
            .store
            .finish_execution(FinishMcpExecution {
                id: execution_id,
                status: crate::domain::execution::McpExecutionStatus::Succeeded,
                error_code: None,
                upstream_started_at: Some(now),
                ended_at: now,
                duration_ms: 3,
            })
            .await
            .expect("finish execution");
        let row = sqlx::query_as::<_, (Uuid, String, Option<String>)>(
            "SELECT tenant_id, status, error_code FROM mcp_execution_records WHERE id = $1",
        )
        .bind(execution_id)
        .fetch_one(&database.store.pool)
        .await
        .expect("execution row");
        let default_tenant_id =
            sqlx::query_scalar::<_, Uuid>("SELECT id FROM tenants WHERE slug = 'default'")
                .fetch_one(&database.store.pool)
                .await
                .expect("default tenant id");
        assert_eq!(row, (default_tenant_id, "succeeded".to_owned(), None));

        let snapshot_data = database
            .store
            .load_snapshot()
            .await
            .expect("complete runtime snapshot");
        let snapshot = AssetSnapshot::build(snapshot_data).expect("valid snapshot");
        let mcp = snapshot.mcp();
        let snapshot_service = mcp
            .service_by_name("erp")
            .expect("service is present in snapshot");
        assert_eq!(snapshot_service.id, service.id);
        assert_eq!(
            snapshot_service
                .current_release
                .as_ref()
                .expect("current release")
                .id,
            service_version.id
        );
        let snapshot_policy = mcp.policy().expect("policy is present in snapshot");
        assert!(snapshot_policy.authorize(&[group], service.id, McpAction::ServiceUse, None));
        assert!(snapshot_policy.authorize(
            &[group],
            service.id,
            McpAction::ToolInvoke,
            Some(version.id)
        ));

        let audit_count = sqlx::query_scalar::<_, i64>(
            "SELECT COUNT(*) FROM audit_events
             WHERE event_type IN (
                'mcp.rest_api.create', 'mcp.rest_operation.create', 'mcp.tool.create',
                'mcp.tool_version.create', 'mcp.tool_version.publish', 'mcp.service.create',
                'mcp.service_version.create', 'mcp.service_version.publish',
                'mcp.policy.publish'
             )",
        )
        .fetch_one(&database.store.pool)
        .await
        .expect("audit count");
        assert_eq!(audit_count, 9);

        assert!(
            database
                .store
                .disable_service(actor, request_id(), service.id, now)
                .await
                .expect("disable service")
                .disabled
        );
        assert!(
            !database
                .store
                .enable_service(actor, request_id(), service.id, now)
                .await
                .expect("enable service")
                .disabled
        );
        assert!(
            database
                .store
                .disable_tool(actor, request_id(), tool.id, now)
                .await
                .expect("disable tool")
                .disabled
        );
        assert!(
            !database
                .store
                .enable_tool(actor, request_id(), tool.id, now)
                .await
                .expect("enable tool")
                .disabled
        );
        assert!(
            database
                .store
                .disable_rest_api(actor, request_id(), rest_api.id, now)
                .await
                .expect("disable REST API")
                .disabled
        );
        assert!(
            !database
                .store
                .enable_rest_api(actor, request_id(), rest_api.id, now)
                .await
                .expect("enable REST API")
                .disabled
        );
        let enable_audits = sqlx::query_scalar::<_, i64>(
            "SELECT COUNT(*) FROM audit_events
             WHERE event_type IN (
                'mcp.service.enable', 'mcp.tool.enable', 'mcp.rest_api.enable'
             )",
        )
        .fetch_one(&database.store.pool)
        .await
        .expect("enable audit count");
        assert_eq!(enable_audits, 3);

        database.cleanup().await;
    }

    #[ignore = "requires an isolated PostgreSQL 18 TIANQI_TEST_DATABASE_URL"]
    #[tokio::test]
    async fn mcp_tenants_allow_same_name_and_scope_lists_and_creation_by_status() {
        let database = TestDatabase::new().await;
        let actor = database.actor().await;
        let tenant_a = database.tenant("mcp-tenant-a").await;
        let tenant_b = database.tenant("mcp-tenant-b").await;
        let now = OffsetDateTime::now_utc();
        let request_id = || format!("req-{}", Uuid::new_v4());

        let mut rest_apis = Vec::new();
        let mut tools = Vec::new();
        let mut services = Vec::new();
        for tenant_id in [None, Some(tenant_a), Some(tenant_b)] {
            let rest_api = database
                .store
                .create_rest_api(
                    actor,
                    request_id(),
                    "shared-api".to_owned(),
                    McpRestBaseUrl::parse("http://127.0.0.1:18081").expect("base URL"),
                    tenant_id,
                    now,
                )
                .await
                .expect("same REST API name allowed across tenants");
            let tool = database
                .store
                .create_tool(
                    actor,
                    request_id(),
                    "shared-tool".to_owned(),
                    tenant_id,
                    now,
                )
                .await
                .expect("same tool name allowed across tenants");
            let service = database
                .store
                .create_service(
                    actor,
                    request_id(),
                    "shared-service".to_owned(),
                    tenant_id,
                    now,
                )
                .await
                .expect("same service name allowed across tenants");
            rest_apis.push((tenant_id, rest_api.id));
            tools.push((tenant_id, tool.id));
            services.push((tenant_id, service.id));
        }
        assert_eq!(
            database
                .store
                .create_rest_api(
                    actor,
                    request_id(),
                    "SHARED-API".to_owned(),
                    McpRestBaseUrl::parse("http://127.0.0.1:18081").expect("base URL"),
                    Some(tenant_a),
                    now,
                )
                .await
                .unwrap_err(),
            McpError::NameConflict
        );
        assert_eq!(
            database
                .store
                .create_tool(
                    actor,
                    request_id(),
                    "Shared-Tool".to_owned(),
                    Some(tenant_a),
                    now,
                )
                .await
                .unwrap_err(),
            McpError::NameConflict
        );
        assert_eq!(
            database
                .store
                .create_service(
                    actor,
                    request_id(),
                    "SHARED-SERVICE".to_owned(),
                    Some(tenant_a),
                    now,
                )
                .await
                .unwrap_err(),
            McpError::NameConflict
        );

        assert_eq!(
            database
                .store
                .list_rest_apis(None)
                .await
                .expect("list default rest apis")
                .into_iter()
                .map(|view| view.id)
                .collect::<Vec<_>>(),
            vec![rest_apis[0].1]
        );
        assert_eq!(
            database
                .store
                .list_rest_apis(Some(tenant_a))
                .await
                .expect("list tenant a rest apis")
                .into_iter()
                .map(|view| view.id)
                .collect::<Vec<_>>(),
            vec![rest_apis[1].1]
        );
        assert_eq!(
            database
                .store
                .list_tools(Some(tenant_b))
                .await
                .expect("list tenant b tools")
                .into_iter()
                .map(|view| view.id)
                .collect::<Vec<_>>(),
            vec![tools[2].1]
        );
        assert_eq!(
            database
                .store
                .list_services(None)
                .await
                .expect("list default services")
                .into_iter()
                .map(|view| view.id)
                .collect::<Vec<_>>(),
            vec![services[0].1]
        );
        assert_eq!(
            database
                .store
                .list_services(Some(tenant_b))
                .await
                .expect("list tenant b services")
                .into_iter()
                .map(|view| view.id)
                .collect::<Vec<_>>(),
            vec![services[2].1]
        );
        assert!(
            database
                .store
                .list_rest_apis(Some(Uuid::new_v4()))
                .await
                .expect("list unknown tenant rest apis")
                .is_empty()
        );

        sqlx::query("UPDATE tenants SET status = 'disabled', disabled_at = NOW() WHERE id = $1")
            .bind(tenant_b)
            .execute(&database.store.pool)
            .await
            .expect("disable tenant b");
        assert_eq!(
            database
                .store
                .create_rest_api(
                    actor,
                    request_id(),
                    "other-api".to_owned(),
                    McpRestBaseUrl::parse("http://127.0.0.1:18081").expect("base URL"),
                    Some(tenant_b),
                    now,
                )
                .await
                .unwrap_err(),
            McpError::NotFound
        );
        assert_eq!(
            database
                .store
                .create_tool(
                    actor,
                    request_id(),
                    "other-tool".to_owned(),
                    Some(tenant_b),
                    now,
                )
                .await
                .unwrap_err(),
            McpError::NotFound
        );
        assert_eq!(
            database
                .store
                .create_service(
                    actor,
                    request_id(),
                    "other-service".to_owned(),
                    Some(tenant_b),
                    now,
                )
                .await
                .unwrap_err(),
            McpError::NotFound
        );
        assert_eq!(
            database
                .store
                .create_tool(
                    actor,
                    request_id(),
                    "unknown-tool".to_owned(),
                    Some(Uuid::new_v4()),
                    now,
                )
                .await
                .unwrap_err(),
            McpError::NotFound
        );
        assert_eq!(
            database
                .store
                .list_rest_apis(Some(tenant_b))
                .await
                .expect("disabled tenant assets remain listable")
                .into_iter()
                .map(|view| view.id)
                .collect::<Vec<_>>(),
            vec![rest_apis[2].1]
        );

        let audit_tenants = sqlx::query_scalar::<_, Option<Uuid>>(
            "SELECT tenant_id FROM audit_events
             WHERE event_type = 'mcp.rest_api.create' AND (details->>'rest_api_id') = $1",
        )
        .bind(rest_apis[1].1.to_string())
        .fetch_one(&database.store.pool)
        .await
        .expect("tenant a create audit");
        assert_eq!(audit_tenants, Some(tenant_a));

        database.cleanup().await;
    }

    #[ignore = "requires an isolated PostgreSQL 18 TIANQI_TEST_DATABASE_URL"]
    #[tokio::test]
    async fn mcp_cross_tenant_references_are_rejected() {
        let database = TestDatabase::new().await;
        let actor = database.actor().await;
        let tenant_a = database.tenant("mcp-ref-a").await;
        let tenant_b = database.tenant("mcp-ref-b").await;
        let group_a = database.group_for(tenant_a, "group-a").await;
        let group_b = database.group_for(tenant_b, "group-b").await;
        let now = OffsetDateTime::now_utc();
        let request_id = || format!("req-{}", Uuid::new_v4());

        let fa = database.tenant_fixture(actor, Some(tenant_a), "fa").await;
        let fb = database.tenant_fixture(actor, Some(tenant_b), "fb").await;

        // tool_version -> operation -> REST API must all stay in the tool's tenant.
        let cross_tool_version = database
            .store
            .create_tool_version(
                actor,
                request_id(),
                fa.tool_id,
                tool_version_definition(fb.operation_id),
                now,
            )
            .await;
        assert_eq!(cross_tool_version.unwrap_err(), McpError::InvalidInput);
        let version_count = sqlx::query_scalar::<_, i64>(
            "SELECT COUNT(*) FROM mcp_tool_versions WHERE tool_id = $1",
        )
        .bind(fa.tool_id)
        .fetch_one(&database.store.pool)
        .await
        .expect("count tool a versions");
        assert_eq!(version_count, 1);

        // service release exposures cannot reference another tenant's tool version.
        let cross_service_version = database
            .store
            .create_service_version(
                actor,
                request_id(),
                fa.service_id,
                vec![McpToolExposureInput {
                    tool_version_id: fb.tool_version_id,
                    public_name: "cross-tool".to_owned(),
                }],
                now,
            )
            .await;
        assert_eq!(cross_service_version.unwrap_err(), McpError::InvalidInput);
        let service_version_count = sqlx::query_scalar::<_, i64>(
            "SELECT COUNT(*) FROM mcp_service_versions WHERE service_id = $1",
        )
        .bind(fa.service_id)
        .fetch_one(&database.store.pool)
        .await
        .expect("count service a versions");
        assert_eq!(service_version_count, 1);

        // policy group, service, and tool_version references must belong to target tenant.
        for rules in [
            vec![service_use_rule(group_b, fa.service_id)],
            vec![service_use_rule(group_a, fb.service_id)],
            vec![McpPolicyRule {
                group_id: group_a,
                service_id: fa.service_id,
                tool_version_id: Some(fb.tool_version_id),
                action: McpAction::ToolInvoke,
                effect: McpPolicyEffect::Allow,
            }],
        ] {
            assert_eq!(
                database
                    .store
                    .publish_policy(actor, request_id(), rules, Some(tenant_a), now)
                    .await
                    .unwrap_err(),
                McpError::InvalidInput
            );
        }

        let policy_b = database
            .store
            .publish_policy(
                actor,
                request_id(),
                vec![
                    service_use_rule(group_b, fb.service_id),
                    McpPolicyRule {
                        group_id: group_b,
                        service_id: fb.service_id,
                        tool_version_id: Some(fb.tool_version_id),
                        action: McpAction::ToolInvoke,
                        effect: McpPolicyEffect::Allow,
                    },
                ],
                Some(tenant_b),
                now,
            )
            .await
            .expect("same-tenant policy publish succeeds");

        // Execution records resolve tenant_id from service_id, not from the user.
        let execution_id = database
            .store
            .begin_execution(BeginMcpExecution {
                request_id: request_id(),
                user_id: actor,
                agent_id: None,
                auth_method: "oidc".to_owned(),
                api_key_id: None,
                service_id: fb.service_id,
                service_release_id: fb.service_version_id,
                tool_id: fb.tool_id,
                tool_version_id: fb.tool_version_id,
                policy_release_id: Some(policy_b.id),
                tool_name: "fb-tool".to_owned(),
                snapshot_revision: 1,
                created_at: now,
            })
            .await
            .expect("begin execution for tenant b service");
        let execution_tenant = sqlx::query_scalar::<_, Uuid>(
            "SELECT tenant_id FROM mcp_execution_records WHERE id = $1",
        )
        .bind(execution_id)
        .fetch_one(&database.store.pool)
        .await
        .expect("execution tenant");
        assert_eq!(execution_tenant, tenant_b);

        database
            .store
            .disable_tool(actor, request_id(), fb.tool_id, now)
            .await
            .expect("disable tenant b tool by global uuid");
        let disable_audit_tenant = sqlx::query_scalar::<_, Option<Uuid>>(
            "SELECT tenant_id FROM audit_events
             WHERE event_type = 'mcp.tool.disable' AND (details->>'tool_id') = $1",
        )
        .bind(fb.tool_id.to_string())
        .fetch_one(&database.store.pool)
        .await
        .expect("disable audit row");
        assert_eq!(disable_audit_tenant, Some(tenant_b));

        database
            .store
            .create_operation(
                actor,
                request_id(),
                fa.rest_api_id,
                McpRestOperationDefinition {
                    name: "fa.extra".to_owned(),
                    method: McpHttpMethod::Get,
                    path_template: McpPathTemplate::parse("/extra/{id}").expect("path"),
                    query_parameters: vec!["status".to_owned()],
                },
                now,
            )
            .await
            .expect("create operation on tenant a rest api");
        let operation_audit_tenant = sqlx::query_scalar::<_, Option<Uuid>>(
            "SELECT tenant_id FROM audit_events
             WHERE event_type = 'mcp.rest_operation.create' AND details->>'name' = 'fa.extra'",
        )
        .fetch_one(&database.store.pool)
        .await
        .expect("operation create audit row");
        assert_eq!(operation_audit_tenant, Some(tenant_a));

        database.cleanup().await;
    }

    #[ignore = "requires an isolated PostgreSQL 18 TIANQI_TEST_DATABASE_URL"]
    #[tokio::test]
    async fn mcp_snapshot_loads_each_tenants_policy_without_default_fallback() {
        let database = TestDatabase::new().await;
        let actor = database.actor().await;
        let tenant_a = database.tenant("mcp-pol-a").await;
        let tenant_b = database.tenant("mcp-pol-b").await;
        let tenant_c = database.tenant("mcp-pol-c").await;
        let group_default = database.group("default-pol-readers").await;
        let group_a = database.group_for(tenant_a, "pol-readers-a").await;
        let group_b = database.group_for(tenant_b, "pol-readers-b").await;
        let now = OffsetDateTime::now_utc();
        let request_id = || format!("req-{}", Uuid::new_v4());

        let f_default = database.tenant_fixture(actor, None, "defpol").await;
        let fa = database
            .tenant_fixture(actor, Some(tenant_a), "pol-a")
            .await;
        let fb = database
            .tenant_fixture(actor, Some(tenant_b), "pol-b")
            .await;
        let fc = database
            .tenant_fixture(actor, Some(tenant_c), "pol-c")
            .await;

        let policy_default = database
            .store
            .publish_policy(
                actor,
                request_id(),
                vec![service_use_rule(group_default, f_default.service_id)],
                None,
                now,
            )
            .await
            .expect("publish default policy");
        let policy_a = database
            .store
            .publish_policy(
                actor,
                request_id(),
                vec![
                    service_use_rule(group_a, fa.service_id),
                    McpPolicyRule {
                        group_id: group_a,
                        service_id: fa.service_id,
                        tool_version_id: Some(fa.tool_version_id),
                        action: McpAction::ToolInvoke,
                        effect: McpPolicyEffect::Allow,
                    },
                ],
                Some(tenant_a),
                now,
            )
            .await
            .expect("publish tenant a policy");
        // Tenant B has services and groups but never publishes a policy.
        // Tenant C publishes a release but its current pointer is NULL, then its
        // state row is removed; neither may fall back to another tenant's policy.
        let policy_c = database
            .store
            .publish_policy(
                actor,
                request_id(),
                vec![service_use_rule(group_b, fc.service_id)],
                Some(tenant_c),
                now,
            )
            .await;
        assert_eq!(policy_c.unwrap_err(), McpError::InvalidInput);
        let group_c = database.group_for(tenant_c, "pol-readers-c").await;
        database
            .store
            .publish_policy(
                actor,
                request_id(),
                vec![service_use_rule(group_c, fc.service_id)],
                Some(tenant_c),
                now,
            )
            .await
            .expect("publish tenant c policy");
        sqlx::query("UPDATE mcp_policy_state SET current_release_id = NULL WHERE tenant_id = $1")
            .bind(tenant_c)
            .execute(&database.store.pool)
            .await
            .expect("clear tenant c current release");

        assert_eq!(
            database
                .store
                .current_policy(None)
                .await
                .expect("default current policy")
                .expect("default policy exists")
                .id,
            policy_default.id
        );
        assert_eq!(
            database
                .store
                .current_policy(Some(tenant_a))
                .await
                .expect("tenant a current policy")
                .expect("tenant a policy exists")
                .id,
            policy_a.id
        );
        assert!(
            database
                .store
                .current_policy(Some(tenant_b))
                .await
                .expect("tenant b current policy")
                .is_none()
        );
        assert!(
            database
                .store
                .current_policy(Some(tenant_c))
                .await
                .expect("tenant c current policy")
                .is_none()
        );
        assert_eq!(
            database
                .store
                .current_policy(Some(Uuid::new_v4()))
                .await
                .unwrap_err(),
            McpError::NotFound
        );

        let snapshot_data = database
            .store
            .load_snapshot()
            .await
            .expect("load multi-tenant snapshot data");
        assert_eq!(snapshot_data.mcp.policies.len(), 2);
        assert_eq!(
            snapshot_data.mcp.policies.get("default").map(|p| p.id),
            Some(policy_default.id)
        );
        assert_eq!(
            snapshot_data.mcp.policies.get("mcp-pol-a").map(|p| p.id),
            Some(policy_a.id)
        );
        assert!(!snapshot_data.mcp.policies.contains_key("mcp-pol-b"));
        assert!(!snapshot_data.mcp.policies.contains_key("mcp-pol-c"));

        sqlx::query("DELETE FROM mcp_policy_state WHERE tenant_id = $1")
            .bind(tenant_c)
            .execute(&database.store.pool)
            .await
            .expect("delete tenant c policy state row");
        let snapshot_data_without_state_row = database
            .store
            .load_snapshot()
            .await
            .expect("load snapshot without tenant c state row");
        assert!(
            !snapshot_data_without_state_row
                .mcp
                .policies
                .contains_key("mcp-pol-c")
        );
        assert!(
            !snapshot_data_without_state_row
                .mcp
                .policies
                .contains_key("mcp-pol-b")
        );

        let snapshot = AssetSnapshot::build(snapshot_data_without_state_row)
            .expect("multi-tenant snapshot builds cleanly");
        let default_mcp = snapshot.mcp_for_tenant("default").expect("default mcp");
        assert_eq!(
            default_mcp.policy().map(|policy| policy.id),
            Some(policy_default.id)
        );
        let a_mcp = snapshot.mcp_for_tenant("mcp-pol-a").expect("tenant a mcp");
        assert_eq!(a_mcp.policy().map(|policy| policy.id), Some(policy_a.id));
        assert!(a_mcp.policy().is_some_and(|policy| policy.authorize(
            &[group_a],
            fa.service_id,
            McpAction::ToolInvoke,
            Some(fa.tool_version_id)
        )));
        let b_mcp = snapshot.mcp_for_tenant("mcp-pol-b").expect("tenant b mcp");
        assert!(b_mcp.policy().is_none());
        assert!(!crate::domain::policy::authorize(
            b_mcp.policy(),
            &[group_default, group_a],
            fb.service_id,
            McpAction::ServiceUse,
            None
        ));
        assert!(snapshot.mcp_for_tenant("missing-tenant").is_none());

        database.cleanup().await;
    }
}
