use std::collections::BTreeMap;

use async_trait::async_trait;
use serde_json::Value;
use sqlx::{FromRow, Postgres, QueryBuilder};
use time::OffsetDateTime;
use uuid::Uuid;

use super::{
    NewAuditEvent, PgTransaction, PostgresStore, escape_like_pattern, insert_audit_event,
    pagination,
};
use crate::{
    application::llm::{
        AccountModelView, ApiKeyPolicyView, BalanceView, DataPlaneAuthMethod, GovernanceStore,
        GroupMemberPage, GroupMemberQuery, GroupMemberView, GroupSource, GroupView, LlmError,
        QuotaAdjustment, UsageBreakdownPage, UsageBreakdownQuery, UsageListFilter, UsageListQuery,
        UsagePage, UsageSummary, UsageSummaryQuery, UsageView,
    },
    domain::{
        identity::UserStatus,
        pricing::{Currency, ModelPricing},
        quota::TokenUsage,
    },
};

type GovernanceResult<T> = Result<T, LlmError>;

#[derive(FromRow)]
struct AccountModelRow {
    id: Uuid,
    name: String,
    display_name: Option<String>,
    created_at: OffsetDateTime,
    max_context_tokens: i64,
    max_request_bytes: i64,
    pricing_currency: String,
    price_input_micros: i64,
    price_output_micros: i64,
    price_cache_creation_input_micros: i64,
    price_cache_read_input_micros: i64,
}

impl TryFrom<AccountModelRow> for AccountModelView {
    type Error = LlmError;

    fn try_from(row: AccountModelRow) -> GovernanceResult<Self> {
        Ok(Self {
            id: row.id,
            name: row.name,
            display_name: row.display_name,
            created_at: row.created_at,
            max_context_tokens: u32::try_from(row.max_context_tokens)
                .map_err(|_| LlmError::StoreUnavailable)?,
            max_request_bytes: u32::try_from(row.max_request_bytes)
                .map_err(|_| LlmError::StoreUnavailable)?,
            pricing: pricing_from_columns(
                &row.pricing_currency,
                row.price_input_micros,
                row.price_output_micros,
                row.price_cache_creation_input_micros,
                row.price_cache_read_input_micros,
            )?,
        })
    }
}

fn pricing_from_columns(
    currency: &str,
    input: i64,
    output: i64,
    cache_creation_input: i64,
    cache_read_input: i64,
) -> GovernanceResult<ModelPricing> {
    let pricing = ModelPricing {
        currency: Currency::from_str(currency).ok_or(LlmError::StoreUnavailable)?,
        input,
        output,
        cache_creation_input,
        cache_read_input,
    };
    pricing.validate().map_err(|_| LlmError::StoreUnavailable)?;
    Ok(pricing)
}

#[derive(FromRow)]
struct ApiKeyPolicyRow {
    tenant_enabled: bool,
    user_enabled: bool,
}

impl From<ApiKeyPolicyRow> for ApiKeyPolicyView {
    fn from(row: ApiKeyPolicyRow) -> Self {
        Self {
            tenant_enabled: row.tenant_enabled,
            user_enabled: row.user_enabled,
        }
    }
}

#[derive(FromRow)]
struct GroupRow {
    id: Uuid,
    name: String,
    source: String,
    member_count: i64,
    created_at: OffsetDateTime,
    updated_at: OffsetDateTime,
}

#[derive(FromRow)]
struct LockedGroupRow {
    id: Uuid,
    tenant_id: Uuid,
    name: String,
    source: String,
}

#[derive(FromRow)]
struct GroupMemberRow {
    id: Uuid,
    display_name: String,
    email: Option<String>,
    status: String,
}

impl TryFrom<GroupMemberRow> for GroupMemberView {
    type Error = LlmError;

    fn try_from(row: GroupMemberRow) -> GovernanceResult<Self> {
        let status = match row.status.as_str() {
            "active" => UserStatus::Active,
            "disabled" => UserStatus::Disabled,
            _ => return Err(LlmError::StoreUnavailable),
        };
        Ok(Self {
            id: row.id,
            display_name: row.display_name,
            email: row.email,
            status,
        })
    }
}

#[derive(FromRow)]
struct GroupGrantRow {
    group_id: Uuid,
    model_asset_id: Uuid,
}

#[derive(FromRow)]
struct BalanceRow {
    currency: String,
    balance_micros: i64,
    reserved_micros: i64,
}

impl TryFrom<BalanceRow> for BalanceView {
    type Error = LlmError;

    fn try_from(row: BalanceRow) -> GovernanceResult<Self> {
        Ok(Self {
            currency: Currency::from_str(&row.currency).ok_or(LlmError::StoreUnavailable)?,
            balance: row.balance_micros,
            reserved: row.reserved_micros,
        })
    }
}

#[derive(FromRow)]
struct UsageRow {
    id: Uuid,
    request_id: String,
    auth_method: String,
    api_key_id: Option<Uuid>,
    logical_model: String,
    route_id: Option<Uuid>,
    channel_id: Option<Uuid>,
    matched_group_id: Option<Uuid>,
    matched_group_name: Option<String>,
    route_selection: Option<String>,
    route_priority: Option<i32>,
    status: String,
    error_code: Option<String>,
    max_tokens: i64,
    currency: String,
    price_input_micros: i64,
    price_output_micros: i64,
    price_cache_creation_input_micros: i64,
    price_cache_read_input_micros: i64,
    reserved_micros: i64,
    charged_micros: Option<i64>,
    charge_basis: Option<String>,
    input_tokens: Option<i64>,
    output_tokens: Option<i64>,
    cache_creation_input_tokens: Option<i64>,
    cache_read_input_tokens: Option<i64>,
    usage_source: String,
    created_at: OffsetDateTime,
    first_byte_at: Option<OffsetDateTime>,
    ended_at: Option<OffsetDateTime>,
    ttft_ms: Option<i64>,
    duration_ms: Option<i64>,
}

impl TryFrom<UsageRow> for UsageView {
    type Error = LlmError;

    fn try_from(row: UsageRow) -> GovernanceResult<Self> {
        let auth_method = match row.auth_method.as_str() {
            "oidc" => DataPlaneAuthMethod::Oidc,
            "api_key" => DataPlaneAuthMethod::ApiKey,
            _ => return Err(LlmError::StoreUnavailable),
        };
        if !matches!(
            row.status.as_str(),
            "pending" | "unknown" | "succeeded" | "failed" | "incomplete"
        ) || !matches!(
            row.usage_source.as_str(),
            "provider" | "partial" | "missing"
        ) || row.max_tokens <= 0
            || row.reserved_micros <= 0
            || row.charged_micros.is_some_and(|charged| charged < 0)
            || row
                .charge_basis
                .as_deref()
                .is_some_and(|basis| !matches!(basis, "usage" | "reservation" | "none"))
        {
            return Err(LlmError::StoreUnavailable);
        }

        Ok(Self {
            id: row.id,
            request_id: row.request_id,
            auth_method,
            api_key_id: row.api_key_id,
            logical_model: row.logical_model,
            route_id: row.route_id,
            channel_id: row.channel_id,
            matched_group_id: row.matched_group_id,
            matched_group_name: row.matched_group_name,
            route_selection: row.route_selection,
            route_priority: row
                .route_priority
                .map(u32::try_from)
                .transpose()
                .map_err(|_| LlmError::StoreUnavailable)?,
            status: row.status,
            error_code: row.error_code,
            max_tokens: row.max_tokens,
            currency: Currency::from_str(&row.currency).ok_or(LlmError::StoreUnavailable)?,
            pricing: pricing_from_columns(
                &row.currency,
                row.price_input_micros,
                row.price_output_micros,
                row.price_cache_creation_input_micros,
                row.price_cache_read_input_micros,
            )?,
            reserved_micros: row.reserved_micros,
            charged_micros: row.charged_micros,
            charge_basis: row.charge_basis,
            usage: TokenUsage {
                input: non_negative_option(row.input_tokens)?,
                output: non_negative_option(row.output_tokens)?,
                cache_creation_input: non_negative_option(row.cache_creation_input_tokens)?,
                cache_read_input: non_negative_option(row.cache_read_input_tokens)?,
            },
            usage_source: row.usage_source,
            created_at: row.created_at,
            first_byte_at: row.first_byte_at,
            ended_at: row.ended_at,
            ttft_ms: optional_milliseconds(row.ttft_ms)?,
            duration_ms: optional_milliseconds(row.duration_ms)?,
        })
    }
}

fn non_negative_option(value: Option<i64>) -> GovernanceResult<Option<i64>> {
    if value.is_some_and(|value| value < 0) {
        return Err(LlmError::StoreUnavailable);
    }
    Ok(value)
}

fn optional_milliseconds(value: Option<i64>) -> GovernanceResult<Option<u64>> {
    value
        .map(u64::try_from)
        .transpose()
        .map_err(|_| LlmError::StoreUnavailable)
}

fn uuid_strings(ids: &[Uuid]) -> Vec<String> {
    ids.iter().map(Uuid::to_string).collect()
}

async fn record_audit(
    transaction: &mut PgTransaction,
    event_type: &'static str,
    actor_user_id: Uuid,
    subject_user_id: Option<Uuid>,
    request_id: String,
    occurred_at: OffsetDateTime,
    details: BTreeMap<String, Value>,
) -> GovernanceResult<()> {
    insert_audit_event(
        &mut **transaction,
        NewAuditEvent {
            event_type,
            actor_user_id: Some(actor_user_id),
            subject_user_id,
            result: "success",
            request_id,
            occurred_at,
            details,
        },
    )
    .await
    .map_err(|_| LlmError::StoreUnavailable)
}

#[allow(clippy::too_many_arguments)]
async fn record_scoped_audit(
    transaction: &mut PgTransaction,
    tenant_id: Uuid,
    event_type: &'static str,
    actor_user_id: Uuid,
    subject_user_id: Option<Uuid>,
    request_id: String,
    occurred_at: OffsetDateTime,
    details: BTreeMap<String, Value>,
) -> GovernanceResult<()> {
    super::insert_audit_event_for_tenant(
        &mut **transaction,
        NewAuditEvent {
            event_type,
            actor_user_id: Some(actor_user_id),
            subject_user_id,
            result: "success",
            request_id,
            occurred_at,
            details,
        },
        tenant_id,
    )
    .await
    .map_err(|_| LlmError::StoreUnavailable)
}

// Unique violations (23505) and foreign key violations (23503) both map to
// Conflict. In particular, a concurrent transaction can insert a Route, API
// key or policy referencing a group between our in-transaction reference check
// and DELETE; its foreign key violation (NO ACTION) must surface as 409 rather
// than 503 so callers re-check references instead of treating it as an outage.
fn group_write_error(error: &sqlx::Error) -> LlmError {
    let code = error
        .as_database_error()
        .and_then(|database| database.code());
    match code.as_deref() {
        Some("23505" | "23503") => LlmError::Conflict,
        _ => LlmError::StoreUnavailable,
    }
}

fn group_view_from_row(row: GroupRow, mut model_ids: Vec<Uuid>) -> GovernanceResult<GroupView> {
    model_ids.sort_unstable();
    model_ids.dedup();
    Ok(GroupView {
        id: row.id,
        name: row.name,
        source: GroupSource::from_str(&row.source).ok_or(LlmError::StoreUnavailable)?,
        member_count: u64::try_from(row.member_count).map_err(|_| LlmError::StoreUnavailable)?,
        model_ids,
        created_at: row.created_at,
        updated_at: row.updated_at,
    })
}

async fn load_group_view(
    transaction: &mut PgTransaction,
    group_id: Uuid,
) -> GovernanceResult<GroupView> {
    let row = sqlx::query_as::<_, GroupRow>(
        "SELECT g.id, g.name, g.source, g.created_at, g.updated_at,
                (SELECT count(*)::bigint FROM user_group_memberships ugm
                 WHERE ugm.group_id = g.id) AS member_count
         FROM \"groups\" g
         JOIN tenants t ON t.id = g.tenant_id
         WHERE g.id = $1",
    )
    .bind(group_id)
    .fetch_optional(&mut **transaction)
    .await
    .map_err(|_| LlmError::StoreUnavailable)?
    .ok_or(LlmError::NotFound)?;
    let model_ids = sqlx::query_scalar::<_, Uuid>(
        "SELECT model_asset_id FROM group_model_grants WHERE group_id = $1 ORDER BY model_asset_id",
    )
    .bind(group_id)
    .fetch_all(&mut **transaction)
    .await
    .map_err(|_| LlmError::StoreUnavailable)?;
    group_view_from_row(row, model_ids)
}

async fn lock_group(
    transaction: &mut PgTransaction,
    group_id: Uuid,
) -> GovernanceResult<LockedGroupRow> {
    sqlx::query_as::<_, LockedGroupRow>(
        "SELECT g.id, g.tenant_id, g.name, g.source
         FROM \"groups\" g
         JOIN tenants t ON t.id = g.tenant_id
         WHERE g.id = $1
         FOR UPDATE OF g",
    )
    .bind(group_id)
    .fetch_optional(&mut **transaction)
    .await
    .map_err(|_| LlmError::StoreUnavailable)?
    .ok_or(LlmError::NotFound)
}

fn ensure_local_group(group: &LockedGroupRow) -> GovernanceResult<()> {
    if group.source != "local" {
        return Err(LlmError::Conflict);
    }
    Ok(())
}

fn push_group_member_search(builder: &mut QueryBuilder<Postgres>, search: Option<&str>) {
    if let Some(search) = search {
        let pattern = format!("%{}%", escape_like_pattern(search));
        builder.push(" AND (u.display_name ILIKE ");
        builder.push_bind(pattern.clone());
        builder.push(" ESCAPE '\\' OR u.email ILIKE ");
        builder.push_bind(pattern);
        builder.push(" ESCAPE '\\')");
    }
}

#[async_trait]
impl GovernanceStore for PostgresStore {
    async fn account_models(
        &self,
        user_id: Uuid,
        route_group_id: Option<Uuid>,
    ) -> GovernanceResult<Vec<AccountModelView>> {
        sqlx::query_as::<_, AccountModelRow>(
            "SELECT DISTINCT a.id, a.name, m.display_name, a.created_at,
                    m.max_context_tokens, m.max_request_bytes,
                    m.pricing_currency, m.price_input_micros, m.price_output_micros,
                    m.price_cache_creation_input_micros, m.price_cache_read_input_micros
             FROM users u
             JOIN user_group_memberships ugm ON ugm.user_id = u.id
             JOIN \"groups\" g ON g.id = ugm.group_id AND g.tenant_id = u.tenant_id
             JOIN group_model_grants model_grant ON model_grant.group_id = g.id
             JOIN assets a
               ON a.id = model_grant.model_asset_id
              AND a.tenant_id = u.tenant_id
             JOIN model_assets m ON m.asset_id = a.id
              WHERE u.id = $1
                AND u.status = 'active'
                AND ($2::uuid IS NULL OR g.id = $2)
                AND a.kind = 'model'
               AND a.disabled_at IS NULL
             ORDER BY a.name, a.id",
        )
        .bind(user_id)
        .bind(route_group_id)
        .fetch_all(&self.pool)
        .await
        .map_err(|_| LlmError::StoreUnavailable)?
        .into_iter()
        .map(AccountModelView::try_from)
        .collect()
    }

    async fn api_key_policy(&self, user_id: Uuid) -> GovernanceResult<ApiKeyPolicyView> {
        sqlx::query_as::<_, ApiKeyPolicyRow>(
            "SELECT t.api_keys_enabled AS tenant_enabled,
                    u.api_keys_enabled AS user_enabled
             FROM users u
             JOIN tenants t ON t.id = u.tenant_id
              WHERE u.id = $1",
        )
        .bind(user_id)
        .fetch_optional(&self.pool)
        .await
        .map_err(|_| LlmError::StoreUnavailable)?
        .map(ApiKeyPolicyView::from)
        .ok_or(LlmError::NotFound)
    }

    async fn tenant_api_keys_enabled(&self, tenant_id: Option<Uuid>) -> GovernanceResult<bool> {
        sqlx::query_scalar::<_, bool>(
            "SELECT api_keys_enabled FROM tenants
             WHERE ($1::uuid IS NULL AND slug = 'default') OR id = $1",
        )
        .bind(tenant_id)
        .fetch_optional(&self.pool)
        .await
        .map_err(|_| LlmError::StoreUnavailable)?
        .ok_or(LlmError::NotFound)
    }

    async fn set_tenant_api_keys_enabled(
        &self,
        actor_user_id: Uuid,
        tenant_id: Option<Uuid>,
        enabled: bool,
        request_id: String,
    ) -> GovernanceResult<()> {
        let now = OffsetDateTime::now_utc();
        let mut transaction = self
            .pool
            .begin()
            .await
            .map_err(|_| LlmError::StoreUnavailable)?;
        let (tenant_id, tenant_slug, before) = sqlx::query_as::<_, (Uuid, String, bool)>(
            "SELECT id, slug, api_keys_enabled FROM tenants
             WHERE ($1::uuid IS NULL AND slug = 'default') OR id = $1
             FOR UPDATE",
        )
        .bind(tenant_id)
        .fetch_optional(&mut *transaction)
        .await
        .map_err(|_| LlmError::StoreUnavailable)?
        .ok_or(LlmError::NotFound)?;
        let updated =
            sqlx::query("UPDATE tenants SET api_keys_enabled = $1, updated_at = $2 WHERE id = $3")
                .bind(enabled)
                .bind(now)
                .bind(tenant_id)
                .execute(&mut *transaction)
                .await
                .map_err(|_| LlmError::StoreUnavailable)?
                .rows_affected();
        if updated != 1 {
            return Err(LlmError::StoreUnavailable);
        }
        super::insert_audit_event_for_tenant(
            &mut *transaction,
            super::NewAuditEvent {
                event_type: "tenant.api_keys.update",
                actor_user_id: Some(actor_user_id),
                subject_user_id: None,
                result: "success",
                request_id,
                occurred_at: now,
                details: BTreeMap::from([
                    ("tenant".to_owned(), tenant_slug.into()),
                    (
                        "before".to_owned(),
                        serde_json::json!({ "api_keys_enabled": before }),
                    ),
                    (
                        "after".to_owned(),
                        serde_json::json!({ "api_keys_enabled": enabled }),
                    ),
                ]),
            },
            tenant_id,
        )
        .await
        .map_err(|_| LlmError::StoreUnavailable)?;
        transaction
            .commit()
            .await
            .map_err(|_| LlmError::StoreUnavailable)
    }

    async fn set_user_api_keys_enabled(
        &self,
        actor_user_id: Uuid,
        target_user_id: Uuid,
        enabled: bool,
        request_id: String,
    ) -> GovernanceResult<()> {
        let now = OffsetDateTime::now_utc();
        let mut transaction = self
            .pool
            .begin()
            .await
            .map_err(|_| LlmError::StoreUnavailable)?;
        let before = sqlx::query_scalar::<_, bool>(
            "SELECT u.api_keys_enabled
             FROM users u
             JOIN tenants t ON t.id = u.tenant_id
             WHERE u.id = $1
             FOR UPDATE OF u",
        )
        .bind(target_user_id)
        .fetch_optional(&mut *transaction)
        .await
        .map_err(|_| LlmError::StoreUnavailable)?
        .ok_or(LlmError::NotFound)?;
        let updated =
            sqlx::query("UPDATE users SET api_keys_enabled = $2, updated_at = $3 WHERE id = $1")
                .bind(target_user_id)
                .bind(enabled)
                .bind(now)
                .execute(&mut *transaction)
                .await
                .map_err(|_| LlmError::StoreUnavailable)?
                .rows_affected();
        if updated != 1 {
            return Err(LlmError::StoreUnavailable);
        }
        record_audit(
            &mut transaction,
            "user.api_keys.update",
            actor_user_id,
            Some(target_user_id),
            request_id,
            now,
            BTreeMap::from([
                (
                    "target_user_id".to_owned(),
                    target_user_id.to_string().into(),
                ),
                (
                    "before".to_owned(),
                    serde_json::json!({ "api_keys_enabled": before }),
                ),
                (
                    "after".to_owned(),
                    serde_json::json!({ "api_keys_enabled": enabled }),
                ),
            ]),
        )
        .await?;
        transaction
            .commit()
            .await
            .map_err(|_| LlmError::StoreUnavailable)
    }

    async fn list_groups(&self, tenant_id: Option<Uuid>) -> GovernanceResult<Vec<GroupView>> {
        let groups = sqlx::query_as::<_, GroupRow>(
            "SELECT g.id, g.name, g.source, g.created_at, g.updated_at,
                    (SELECT count(*)::bigint FROM user_group_memberships ugm
                     WHERE ugm.group_id = g.id) AS member_count
             FROM \"groups\" g
             JOIN tenants t ON t.id = g.tenant_id
             WHERE ($1::uuid IS NULL AND t.slug = 'default') OR t.id = $1
             ORDER BY g.name, g.id",
        )
        .bind(tenant_id)
        .fetch_all(&self.pool)
        .await
        .map_err(|_| LlmError::StoreUnavailable)?;
        if groups.is_empty() {
            return Ok(Vec::new());
        }

        let group_ids = groups.iter().map(|group| group.id).collect::<Vec<_>>();
        let grant_rows = sqlx::query_as::<_, GroupGrantRow>(
            "SELECT group_id, model_asset_id
             FROM group_model_grants
             WHERE group_id = ANY($1)
             ORDER BY group_id, model_asset_id",
        )
        .bind(group_ids)
        .fetch_all(&self.pool)
        .await
        .map_err(|_| LlmError::StoreUnavailable)?;
        let mut grants = BTreeMap::<Uuid, Vec<Uuid>>::new();
        for row in grant_rows {
            grants
                .entry(row.group_id)
                .or_default()
                .push(row.model_asset_id);
        }

        groups
            .into_iter()
            .map(|group| {
                let model_ids = grants.remove(&group.id).unwrap_or_default();
                group_view_from_row(group, model_ids)
            })
            .collect()
    }

    async fn create_group(
        &self,
        actor_user_id: Uuid,
        tenant_id: Option<Uuid>,
        name: String,
        request_id: String,
    ) -> GovernanceResult<GroupView> {
        let now = OffsetDateTime::now_utc();
        let mut transaction = self
            .pool
            .begin()
            .await
            .map_err(|_| LlmError::StoreUnavailable)?;
        let tenant_id = sqlx::query_scalar::<_, Uuid>(
            "SELECT id FROM tenants
             WHERE (($1::uuid IS NULL AND slug = 'default') OR id = $1)
               AND status = 'active'",
        )
        .bind(tenant_id)
        .fetch_optional(&mut *transaction)
        .await
        .map_err(|_| LlmError::StoreUnavailable)?
        .ok_or(LlmError::NotFound)?;
        let source = GroupSource::Local;
        let group_id = sqlx::query_scalar::<_, Uuid>(
            "INSERT INTO \"groups\" (tenant_id, source, name, created_at, updated_at)
             VALUES ($1, $2, $3, $4, $4)
             RETURNING id",
        )
        .bind(tenant_id)
        .bind(source.as_str())
        .bind(&name)
        .bind(now)
        .fetch_one(&mut *transaction)
        .await
        .map_err(|error| group_write_error(&error))?;
        record_scoped_audit(
            &mut transaction,
            tenant_id,
            "group.create",
            actor_user_id,
            None,
            request_id,
            now,
            BTreeMap::from([
                ("group_id".to_owned(), group_id.to_string().into()),
                ("before".to_owned(), Value::Null),
                (
                    "after".to_owned(),
                    serde_json::json!({ "name": name, "source": source.as_str() }),
                ),
            ]),
        )
        .await?;
        let view = load_group_view(&mut transaction, group_id).await?;
        transaction
            .commit()
            .await
            .map_err(|_| LlmError::StoreUnavailable)?;
        Ok(view)
    }

    async fn update_group(
        &self,
        actor_user_id: Uuid,
        group_id: Uuid,
        name: String,
        request_id: String,
    ) -> GovernanceResult<GroupView> {
        let now = OffsetDateTime::now_utc();
        let mut transaction = self
            .pool
            .begin()
            .await
            .map_err(|_| LlmError::StoreUnavailable)?;
        let group = lock_group(&mut transaction, group_id).await?;
        ensure_local_group(&group)?;
        sqlx::query("UPDATE \"groups\" SET name = $2, updated_at = $3 WHERE id = $1")
            .bind(group.id)
            .bind(&name)
            .bind(now)
            .execute(&mut *transaction)
            .await
            .map_err(|error| group_write_error(&error))?;
        record_scoped_audit(
            &mut transaction,
            group.tenant_id,
            "group.update",
            actor_user_id,
            None,
            request_id,
            now,
            BTreeMap::from([
                ("group_id".to_owned(), group_id.to_string().into()),
                (
                    "before".to_owned(),
                    serde_json::json!({ "name": group.name }),
                ),
                ("after".to_owned(), serde_json::json!({ "name": name })),
            ]),
        )
        .await?;
        let view = load_group_view(&mut transaction, group_id).await?;
        transaction
            .commit()
            .await
            .map_err(|_| LlmError::StoreUnavailable)?;
        Ok(view)
    }

    async fn delete_group(
        &self,
        actor_user_id: Uuid,
        group_id: Uuid,
        request_id: String,
    ) -> GovernanceResult<()> {
        let now = OffsetDateTime::now_utc();
        let mut transaction = self
            .pool
            .begin()
            .await
            .map_err(|_| LlmError::StoreUnavailable)?;
        let group = lock_group(&mut transaction, group_id).await?;
        ensure_local_group(&group)?;
        let referenced = sqlx::query_scalar::<_, bool>(
            "SELECT EXISTS (SELECT 1 FROM user_group_memberships WHERE group_id = $1)
                 OR EXISTS (SELECT 1 FROM group_model_grants WHERE group_id = $1)
                 OR EXISTS (SELECT 1 FROM route_assets WHERE user_group_id = $1)
                 OR EXISTS (SELECT 1 FROM user_api_keys WHERE route_group_id = $1)
                 OR EXISTS (SELECT 1 FROM mcp_policy_rules WHERE group_id = $1)
                 OR EXISTS (SELECT 1 FROM message_calls WHERE matched_group_id = $1)",
        )
        .bind(group.id)
        .fetch_one(&mut *transaction)
        .await
        .map_err(|_| LlmError::StoreUnavailable)?;
        if referenced {
            return Err(LlmError::Conflict);
        }
        record_scoped_audit(
            &mut transaction,
            group.tenant_id,
            "group.delete",
            actor_user_id,
            None,
            request_id,
            now,
            BTreeMap::from([
                ("group_id".to_owned(), group_id.to_string().into()),
                (
                    "before".to_owned(),
                    serde_json::json!({ "name": group.name, "source": "local" }),
                ),
                ("after".to_owned(), Value::Null),
            ]),
        )
        .await?;
        let deleted = sqlx::query("DELETE FROM \"groups\" WHERE id = $1")
            .bind(group.id)
            .execute(&mut *transaction)
            .await
            .map_err(|error| group_write_error(&error))?
            .rows_affected();
        if deleted != 1 {
            return Err(LlmError::StoreUnavailable);
        }
        transaction
            .commit()
            .await
            .map_err(|_| LlmError::StoreUnavailable)
    }

    async fn group_members(
        &self,
        group_id: Uuid,
        query: GroupMemberQuery,
    ) -> GovernanceResult<GroupMemberPage> {
        let exists = sqlx::query_scalar::<_, bool>(
            "SELECT EXISTS (
                 SELECT 1 FROM \"groups\" g
                 JOIN tenants t ON t.id = g.tenant_id
                 WHERE g.id = $1
             )",
        )
        .bind(group_id)
        .fetch_one(&self.pool)
        .await
        .map_err(|_| LlmError::StoreUnavailable)?;
        if !exists {
            return Err(LlmError::NotFound);
        }

        let mut count = QueryBuilder::<Postgres>::new(
            "SELECT count(*)::bigint FROM user_group_memberships ugm
             JOIN users u ON u.id = ugm.user_id
             WHERE ugm.group_id = ",
        );
        count.push_bind(group_id);
        push_group_member_search(&mut count, query.query.as_deref());
        let total = count
            .build_query_scalar::<i64>()
            .fetch_one(&self.pool)
            .await
            .map_err(|_| LlmError::StoreUnavailable)?;
        let total = u64::try_from(total).map_err(|_| LlmError::StoreUnavailable)?;
        let (limit, offset) =
            pagination(query.page, query.page_size).map_err(|_| LlmError::InvalidRequest)?;

        let mut items = QueryBuilder::<Postgres>::new(
            "SELECT u.id, u.display_name, u.email, u.status
             FROM user_group_memberships ugm
             JOIN users u ON u.id = ugm.user_id
             WHERE ugm.group_id = ",
        );
        items.push_bind(group_id);
        push_group_member_search(&mut items, query.query.as_deref());
        items.push(" ORDER BY u.display_name, u.id LIMIT ");
        items.push_bind(limit);
        items.push(" OFFSET ");
        items.push_bind(offset);
        let items = items
            .build_query_as::<GroupMemberRow>()
            .fetch_all(&self.pool)
            .await
            .map_err(|_| LlmError::StoreUnavailable)?
            .into_iter()
            .map(GroupMemberView::try_from)
            .collect::<GovernanceResult<Vec<_>>>()?;

        Ok(GroupMemberPage {
            items,
            page: query.page,
            page_size: query.page_size,
            total,
        })
    }

    async fn replace_group_members(
        &self,
        actor_user_id: Uuid,
        group_id: Uuid,
        mut user_ids: Vec<Uuid>,
        request_id: String,
    ) -> GovernanceResult<GroupView> {
        user_ids.sort_unstable();
        user_ids.dedup();
        if user_ids.iter().any(Uuid::is_nil) || user_ids.len() > 1000 {
            return Err(LlmError::InvalidRequest);
        }
        let now = OffsetDateTime::now_utc();
        let mut transaction = self
            .pool
            .begin()
            .await
            .map_err(|_| LlmError::StoreUnavailable)?;
        let group = lock_group(&mut transaction, group_id).await?;
        ensure_local_group(&group)?;

        if !user_ids.is_empty() {
            let valid_user_ids = sqlx::query_scalar::<_, Uuid>(
                "SELECT id
                 FROM users
                 WHERE tenant_id = $1 AND id = ANY($2)
                 ORDER BY id
                 FOR SHARE",
            )
            .bind(group.tenant_id)
            .bind(&user_ids)
            .fetch_all(&mut *transaction)
            .await
            .map_err(|_| LlmError::StoreUnavailable)?;
            if valid_user_ids != user_ids {
                return Err(LlmError::InvalidRequest);
            }
        }

        let before = sqlx::query_scalar::<_, Uuid>(
            "SELECT user_id FROM user_group_memberships WHERE group_id = $1 ORDER BY user_id",
        )
        .bind(group_id)
        .fetch_all(&mut *transaction)
        .await
        .map_err(|_| LlmError::StoreUnavailable)?;
        sqlx::query("DELETE FROM user_group_memberships WHERE group_id = $1")
            .bind(group_id)
            .execute(&mut *transaction)
            .await
            .map_err(|_| LlmError::StoreUnavailable)?;
        if !user_ids.is_empty() {
            let mut insert = QueryBuilder::<Postgres>::new(
                "INSERT INTO user_group_memberships (user_id, group_id, created_at) ",
            );
            insert.push_values(user_ids.iter(), |mut row, user_id| {
                row.push_bind(*user_id).push_bind(group_id).push_bind(now);
            });
            insert
                .build()
                .execute(&mut *transaction)
                .await
                .map_err(|_| LlmError::StoreUnavailable)?;
        }
        sqlx::query("UPDATE \"groups\" SET updated_at = $2 WHERE id = $1")
            .bind(group_id)
            .bind(now)
            .execute(&mut *transaction)
            .await
            .map_err(|_| LlmError::StoreUnavailable)?;
        record_scoped_audit(
            &mut transaction,
            group.tenant_id,
            "group.members.replace",
            actor_user_id,
            None,
            request_id,
            now,
            BTreeMap::from([
                ("group_id".to_owned(), group_id.to_string().into()),
                (
                    "before".to_owned(),
                    serde_json::json!({ "user_ids": uuid_strings(&before) }),
                ),
                (
                    "after".to_owned(),
                    serde_json::json!({ "user_ids": uuid_strings(&user_ids) }),
                ),
            ]),
        )
        .await?;
        let view = load_group_view(&mut transaction, group_id).await?;
        transaction
            .commit()
            .await
            .map_err(|_| LlmError::StoreUnavailable)?;
        Ok(view)
    }

    async fn replace_group_models(
        &self,
        actor_user_id: Uuid,
        group_id: Uuid,
        mut model_ids: Vec<Uuid>,
        request_id: String,
    ) -> GovernanceResult<GroupView> {
        model_ids.sort_unstable();
        model_ids.dedup();
        let now = OffsetDateTime::now_utc();
        let mut transaction = self
            .pool
            .begin()
            .await
            .map_err(|_| LlmError::StoreUnavailable)?;
        let group = lock_group(&mut transaction, group_id).await?;

        if !model_ids.is_empty() {
            let valid_model_ids = sqlx::query_scalar::<_, Uuid>(
                "SELECT id
                 FROM assets
                 WHERE tenant_id = $1 AND kind = 'model' AND id = ANY($2)
                 ORDER BY id
                 FOR SHARE",
            )
            .bind(group.tenant_id)
            .bind(&model_ids)
            .fetch_all(&mut *transaction)
            .await
            .map_err(|_| LlmError::StoreUnavailable)?;
            if valid_model_ids != model_ids {
                return Err(LlmError::NotFound);
            }
        }

        let before = sqlx::query_scalar::<_, Uuid>(
            "SELECT model_asset_id
             FROM group_model_grants
             WHERE group_id = $1
             ORDER BY model_asset_id",
        )
        .bind(group_id)
        .fetch_all(&mut *transaction)
        .await
        .map_err(|_| LlmError::StoreUnavailable)?;
        sqlx::query("DELETE FROM group_model_grants WHERE group_id = $1")
            .bind(group_id)
            .execute(&mut *transaction)
            .await
            .map_err(|_| LlmError::StoreUnavailable)?;
        for model_id in &model_ids {
            sqlx::query(
                "INSERT INTO group_model_grants (group_id, model_asset_id, created_at)
                 VALUES ($1, $2, $3)",
            )
            .bind(group_id)
            .bind(model_id)
            .bind(now)
            .execute(&mut *transaction)
            .await
            .map_err(|_| LlmError::StoreUnavailable)?;
        }
        record_scoped_audit(
            &mut transaction,
            group.tenant_id,
            "group.models.replace",
            actor_user_id,
            None,
            request_id,
            now,
            BTreeMap::from([
                ("group_id".to_owned(), group_id.to_string().into()),
                (
                    "before".to_owned(),
                    serde_json::json!({ "model_ids": uuid_strings(&before) }),
                ),
                (
                    "after".to_owned(),
                    serde_json::json!({ "model_ids": uuid_strings(&model_ids) }),
                ),
            ]),
        )
        .await?;
        let view = load_group_view(&mut transaction, group_id).await?;
        transaction
            .commit()
            .await
            .map_err(|_| LlmError::StoreUnavailable)?;
        Ok(view)
    }

    async fn quota(&self, user_id: Uuid) -> GovernanceResult<Vec<BalanceView>> {
        let balances = sqlx::query_as::<_, BalanceRow>(
            "SELECT currency, balance_micros, reserved_micros
             FROM money_accounts
             WHERE user_id = $1
             ORDER BY currency",
        )
        .bind(user_id)
        .fetch_all(&self.pool)
        .await
        .map_err(|_| LlmError::StoreUnavailable)?
        .into_iter()
        .map(BalanceView::try_from)
        .collect::<GovernanceResult<Vec<_>>>()?;
        if balances.is_empty() {
            return Err(LlmError::NotFound);
        }
        Ok(balances)
    }

    async fn adjust_quota(
        &self,
        adjustment: QuotaAdjustment,
    ) -> GovernanceResult<Vec<BalanceView>> {
        let QuotaAdjustment {
            actor_user_id,
            target_user_id,
            operation_id,
            currency,
            delta_micros,
            request_id,
            created_at,
        } = adjustment;
        let mut transaction = self
            .pool
            .begin()
            .await
            .map_err(|_| LlmError::StoreUnavailable)?;
        let current = sqlx::query_as::<_, BalanceRow>(
            "SELECT currency, balance_micros, reserved_micros
             FROM money_accounts
             WHERE user_id = $1 AND currency = $2
             FOR UPDATE",
        )
        .bind(target_user_id)
        .bind(currency.as_str())
        .fetch_optional(&mut *transaction)
        .await
        .map_err(|_| LlmError::StoreUnavailable)?
        .ok_or(LlmError::NotFound)?;
        let current = BalanceView::try_from(current)?;
        let tenant_id = sqlx::query_scalar::<_, Uuid>("SELECT tenant_id FROM users WHERE id = $1")
            .bind(target_user_id)
            .fetch_optional(&mut *transaction)
            .await
            .map_err(|_| LlmError::StoreUnavailable)?
            .ok_or(LlmError::NotFound)?;

        let previous = sqlx::query_as::<_, (String, i64)>(
            "SELECT currency, delta_micros
             FROM balance_adjustments
             WHERE user_id = $1 AND operation_id = $2",
        )
        .bind(target_user_id)
        .bind(operation_id)
        .fetch_optional(&mut *transaction)
        .await
        .map_err(|_| LlmError::StoreUnavailable)?;
        if let Some((previous_currency, previous_delta)) = previous {
            if previous_currency != currency.as_str() || previous_delta != delta_micros {
                return Err(LlmError::Conflict);
            }
            transaction
                .commit()
                .await
                .map_err(|_| LlmError::StoreUnavailable)?;
            return self.quota(target_user_id).await;
        }

        let next_balance = current
            .balance
            .checked_add(delta_micros)
            .ok_or(LlmError::StoreUnavailable)?;
        let updated = sqlx::query(
            "UPDATE money_accounts
             SET balance_micros = $2, updated_at = $3
             WHERE user_id = $1 AND currency = $4",
        )
        .bind(target_user_id)
        .bind(next_balance)
        .bind(created_at)
        .bind(currency.as_str())
        .execute(&mut *transaction)
        .await
        .map_err(|_| LlmError::StoreUnavailable)?
        .rows_affected();
        if updated != 1 {
            return Err(LlmError::StoreUnavailable);
        }
        let adjustment_id = sqlx::query_scalar::<_, Uuid>(
            "INSERT INTO balance_adjustments (
                user_id, tenant_id, currency, operation_id, actor_user_id, delta_micros, request_id, created_at
             ) VALUES ($1, $8, $2, $3, $4, $5, $6, $7)
             RETURNING id",
        )
        .bind(target_user_id)
        .bind(currency.as_str())
        .bind(operation_id)
        .bind(actor_user_id)
        .bind(delta_micros)
        .bind(&request_id)
        .bind(created_at)
        .bind(tenant_id)
        .fetch_one(&mut *transaction)
        .await
        .map_err(|_| LlmError::StoreUnavailable)?;
        sqlx::query(
            "INSERT INTO money_ledger (
                user_id, tenant_id, currency, balance_adjustment_id, kind,
                balance_delta_micros, reserved_delta_micros,
                balance_after_micros, reserved_after_micros, created_at
             ) VALUES ($1, $8, $2, $3, 'adjustment', $4, 0, $5, $6, $7)",
        )
        .bind(target_user_id)
        .bind(currency.as_str())
        .bind(adjustment_id)
        .bind(delta_micros)
        .bind(next_balance)
        .bind(current.reserved)
        .bind(created_at)
        .bind(tenant_id)
        .execute(&mut *transaction)
        .await
        .map_err(|_| LlmError::StoreUnavailable)?;
        record_audit(
            &mut transaction,
            "balance.adjust",
            actor_user_id,
            Some(target_user_id),
            request_id,
            created_at,
            BTreeMap::from([
                (
                    "target_user_id".to_owned(),
                    target_user_id.to_string().into(),
                ),
                ("operation_id".to_owned(), operation_id.to_string().into()),
                ("currency".to_owned(), currency.as_str().into()),
                ("delta_micros".to_owned(), delta_micros.into()),
                (
                    "before".to_owned(),
                    serde_json::json!({
                        "balance_micros": current.balance,
                        "reserved_micros": current.reserved,
                    }),
                ),
                (
                    "after".to_owned(),
                    serde_json::json!({
                        "balance_micros": next_balance,
                        "reserved_micros": current.reserved,
                    }),
                ),
            ]),
        )
        .await?;
        transaction
            .commit()
            .await
            .map_err(|_| LlmError::StoreUnavailable)?;
        self.quota(target_user_id).await
    }

    async fn usage(&self, query: UsageListQuery) -> GovernanceResult<UsagePage> {
        let mut count = QueryBuilder::<Postgres>::new(
            "SELECT count(*)::bigint FROM message_calls WHERE user_id = ",
        );
        count.push_bind(query.user_id);
        push_usage_list_filters(&mut count, &query.filter);
        let total = count
            .build_query_scalar::<i64>()
            .fetch_one(&self.pool)
            .await
            .map_err(|_| LlmError::StoreUnavailable)?;
        let total = u64::try_from(total).map_err(|_| LlmError::StoreUnavailable)?;
        let (limit, offset) =
            pagination(query.page, query.page_size).map_err(|_| LlmError::StoreUnavailable)?;
        let mut items = QueryBuilder::<Postgres>::new(
            "SELECT message_calls.*, route_group.name AS matched_group_name
             FROM message_calls
             LEFT JOIN groups route_group ON route_group.id = message_calls.matched_group_id
             WHERE message_calls.user_id = ",
        );
        items.push_bind(query.user_id);
        push_usage_list_filters(&mut items, &query.filter);
        items.push(" ORDER BY message_calls.created_at DESC, message_calls.id DESC LIMIT ");
        items.push_bind(limit);
        items.push(" OFFSET ");
        items.push_bind(offset);
        let items = items
            .build_query_as::<UsageRow>()
            .fetch_all(&self.pool)
            .await
            .map_err(|_| LlmError::StoreUnavailable)?
            .into_iter()
            .map(UsageView::try_from)
            .collect::<GovernanceResult<Vec<_>>>()?;

        Ok(UsagePage {
            items,
            page: query.page,
            page_size: query.page_size,
            total,
        })
    }

    async fn usage_summary(&self, query: UsageSummaryQuery) -> GovernanceResult<UsageSummary> {
        super::usage::usage_summary(&self.pool, &query).await
    }

    async fn usage_breakdown(
        &self,
        query: UsageBreakdownQuery,
    ) -> GovernanceResult<UsageBreakdownPage> {
        super::usage::usage_breakdown(&self.pool, &query).await
    }
}

fn push_usage_list_filters(builder: &mut QueryBuilder<Postgres>, filter: &UsageListFilter) {
    if let Some(from) = filter.from {
        builder.push(" AND message_calls.created_at >= ");
        builder.push_bind(from);
    }
    if let Some(to) = filter.to {
        builder.push(" AND message_calls.created_at < ");
        builder.push_bind(to);
    }
    if let Some(logical_model) = filter.logical_model.as_deref() {
        builder.push(" AND message_calls.logical_model = ");
        builder.push_bind(logical_model);
    }
    if let Some(status) = filter.status {
        builder.push(" AND message_calls.status = ");
        builder.push_bind(status.as_str());
    }
    if let Some(charge_basis) = filter.charge_basis {
        builder.push(" AND message_calls.charge_basis = ");
        builder.push_bind(charge_basis.as_str());
    }
}

#[cfg(test)]
mod tests {
    use std::borrow::Cow;

    use sqlx::{PgPool, postgres::PgPoolOptions};

    use super::*;
    use crate::application::identity::{AuthStore, VerifiedIdentity};

    struct TestDatabase {
        store: PostgresStore,
        admin: PgPool,
        schema: String,
    }

    impl TestDatabase {
        async fn new() -> Self {
            let url = std::env::var("TIANQI_TEST_DATABASE_URL").expect(
                "TIANQI_TEST_DATABASE_URL must point to an isolated PostgreSQL 18 database",
            );
            let admin = PgPool::connect(&url).await.expect("connect test database");
            let schema = format!("governance_test_{}", Uuid::new_v4().simple());
            // Schema names are generated exclusively from UUID hex digits above.
            sqlx::query(sqlx::AssertSqlSafe(format!("CREATE SCHEMA {schema}")))
                .execute(&admin)
                .await
                .expect("create isolated schema");
            let connection_schema = schema.clone();
            let pool = PgPoolOptions::new()
                .max_connections(2)
                .after_connect(move |connection, _| {
                    let schema = connection_schema.clone();
                    Box::pin(async move {
                        // The schema is the UUID-generated identifier captured above.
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
            let store = PostgresStore::new(pool);
            store.migrate().await.expect("run all migrations");
            Self {
                store,
                admin,
                schema,
            }
        }

        async fn cleanup(self) {
            // The schema was generated from UUID hex digits in TestDatabase::new.
            sqlx::query(sqlx::AssertSqlSafe(format!(
                "DROP SCHEMA {} CASCADE",
                self.schema
            )))
            .execute(&self.admin)
            .await
            .expect("drop isolated schema");
        }
    }

    #[tokio::test]
    #[ignore = "requires an isolated PostgreSQL 18 TIANQI_TEST_DATABASE_URL"]
    async fn account_models_enforces_authorization_tenant_and_ordering() {
        let database = TestDatabase::new().await;
        let default_tenant = Uuid::from_u128(1);
        let other_tenant = Uuid::from_u128(0x1000);
        let active_user = Uuid::from_u128(0x2001);
        let disabled_user = Uuid::from_u128(0x2002);
        let first_group = Uuid::from_u128(0x3001);
        let second_group = Uuid::from_u128(0x3002);
        let other_tenant_group = Uuid::from_u128(0x3003);
        let alpha = Uuid::from_u128(0x4001);
        let zeta = Uuid::from_u128(0x4002);
        let ungranted = Uuid::from_u128(0x4003);
        let disabled = Uuid::from_u128(0x4004);
        let cross_tenant_group_model = Uuid::from_u128(0x4006);
        let other_tenant_model = Uuid::from_u128(0x4007);

        sqlx::query(
            "INSERT INTO tenants (id, slug, name, created_at) VALUES ($1, 'other', 'other', NOW())",
        )
        .bind(other_tenant)
        .execute(&database.store.pool)
        .await
        .expect("insert second tenant");
        sqlx::query(
            "INSERT INTO users (
                id, tenant_id, issuer, subject, display_name, source, status,
                created_at, updated_at
             ) VALUES
                ($1, $3, 'test', 'active-user', 'Active User', 'test', 'active', NOW(), NOW()),
                ($2, $3, 'test', 'disabled-user', 'Disabled User', 'test', 'disabled', NOW(), NOW())",
        )
        .bind(active_user)
        .bind(disabled_user)
        .bind(default_tenant)
        .execute(&database.store.pool)
        .await
        .expect("insert active and disabled users");
        sqlx::query(
            "INSERT INTO \"groups\" (id, tenant_id, name, created_at) VALUES
                ($1, $4, 'first', NOW()),
                ($2, $4, 'second', NOW()),
                ($3, $5, 'other-tenant', NOW())",
        )
        .bind(first_group)
        .bind(second_group)
        .bind(other_tenant_group)
        .bind(default_tenant)
        .bind(other_tenant)
        .execute(&database.store.pool)
        .await
        .expect("insert same-tenant and cross-tenant groups");
        sqlx::query(
            "INSERT INTO user_group_memberships (user_id, group_id, created_at) VALUES
                ($1, $3, NOW()),
                ($1, $4, NOW()),
                ($1, $5, NOW()),
                ($2, $3, NOW()),
                ($2, $4, NOW())",
        )
        .bind(active_user)
        .bind(disabled_user)
        .bind(first_group)
        .bind(second_group)
        .bind(other_tenant_group)
        .execute(&database.store.pool)
        .await
        .expect("insert group memberships");
        sqlx::query(
            "INSERT INTO assets (
                id, tenant_id, kind, name, disabled_at, created_at, updated_at
             ) VALUES
                ($1, $7, 'model', 'alpha-chat', NULL, NOW(), NOW()),
                ($2, $7, 'model', 'zeta-chat', NULL, NOW(), NOW()),
                ($3, $7, 'model', 'ungranted-chat', NULL, NOW(), NOW()),
                ($4, $7, 'model', 'disabled-chat', NOW(), NOW(), NOW()),
                ($5, $7, 'model', 'cross-tenant-group-chat', NULL, NOW(), NOW()),
                ($6, $8, 'model', 'other-tenant-chat', NULL, NOW(), NOW())",
        )
        .bind(alpha)
        .bind(zeta)
        .bind(ungranted)
        .bind(disabled)
        .bind(cross_tenant_group_model)
        .bind(other_tenant_model)
        .bind(default_tenant)
        .bind(other_tenant)
        .execute(&database.store.pool)
        .await
        .expect("insert model assets");

        sqlx::query(
            "INSERT INTO model_assets (
                asset_id, display_name, max_context_tokens, max_request_bytes,
                pricing_currency, price_input_micros, price_output_micros,
                price_cache_creation_input_micros, price_cache_read_input_micros
             ) VALUES
                ($1, 'Alpha Chat', 32000, 262144, 'CNY', 2000000, 8000000, 2500000, 200000),
                ($2, NULL, 64000, 1048576, 'CNY', 2000000, 8000000, 2500000, 200000),
                ($3, NULL, 32000, 262144, 'CNY', 2000000, 8000000, 2500000, 200000),
                ($4, NULL, 32000, 262144, 'CNY', 2000000, 8000000, 2500000, 200000),
                ($5, NULL, 32000, 262144, 'CNY', 2000000, 8000000, 2500000, 200000),
                ($6, NULL, 32000, 262144, 'CNY', 2000000, 8000000, 2500000, 200000)",
        )
        .bind(alpha)
        .bind(zeta)
        .bind(ungranted)
        .bind(disabled)
        .bind(cross_tenant_group_model)
        .bind(other_tenant_model)
        .execute(&database.store.pool)
        .await
        .expect("insert model definitions");
        sqlx::query(
            "INSERT INTO group_model_grants (group_id, model_asset_id, created_at) VALUES
                ($1, $4, NOW()),
                ($2, $4, NOW()),
                ($2, $5, NOW()),
                ($1, $6, NOW()),
                ($3, $7, NOW()),
                ($3, $8, NOW()),
                ($1, $8, NOW())",
        )
        .bind(first_group)
        .bind(second_group)
        .bind(other_tenant_group)
        .bind(alpha)
        .bind(zeta)
        .bind(disabled)
        .bind(cross_tenant_group_model)
        .bind(other_tenant_model)
        .execute(&database.store.pool)
        .await
        .expect("insert duplicate, filtered, and cross-tenant grants");

        let models = database
            .store
            .account_models(active_user, None)
            .await
            .expect("query production account model SQL");
        assert_eq!(
            models,
            vec![
                AccountModelView {
                    id: alpha,
                    name: "alpha-chat".to_owned(),
                    display_name: Some("Alpha Chat".to_owned()),
                    created_at: models[0].created_at,
                    max_context_tokens: 32_000,
                    max_request_bytes: 262_144,
                    pricing: ModelPricing {
                        currency: Currency::Cny,
                        input: 2_000_000,
                        output: 8_000_000,
                        cache_creation_input: 2_500_000,
                        cache_read_input: 200_000,
                    },
                },
                AccountModelView {
                    id: zeta,
                    name: "zeta-chat".to_owned(),
                    display_name: None,
                    created_at: models[1].created_at,
                    max_context_tokens: 64_000,
                    max_request_bytes: 1_048_576,
                    pricing: ModelPricing {
                        currency: Currency::Cny,
                        input: 2_000_000,
                        output: 8_000_000,
                        cache_creation_input: 2_500_000,
                        cache_read_input: 200_000,
                    },
                },
            ],
            "only distinct authorized same-tenant enabled models are returned in order"
        );
        let bound_models = database
            .store
            .account_models(active_user, Some(second_group))
            .await
            .expect("query API-key-bound account models");
        assert_eq!(
            bound_models
                .iter()
                .map(|model| model.name.as_str())
                .collect::<Vec<_>>(),
            ["alpha-chat", "zeta-chat"],
            "a bound API key only sees models granted to its route group"
        );
        assert!(
            database
                .store
                .account_models(active_user, Some(Uuid::new_v4()))
                .await
                .expect("query unknown bound group")
                .is_empty(),
            "an unknown or revoked bound group cannot fall back to all user groups"
        );
        assert!(
            database
                .store
                .account_models(disabled_user, None)
                .await
                .expect("query disabled user's models")
                .is_empty(),
            "a disabled user must receive no models even with direct group grants"
        );
        database.cleanup().await;
    }

    #[derive(Debug)]
    struct MockDatabaseError(Option<&'static str>);

    impl std::fmt::Display for MockDatabaseError {
        fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            formatter.write_str("mock database error")
        }
    }

    impl std::error::Error for MockDatabaseError {}

    impl sqlx::error::DatabaseError for MockDatabaseError {
        fn message(&self) -> &str {
            "mock database error"
        }

        fn code(&self) -> Option<Cow<'_, str>> {
            self.0.map(Into::into)
        }

        fn kind(&self) -> sqlx::error::ErrorKind {
            sqlx::error::ErrorKind::Other
        }

        fn as_error(&self) -> &(dyn std::error::Error + Send + Sync + 'static) {
            self
        }

        fn as_error_mut(&mut self) -> &mut (dyn std::error::Error + Send + Sync + 'static) {
            self
        }

        fn into_error(self: Box<Self>) -> Box<dyn std::error::Error + Send + Sync + 'static> {
            self
        }
    }

    #[test]
    fn group_write_errors_map_unique_and_foreign_key_violations_to_conflict() {
        for code in [Some("23505"), Some("23503")] {
            let error = sqlx::Error::Database(Box::new(MockDatabaseError(code)));
            assert_eq!(group_write_error(&error), LlmError::Conflict);
        }
        for code in [Some("40001"), Some("23514"), None] {
            let error = sqlx::Error::Database(Box::new(MockDatabaseError(code)));
            assert_eq!(group_write_error(&error), LlmError::StoreUnavailable);
        }
    }

    async fn default_tenant_id(pool: &PgPool) -> Uuid {
        sqlx::query_scalar::<_, Uuid>("SELECT id FROM tenants WHERE slug = 'default'")
            .fetch_one(pool)
            .await
            .expect("default tenant id")
    }

    async fn insert_user(
        pool: &PgPool,
        tenant_id: Uuid,
        id: Uuid,
        subject: &str,
        display_name: &str,
        email: Option<&str>,
        status: &str,
    ) {
        sqlx::query(
            "INSERT INTO users (
                id, tenant_id, issuer, subject, display_name, email, source,
                status, created_at, updated_at
             ) VALUES ($1, $2, 'https://idp.example.test', $3, $4, $5, 'oidc', $6, NOW(), NOW())",
        )
        .bind(id)
        .bind(tenant_id)
        .bind(subject)
        .bind(display_name)
        .bind(email)
        .bind(status)
        .execute(pool)
        .await
        .expect("insert test user");
    }

    async fn insert_model(pool: &PgPool, tenant_id: Uuid, id: Uuid, name: &str) {
        sqlx::query(
            "INSERT INTO assets (id, tenant_id, kind, name, created_at, updated_at)
             VALUES ($1, $2, 'model', $3, NOW(), NOW())",
        )
        .bind(id)
        .bind(tenant_id)
        .bind(name)
        .execute(pool)
        .await
        .expect("insert model asset");
        sqlx::query(
            "INSERT INTO model_assets (
                asset_id, max_context_tokens, max_request_bytes,
                pricing_currency, price_input_micros, price_output_micros,
                price_cache_creation_input_micros, price_cache_read_input_micros
             ) VALUES ($1, 32000, 262144, 'CNY', 1000000, 2000000, 0, 0)",
        )
        .bind(id)
        .execute(pool)
        .await
        .expect("insert model definition");
    }

    async fn member_user_ids(store: &PostgresStore, group_id: Uuid) -> Vec<Uuid> {
        let page = store
            .group_members(
                group_id,
                GroupMemberQuery {
                    page: 1,
                    page_size: 100,
                    query: None,
                },
            )
            .await
            .expect("list group members");
        let mut ids = page
            .items
            .into_iter()
            .map(|member| member.id)
            .collect::<Vec<_>>();
        ids.sort_unstable();
        ids
    }

    fn sorted_ids(mut ids: Vec<Uuid>) -> Vec<Uuid> {
        ids.sort_unstable();
        ids
    }

    async fn audit_count(pool: &PgPool, event_type: &str) -> i64 {
        sqlx::query_scalar::<_, i64>(
            "SELECT count(*)::bigint FROM audit_events WHERE event_type = $1",
        )
        .bind(event_type)
        .fetch_one(pool)
        .await
        .expect("count audit events")
    }

    #[tokio::test]
    #[ignore = "requires an isolated PostgreSQL 18 TIANQI_TEST_DATABASE_URL"]
    async fn local_group_lifecycle_membership_and_audit_share_transactions_postgres() {
        let database = TestDatabase::new().await;
        let pool = &database.store.pool;
        let tenant_id = default_tenant_id(pool).await;
        let actor = Uuid::from_u128(0x9001);
        insert_user(
            pool,
            tenant_id,
            actor,
            "admin",
            "Admin",
            Some("admin@example.test"),
            "active",
        )
        .await;
        let user_a = Uuid::from_u128(0x9101);
        let user_b = Uuid::from_u128(0x9102);
        let user_c = Uuid::from_u128(0x9103);
        let percent_user = Uuid::from_u128(0x9104);
        insert_user(
            pool,
            tenant_id,
            user_a,
            "ua",
            "Alpha User",
            Some("alpha@example.test"),
            "active",
        )
        .await;
        insert_user(pool, tenant_id, user_b, "ub", "Beta User", None, "disabled").await;
        insert_user(
            pool,
            tenant_id,
            user_c,
            "uc",
            "Gamma User",
            Some("gamma@example.test"),
            "active",
        )
        .await;
        insert_user(
            pool,
            tenant_id,
            percent_user,
            "up",
            "100% Team",
            None,
            "active",
        )
        .await;

        let other_tenant = Uuid::from_u128(0x9200);
        let other_user = Uuid::from_u128(0x9201);
        sqlx::query(
            "INSERT INTO tenants (id, slug, name, created_at) VALUES ($1, 'other', 'other', NOW())",
        )
        .bind(other_tenant)
        .execute(pool)
        .await
        .expect("insert other tenant");
        insert_user(
            pool,
            other_tenant,
            other_user,
            "ou",
            "Other User",
            None,
            "active",
        )
        .await;

        let model_id = Uuid::from_u128(0x9301);
        insert_model(pool, tenant_id, model_id, "lifecycle-model").await;

        // Legacy inserts without source default to IdP and non-null timestamps.
        let legacy_group = sqlx::query_scalar::<_, Uuid>(
            "INSERT INTO \"groups\" (tenant_id, name, created_at)
             VALUES ($1, 'legacy-idp', NOW()) RETURNING id",
        )
        .bind(tenant_id)
        .fetch_one(pool)
        .await
        .expect("insert legacy default-source group");
        assert_eq!(
            sqlx::query_scalar::<_, String>("SELECT source FROM \"groups\" WHERE id = $1")
                .bind(legacy_group)
                .fetch_one(pool)
                .await
                .expect("legacy group source"),
            "idp"
        );

        let created = database
            .store
            .create_group(actor, None, "研发一组".to_owned(), "req-create".to_owned())
            .await
            .expect("create local group");
        assert_eq!(created.source, GroupSource::Local);
        assert_eq!(created.name, "研发一组");
        assert_eq!(created.member_count, 0);
        assert!(created.model_ids.is_empty());
        assert_ne!(created.created_at, OffsetDateTime::UNIX_EPOCH);
        assert!(!created.id.is_nil());

        assert_eq!(
            database
                .store
                .create_group(actor, None, "研发一组".to_owned(), "req-dup".to_owned())
                .await
                .err(),
            Some(LlmError::Conflict)
        );
        // IdP group with the same name does not conflict with the local group.
        let idp_same_name = database
            .store
            .create_group(
                actor,
                None,
                "IdP同名占位".to_owned(),
                "req-other".to_owned(),
            )
            .await
            .expect("create second local group");

        let before_members = member_user_ids(&database.store, created.id).await;
        assert!(before_members.is_empty());

        let replaced = database
            .store
            .replace_group_members(
                actor,
                created.id,
                vec![user_c, user_a, user_c, user_b],
                "req-members-1".to_owned(),
            )
            .await
            .expect("replace local members");
        assert_eq!(replaced.member_count, 3);
        assert_eq!(
            member_user_ids(&database.store, created.id).await,
            sorted_ids(vec![user_a, user_b, user_c])
        );

        // Member reads expose display_name, nullable email and status, with search and paging.
        let page = database
            .store
            .group_members(
                created.id,
                GroupMemberQuery {
                    page: 1,
                    page_size: 20,
                    query: None,
                },
            )
            .await
            .expect("read members");
        assert_eq!(page.total, 3);
        assert_eq!(page.items[0].id, user_a);
        assert_eq!(page.items[0].email.as_deref(), Some("alpha@example.test"));
        assert_eq!(page.items[0].status, UserStatus::Active);
        assert_eq!(page.items[1].id, user_b);
        assert_eq!(page.items[1].email, None);
        assert_eq!(page.items[1].status, UserStatus::Disabled);

        let second_page = database
            .store
            .group_members(
                created.id,
                GroupMemberQuery {
                    page: 2,
                    page_size: 2,
                    query: None,
                },
            )
            .await
            .expect("read second member page");
        assert_eq!(second_page.total, 3);
        assert_eq!(second_page.page, 2);
        assert_eq!(second_page.page_size, 2);
        assert_eq!(second_page.items.len(), 1);
        assert_eq!(second_page.items[0].id, user_c);

        let email_search = database
            .store
            .group_members(
                created.id,
                GroupMemberQuery {
                    page: 1,
                    page_size: 20,
                    query: Some("GAMMA@EXAMPLE".to_owned()),
                },
            )
            .await
            .expect("search members by email");
        assert_eq!(email_search.total, 1);
        assert_eq!(email_search.items[0].id, user_c);

        // Wildcard characters in search must be treated literally.
        let wildcard_search = database
            .store
            .group_members(
                created.id,
                GroupMemberQuery {
                    page: 1,
                    page_size: 20,
                    query: Some("%".to_owned()),
                },
            )
            .await
            .expect("search literal percent");
        assert_eq!(wildcard_search.total, 0);

        // Put literal percent member in and find it with literal percent query.
        assert_eq!(
            database
                .store
                .replace_group_members(
                    actor,
                    created.id,
                    vec![user_a, percent_user],
                    "req-members-2".to_owned(),
                )
                .await
                .expect("replace with percent user")
                .member_count,
            2
        );
        let literal_percent = database
            .store
            .group_members(
                created.id,
                GroupMemberQuery {
                    page: 1,
                    page_size: 20,
                    query: Some("100%".to_owned()),
                },
            )
            .await
            .expect("search literal percent match");
        assert_eq!(literal_percent.total, 1);
        assert_eq!(literal_percent.items[0].id, percent_user);

        // Unknown or cross-tenant user ids fail with InvalidRequest and roll back members and audit.
        let audits_before = audit_count(pool, "group.members.replace").await;
        for invalid_ids in [
            vec![user_a, Uuid::new_v4()],
            vec![user_a, other_user],
            vec![user_a, Uuid::nil()],
            (1..=1001).map(Uuid::from_u128).collect(),
        ] {
            assert_eq!(
                database
                    .store
                    .replace_group_members(
                        actor,
                        created.id,
                        invalid_ids,
                        "req-invalid-members".to_owned(),
                    )
                    .await
                    .err(),
                Some(LlmError::InvalidRequest)
            );
            assert_eq!(
                member_user_ids(&database.store, created.id).await,
                sorted_ids(vec![user_a, percent_user]),
                "failed member replacement must not partially modify memberships"
            );
            assert_eq!(
                audit_count(pool, "group.members.replace").await,
                audits_before
            );
        }

        // Rename updates name and writes before/after audit; conflicting rename rolls back.
        let renamed = database
            .store
            .update_group(
                actor,
                created.id,
                "研发一组-新".to_owned(),
                "req-rename".to_owned(),
            )
            .await
            .expect("rename local group");
        assert_eq!(renamed.name, "研发一组-新");
        assert_eq!(renamed.member_count, 2);
        assert_eq!(
            database
                .store
                .update_group(
                    actor,
                    created.id,
                    "IdP同名占位".to_owned(),
                    "req-rename-dup".to_owned(),
                )
                .await
                .err(),
            Some(LlmError::Conflict)
        );
        let audit_details = sqlx::query_scalar::<_, Value>(
            "SELECT details FROM audit_events WHERE event_type = 'group.update' ORDER BY occurred_at DESC LIMIT 1",
        )
        .fetch_one(pool)
        .await
        .expect("read rename audit");
        assert_eq!(audit_details["before"]["name"], "研发一组");
        assert_eq!(audit_details["after"]["name"], "研发一组-新");

        // Member replacement audit records exact before/after user id sets.
        let member_audit = sqlx::query_scalar::<_, Value>(
            "SELECT details FROM audit_events
             WHERE event_type = 'group.members.replace' AND request_id = 'req-members-2'",
        )
        .fetch_one(pool)
        .await
        .expect("read member replacement audit");
        let expected_after = sorted_ids(vec![user_a, percent_user]);
        assert_eq!(
            member_audit["before"]["user_ids"],
            serde_json::json!(uuid_strings(&sorted_ids(vec![user_a, user_b, user_c])))
        );
        assert_eq!(
            member_audit["after"]["user_ids"],
            serde_json::json!(uuid_strings(&expected_after))
        );

        // Model grants return extended fields and block deletion.
        let with_models = database
            .store
            .replace_group_models(
                actor,
                created.id,
                vec![model_id, model_id],
                "req-models".to_owned(),
            )
            .await
            .expect("replace group models");
        assert_eq!(with_models.model_ids, vec![model_id]);
        assert_eq!(with_models.source, GroupSource::Local);
        assert_eq!(with_models.member_count, 2);

        assert_eq!(
            database
                .store
                .delete_group(actor, created.id, "req-delete-blocked".to_owned())
                .await
                .err(),
            Some(LlmError::Conflict)
        );

        // Empty members and clear model grants, then delete succeeds.
        database
            .store
            .replace_group_members(actor, created.id, Vec::new(), "req-clear".to_owned())
            .await
            .expect("clear members");
        assert_eq!(
            database
                .store
                .delete_group(actor, created.id, "req-delete-models".to_owned())
                .await
                .err(),
            Some(LlmError::Conflict),
            "model grants still reference the group"
        );
        database
            .store
            .replace_group_models(actor, created.id, Vec::new(), "req-models-clear".to_owned())
            .await
            .expect("clear model grants");
        database
            .store
            .delete_group(actor, created.id, "req-delete".to_owned())
            .await
            .expect("delete unreferenced local group");

        assert_eq!(
            database
                .store
                .group_members(
                    created.id,
                    GroupMemberQuery {
                        page: 1,
                        page_size: 20,
                        query: None,
                    },
                )
                .await
                .err(),
            Some(LlmError::NotFound)
        );
        assert_eq!(
            database
                .store
                .delete_group(actor, created.id, "req-delete-again".to_owned())
                .await
                .err(),
            Some(LlmError::NotFound)
        );
        assert_eq!(
            database
                .store
                .update_group(actor, Uuid::new_v4(), "任意".to_owned(), "req".to_owned())
                .await
                .err(),
            Some(LlmError::NotFound)
        );
        assert!(audit_count(pool, "group.delete").await >= 1);

        // Second local group still exists with its original membership count.
        let remaining = database
            .store
            .list_groups(None)
            .await
            .expect("list remaining groups");
        assert!(remaining.iter().any(|group| group.id == idp_same_name.id
            && group.name == "IdP同名占位"
            && group.source == GroupSource::Local));
        database.cleanup().await;
    }

    #[tokio::test]
    #[ignore = "requires an isolated PostgreSQL 18 TIANQI_TEST_DATABASE_URL"]
    async fn local_group_delete_conflicts_for_every_reference_kind_postgres() {
        let database = TestDatabase::new().await;
        let pool = &database.store.pool;
        let tenant_id = default_tenant_id(pool).await;
        let actor = Uuid::from_u128(0xa001);
        insert_user(pool, tenant_id, actor, "actor", "Actor", None, "active").await;
        let model_id = Uuid::from_u128(0xa002);
        insert_model(pool, tenant_id, model_id, "reference-model").await;

        // 1. Group members block deletion.
        let member_group = database
            .store
            .create_group(actor, None, "ref-members".to_owned(), "req".to_owned())
            .await
            .expect("create member reference group");
        sqlx::query(
            "INSERT INTO user_group_memberships (user_id, group_id, created_at)
             VALUES ($1, $2, NOW())",
        )
        .bind(actor)
        .bind(member_group.id)
        .execute(pool)
        .await
        .expect("insert membership reference");
        assert_eq!(
            database
                .store
                .delete_group(actor, member_group.id, "req".to_owned())
                .await
                .err(),
            Some(LlmError::Conflict)
        );
        sqlx::query("DELETE FROM user_group_memberships WHERE group_id = $1")
            .bind(member_group.id)
            .execute(pool)
            .await
            .expect("remove membership reference");
        database
            .store
            .delete_group(actor, member_group.id, "req".to_owned())
            .await
            .expect("delete after removing membership");

        // 2. Model grants block deletion (ON DELETE CASCADE must not silently bypass it).
        let grant_group = database
            .store
            .create_group(actor, None, "ref-grants".to_owned(), "req".to_owned())
            .await
            .expect("create grant reference group");
        sqlx::query(
            "INSERT INTO group_model_grants (group_id, model_asset_id, created_at)
             VALUES ($1, $2, NOW())",
        )
        .bind(grant_group.id)
        .bind(model_id)
        .execute(pool)
        .await
        .expect("insert model grant");
        assert_eq!(
            database
                .store
                .delete_group(actor, grant_group.id, "req".to_owned())
                .await
                .err(),
            Some(LlmError::Conflict)
        );
        sqlx::query("DELETE FROM group_model_grants WHERE group_id = $1")
            .bind(grant_group.id)
            .execute(pool)
            .await
            .expect("delete model grant");
        database
            .store
            .delete_group(actor, grant_group.id, "req".to_owned())
            .await
            .expect("delete after removing model grant");

        // 3. Route assets (user_group_id) block deletion.
        let route_group = database
            .store
            .create_group(actor, None, "ref-routes".to_owned(), "req".to_owned())
            .await
            .expect("create route reference group");
        let route_asset_id = Uuid::from_u128(0xa003);
        sqlx::query(
            "INSERT INTO assets (id, tenant_id, kind, name, created_at, updated_at)
             VALUES ($1, $2, 'route', 'group-route', NOW(), NOW())",
        )
        .bind(route_asset_id)
        .bind(tenant_id)
        .execute(pool)
        .await
        .expect("insert route asset");
        sqlx::query(
            "INSERT INTO route_assets (asset_id, model_asset_id, user_group_id, priority)
             VALUES ($1, $2, $3, 10)",
        )
        .bind(route_asset_id)
        .bind(model_id)
        .bind(route_group.id)
        .execute(pool)
        .await
        .expect("insert route_assets group reference");
        assert_eq!(
            database
                .store
                .delete_group(actor, route_group.id, "req".to_owned())
                .await
                .err(),
            Some(LlmError::Conflict)
        );
        sqlx::query("DELETE FROM assets WHERE id = $1")
            .bind(route_asset_id)
            .execute(pool)
            .await
            .expect("delete route asset");
        database
            .store
            .delete_group(actor, route_group.id, "req".to_owned())
            .await
            .expect("delete after removing route");

        // 4. User API keys bound to the group block deletion.
        let key_group = database
            .store
            .create_group(actor, None, "ref-keys".to_owned(), "req".to_owned())
            .await
            .expect("create key reference group");
        sqlx::query(
            "INSERT INTO user_api_keys (
                user_id, label, prefix, token_hash, route_group_id, created_at
             ) VALUES ($1, 'bound-key', 'tq_sk_test', $2, $3, NOW())",
        )
        .bind(actor)
        .bind(vec![0x42_u8; 32])
        .bind(key_group.id)
        .execute(pool)
        .await
        .expect("insert api key group reference");
        assert_eq!(
            database
                .store
                .delete_group(actor, key_group.id, "req".to_owned())
                .await
                .err(),
            Some(LlmError::Conflict)
        );
        sqlx::query("DELETE FROM user_api_keys WHERE route_group_id = $1")
            .bind(key_group.id)
            .execute(pool)
            .await
            .expect("delete api key reference");
        database
            .store
            .delete_group(actor, key_group.id, "req".to_owned())
            .await
            .expect("delete after removing api key");

        // 5. MCP policy rules block deletion.
        let mcp_group = database
            .store
            .create_group(actor, None, "ref-mcp".to_owned(), "req".to_owned())
            .await
            .expect("create MCP reference group");
        let release_id = sqlx::query_scalar::<_, Uuid>(
            "INSERT INTO mcp_policy_releases (tenant_id, version, created_at, published_at)
             VALUES ($1, 1, NOW(), NOW()) RETURNING id",
        )
        .bind(tenant_id)
        .fetch_one(pool)
        .await
        .expect("insert MCP policy release");
        let service_id = sqlx::query_scalar::<_, Uuid>(
            "INSERT INTO mcp_services (tenant_id, name, created_at, updated_at)
             VALUES ($1, 'group-mcp-service', NOW(), NOW()) RETURNING id",
        )
        .bind(tenant_id)
        .fetch_one(pool)
        .await
        .expect("insert MCP service");
        sqlx::query(
            "INSERT INTO mcp_policy_rules (
                release_id, group_id, service_id, action, effect
             ) VALUES ($1, $2, $3, 'service.use', 'allow')",
        )
        .bind(release_id)
        .bind(mcp_group.id)
        .bind(service_id)
        .execute(pool)
        .await
        .expect("insert MCP policy rule");
        assert_eq!(
            database
                .store
                .delete_group(actor, mcp_group.id, "req".to_owned())
                .await
                .err(),
            Some(LlmError::Conflict)
        );
        // MCP policy rules are immutable in the database; a group referenced by
        // one stays protected rather than being cascaded or raising a raw FK error.
        assert_eq!(
            sqlx::query_scalar::<_, i64>("SELECT count(*)::bigint FROM \"groups\" WHERE id = $1")
                .bind(mcp_group.id)
                .fetch_one(pool)
                .await
                .expect("MCP-referenced group still exists"),
            1
        );

        // 6. Historical message_calls attribution (matched_group_id) blocks deletion.
        let call_group = database
            .store
            .create_group(actor, None, "ref-calls".to_owned(), "req".to_owned())
            .await
            .expect("create call reference group");
        sqlx::query(
            "INSERT INTO message_calls (
                request_id, user_id, auth_method, logical_model_id, logical_model,
                status, max_tokens, currency, price_input_micros, price_output_micros,
                price_cache_creation_input_micros, price_cache_read_input_micros,
                reserved_micros, charged_micros, charge_basis, usage_source,
                created_at, matched_group_id, route_selection, route_priority, tenant_id
             ) VALUES (
                'req-call-ref', $1, 'oidc', $2, 'reference-model',
                'succeeded', 10, 'CNY', 1000000, 2000000,
                0, 0, 100, 10, 'usage', 'provider',
                NOW(), $3, 'group_priority', 10, $4
             )",
        )
        .bind(actor)
        .bind(model_id)
        .bind(call_group.id)
        .bind(tenant_id)
        .execute(pool)
        .await
        .expect("insert message call group attribution");
        assert_eq!(
            database
                .store
                .delete_group(actor, call_group.id, "req".to_owned())
                .await
                .err(),
            Some(LlmError::Conflict)
        );
        // Historical call attribution is immutable business history: clear matched_group_id only
        // in the test fixture to verify the group becomes deletable once references are gone.
        sqlx::query("UPDATE message_calls SET matched_group_id = NULL WHERE matched_group_id = $1")
            .bind(call_group.id)
            .execute(pool)
            .await
            .expect("detach message call in fixture");
        database
            .store
            .delete_group(actor, call_group.id, "req".to_owned())
            .await
            .expect("delete after removing call attribution");

        database.cleanup().await;
    }

    async fn oidc_sync(
        store: &PostgresStore,
        subject: &str,
        groups: Vec<&str>,
    ) -> crate::domain::identity::User {
        let mut transaction = store.begin_login().await.expect("begin login transaction");
        let user = transaction
            .sync_identity(
                &VerifiedIdentity {
                    issuer: "https://idp.example.test".to_owned(),
                    subject: subject.to_owned(),
                    email: Some(format!("{subject}@example.test")),
                    display_name: subject.to_owned(),
                    groups: groups.into_iter().map(str::to_owned).collect(),
                },
                false,
                format!("login-{subject}"),
            )
            .await
            .expect("sync identity");
        transaction
            .commit()
            .await
            .expect("commit login transaction");
        user
    }

    #[tokio::test]
    #[ignore = "requires an isolated PostgreSQL 18 TIANQI_TEST_DATABASE_URL"]
    async fn oidc_resync_updates_only_idp_groups_and_preserves_local_and_same_name_postgres() {
        let database = TestDatabase::new().await;
        let pool = &database.store.pool;
        let tenant_id = default_tenant_id(pool).await;
        let actor = actor_user(pool).await;

        // Initial IdP logins create IdP groups.
        let user_a = oidc_sync(&database.store, "user-a", vec!["shared", "idp-team"]).await;
        let user_b = oidc_sync(&database.store, "user-b", vec!["idp-team"]).await;

        let idp_group_id = |name: &str, groups: &[GroupView]| {
            groups
                .iter()
                .find(|group| group.name == name && group.source == GroupSource::Idp)
                .map(|group| group.id)
        };

        let groups = database.store.list_groups(None).await.expect("list groups");
        let shared_idp_id = idp_group_id("shared", &groups).expect("idp shared group");
        let idp_team_id = idp_group_id("idp-team", &groups).expect("idp-team group");
        assert_eq!(
            member_user_ids(&database.store, shared_idp_id).await,
            vec![user_a.id]
        );
        assert_eq!(
            member_user_ids(&database.store, idp_team_id).await,
            sorted_ids(vec![user_a.id, user_b.id])
        );

        // Local groups with the exact same name as IdP groups coexist with distinct UUIDs.
        let local_shared = database
            .store
            .create_group(actor, None, "shared".to_owned(), "req".to_owned())
            .await
            .expect("create local group named shared");
        assert_eq!(local_shared.source, GroupSource::Local);
        assert_ne!(local_shared.id, shared_idp_id);
        let local_only = database
            .store
            .create_group(actor, None, "local-only".to_owned(), "req".to_owned())
            .await
            .expect("create local-only group");

        database
            .store
            .replace_group_members(
                actor,
                local_shared.id,
                vec![user_a.id, user_b.id],
                "req-ls".to_owned(),
            )
            .await
            .expect("populate local shared members");
        database
            .store
            .replace_group_members(actor, local_only.id, vec![user_a.id], "req-lo".to_owned())
            .await
            .expect("populate local-only members");

        // IdP member writes and renames/deletes through governance are rejected by source.
        assert_eq!(
            database
                .store
                .replace_group_members(actor, shared_idp_id, vec![user_a.id], "req".to_owned())
                .await
                .err(),
            Some(LlmError::Conflict)
        );
        assert_eq!(
            database
                .store
                .update_group(
                    actor,
                    shared_idp_id,
                    "renamed-idp".to_owned(),
                    "req".to_owned()
                )
                .await
                .err(),
            Some(LlmError::Conflict)
        );
        assert_eq!(
            database
                .store
                .delete_group(actor, shared_idp_id, "req".to_owned())
                .await
                .err(),
            Some(LlmError::Conflict)
        );
        // Model grants remain allowed on IdP groups (existing behavior).
        let model_id = Uuid::from_u128(0xb001);
        insert_model(pool, tenant_id, model_id, "idp-group-model").await;
        let idp_with_model = database
            .store
            .replace_group_models(actor, shared_idp_id, vec![model_id], "req".to_owned())
            .await
            .expect("grant model to IdP group");
        assert_eq!(idp_with_model.source, GroupSource::Idp);
        assert_eq!(idp_with_model.model_ids, vec![model_id]);

        // Re-sync user A: leaves IdP "shared", stays in "idp-team", joins "new-idp".
        // Local memberships must survive untouched, and same-named IdP group must be reused.
        let resynced_a = oidc_sync(&database.store, "user-a", vec!["idp-team", "new-idp"]).await;
        assert!(resynced_a.group_ids.contains(&local_shared.id));
        assert!(resynced_a.group_ids.contains(&local_only.id));
        assert!(resynced_a.group_ids.contains(&idp_team_id));
        assert!(!resynced_a.group_ids.contains(&shared_idp_id));

        assert_eq!(
            member_user_ids(&database.store, shared_idp_id).await,
            Vec::<Uuid>::new()
        );
        assert_eq!(
            member_user_ids(&database.store, idp_team_id).await,
            sorted_ids(vec![user_a.id, user_b.id])
        );
        assert_eq!(
            member_user_ids(&database.store, local_shared.id).await,
            sorted_ids(vec![user_a.id, user_b.id]),
            "OIDC sync must preserve local group memberships"
        );
        assert_eq!(
            member_user_ids(&database.store, local_only.id).await,
            vec![user_a.id]
        );

        let groups_after = database
            .store
            .list_groups(None)
            .await
            .expect("list after resync");
        assert_eq!(idp_group_id("idp-team", &groups_after), Some(idp_team_id));
        assert_eq!(idp_group_id("shared", &groups_after), Some(shared_idp_id));
        let new_idp_id = idp_group_id("new-idp", &groups_after).expect("new idp group");
        assert_eq!(
            member_user_ids(&database.store, new_idp_id).await,
            vec![user_a.id]
        );
        let shared_views = groups_after
            .iter()
            .filter(|group| group.name == "shared")
            .collect::<Vec<_>>();
        assert_eq!(shared_views.len(), 2);
        assert!(
            shared_views
                .iter()
                .any(|group| group.source == GroupSource::Idp && group.member_count == 0)
        );
        assert!(
            shared_views
                .iter()
                .any(|group| group.source == GroupSource::Local && group.member_count == 2)
        );

        // Duplicate group names in the IdP claim still map to one IdP group row.
        oidc_sync(&database.store, "user-a", vec!["new-idp", "new-idp"]).await;
        assert_eq!(
            sqlx::query_scalar::<_, i64>(
                "SELECT count(*)::bigint FROM \"groups\" WHERE name = 'new-idp' AND source = 'idp'",
            )
            .fetch_one(pool)
            .await
            .expect("count idp groups"),
            1
        );
        assert_eq!(
            member_user_ids(&database.store, local_shared.id).await,
            sorted_ids(vec![user_a.id, user_b.id])
        );

        database.cleanup().await;
    }

    async fn actor_user(pool: &PgPool) -> Uuid {
        let id = Uuid::from_u128(0xb999);
        let exists =
            sqlx::query_scalar::<_, bool>("SELECT EXISTS (SELECT 1 FROM users WHERE id = $1)")
                .bind(id)
                .fetch_one(pool)
                .await
                .expect("check actor user");
        if !exists {
            let tenant_id = default_tenant_id(pool).await;
            insert_user(
                pool,
                tenant_id,
                id,
                "group-admin",
                "Group Admin",
                None,
                "active",
            )
            .await;
        }
        id
    }
}
