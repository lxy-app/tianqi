use std::collections::BTreeMap;

use async_trait::async_trait;
use serde_json::Value;
use sqlx::FromRow;
use time::OffsetDateTime;
use uuid::Uuid;

use super::{NewAuditEvent, PgTransaction, PostgresStore, insert_audit_event, pagination};
use crate::{
    application::llm::{
        DataPlaneAuthMethod, GovernanceStore, GroupView, LlmError, QuotaAdjustment, QuotaView,
        UsagePage, UsageView,
    },
    domain::quota::TokenUsage,
};

type GovernanceResult<T> = Result<T, LlmError>;

#[derive(FromRow)]
struct GroupRow {
    id: Uuid,
    name: String,
}

#[derive(FromRow)]
struct LockedGroupRow {
    id: Uuid,
    tenant_id: Uuid,
    name: String,
}

#[derive(FromRow)]
struct GroupGrantRow {
    group_id: Uuid,
    model_asset_id: Uuid,
}

#[derive(FromRow)]
struct QuotaRow {
    balance_tokens: i64,
    reserved_tokens: i64,
}

impl From<QuotaRow> for QuotaView {
    fn from(row: QuotaRow) -> Self {
        Self {
            balance: row.balance_tokens,
            reserved: row.reserved_tokens,
        }
    }
}

#[derive(FromRow)]
struct UsageRow {
    id: Uuid,
    request_id: String,
    auth_method: String,
    logical_model: String,
    status: String,
    error_code: Option<String>,
    reserved_tokens: i64,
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
        ) || row.reserved_tokens <= 0
        {
            return Err(LlmError::StoreUnavailable);
        }

        Ok(Self {
            id: row.id,
            request_id: row.request_id,
            auth_method,
            logical_model: row.logical_model,
            status: row.status,
            error_code: row.error_code,
            reserved_tokens: row.reserved_tokens,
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

#[async_trait]
impl GovernanceStore for PostgresStore {
    async fn tenant_api_keys_enabled(&self) -> GovernanceResult<bool> {
        sqlx::query_scalar::<_, bool>("SELECT api_keys_enabled FROM tenants WHERE slug = 'default'")
            .fetch_one(&self.pool)
            .await
            .map_err(|_| LlmError::StoreUnavailable)
    }

    async fn set_tenant_api_keys_enabled(
        &self,
        actor_user_id: Uuid,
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
            "SELECT api_keys_enabled FROM tenants WHERE slug = 'default' FOR UPDATE",
        )
        .fetch_one(&mut *transaction)
        .await
        .map_err(|_| LlmError::StoreUnavailable)?;
        let updated =
            sqlx::query("UPDATE tenants SET api_keys_enabled = $1 WHERE slug = 'default'")
                .bind(enabled)
                .execute(&mut *transaction)
                .await
                .map_err(|_| LlmError::StoreUnavailable)?
                .rows_affected();
        if updated != 1 {
            return Err(LlmError::StoreUnavailable);
        }
        record_audit(
            &mut transaction,
            "tenant.api_keys.update",
            actor_user_id,
            None,
            request_id,
            now,
            BTreeMap::from([
                ("tenant".to_owned(), "default".into()),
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
             WHERE u.id = $1 AND t.slug = 'default'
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

    async fn list_groups(&self) -> GovernanceResult<Vec<GroupView>> {
        let groups = sqlx::query_as::<_, GroupRow>(
            "SELECT g.id, g.name
             FROM \"groups\" g
             JOIN tenants t ON t.id = g.tenant_id
             WHERE t.slug = 'default'
             ORDER BY g.name, g.id",
        )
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

        Ok(groups
            .into_iter()
            .map(|group| {
                let mut model_ids = grants.remove(&group.id).unwrap_or_default();
                model_ids.sort_unstable();
                model_ids.dedup();
                GroupView {
                    id: group.id,
                    name: group.name,
                    model_ids,
                }
            })
            .collect())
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
        let group = sqlx::query_as::<_, LockedGroupRow>(
            "SELECT g.id, g.tenant_id, g.name
             FROM \"groups\" g
             JOIN tenants t ON t.id = g.tenant_id
             WHERE g.id = $1 AND t.slug = 'default'
             FOR UPDATE OF g",
        )
        .bind(group_id)
        .fetch_optional(&mut *transaction)
        .await
        .map_err(|_| LlmError::StoreUnavailable)?
        .ok_or(LlmError::NotFound)?;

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
        record_audit(
            &mut transaction,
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
        transaction
            .commit()
            .await
            .map_err(|_| LlmError::StoreUnavailable)?;
        Ok(GroupView {
            id: group.id,
            name: group.name,
            model_ids,
        })
    }

    async fn quota(&self, user_id: Uuid) -> GovernanceResult<QuotaView> {
        sqlx::query_as::<_, QuotaRow>(
            "SELECT balance_tokens, reserved_tokens
             FROM token_accounts
             WHERE user_id = $1",
        )
        .bind(user_id)
        .fetch_optional(&self.pool)
        .await
        .map_err(|_| LlmError::StoreUnavailable)?
        .map(QuotaView::from)
        .ok_or(LlmError::NotFound)
    }

    async fn adjust_quota(&self, adjustment: QuotaAdjustment) -> GovernanceResult<QuotaView> {
        let QuotaAdjustment {
            actor_user_id,
            target_user_id,
            operation_id,
            delta,
            request_id,
            created_at,
        } = adjustment;
        let mut transaction = self
            .pool
            .begin()
            .await
            .map_err(|_| LlmError::StoreUnavailable)?;
        let current = sqlx::query_as::<_, QuotaRow>(
            "SELECT balance_tokens, reserved_tokens
             FROM token_accounts
             WHERE user_id = $1
             FOR UPDATE",
        )
        .bind(target_user_id)
        .fetch_optional(&mut *transaction)
        .await
        .map_err(|_| LlmError::StoreUnavailable)?
        .map(QuotaView::from)
        .ok_or(LlmError::NotFound)?;

        let previous_delta = sqlx::query_scalar::<_, i64>(
            "SELECT delta_tokens
             FROM quota_adjustments
             WHERE user_id = $1 AND operation_id = $2",
        )
        .bind(target_user_id)
        .bind(operation_id)
        .fetch_optional(&mut *transaction)
        .await
        .map_err(|_| LlmError::StoreUnavailable)?;
        if let Some(previous_delta) = previous_delta {
            if previous_delta != delta {
                return Err(LlmError::Conflict);
            }
            transaction
                .commit()
                .await
                .map_err(|_| LlmError::StoreUnavailable)?;
            return Ok(current);
        }

        let next_balance = current
            .balance
            .checked_add(delta)
            .ok_or(LlmError::StoreUnavailable)?;
        let updated = sqlx::query(
            "UPDATE token_accounts
             SET balance_tokens = $2, updated_at = $3
             WHERE user_id = $1",
        )
        .bind(target_user_id)
        .bind(next_balance)
        .bind(created_at)
        .execute(&mut *transaction)
        .await
        .map_err(|_| LlmError::StoreUnavailable)?
        .rows_affected();
        if updated != 1 {
            return Err(LlmError::StoreUnavailable);
        }
        let adjustment_id = sqlx::query_scalar::<_, Uuid>(
            "INSERT INTO quota_adjustments (
                user_id, operation_id, actor_user_id, delta_tokens, request_id, created_at
             ) VALUES ($1, $2, $3, $4, $5, $6)
             RETURNING id",
        )
        .bind(target_user_id)
        .bind(operation_id)
        .bind(actor_user_id)
        .bind(delta)
        .bind(&request_id)
        .bind(created_at)
        .fetch_one(&mut *transaction)
        .await
        .map_err(|_| LlmError::StoreUnavailable)?;
        sqlx::query(
            "INSERT INTO token_ledger (
                user_id, quota_adjustment_id, kind, balance_delta, reserved_delta,
                balance_after, reserved_after, created_at
             ) VALUES ($1, $2, 'adjustment', $3, 0, $4, $5, $6)",
        )
        .bind(target_user_id)
        .bind(adjustment_id)
        .bind(delta)
        .bind(next_balance)
        .bind(current.reserved)
        .bind(created_at)
        .execute(&mut *transaction)
        .await
        .map_err(|_| LlmError::StoreUnavailable)?;
        record_audit(
            &mut transaction,
            "quota.adjust",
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
                ("delta_tokens".to_owned(), delta.into()),
                (
                    "before".to_owned(),
                    serde_json::json!({
                        "balance_tokens": current.balance,
                        "reserved_tokens": current.reserved,
                    }),
                ),
                (
                    "after".to_owned(),
                    serde_json::json!({
                        "balance_tokens": next_balance,
                        "reserved_tokens": current.reserved,
                    }),
                ),
            ]),
        )
        .await?;
        transaction
            .commit()
            .await
            .map_err(|_| LlmError::StoreUnavailable)?;
        Ok(QuotaView {
            balance: next_balance,
            reserved: current.reserved,
        })
    }

    async fn usage(&self, user_id: Uuid, page: u64, page_size: u64) -> GovernanceResult<UsagePage> {
        let total = sqlx::query_scalar::<_, i64>(
            "SELECT count(*)::bigint FROM message_calls WHERE user_id = $1",
        )
        .bind(user_id)
        .fetch_one(&self.pool)
        .await
        .map_err(|_| LlmError::StoreUnavailable)?;
        let total = u64::try_from(total).map_err(|_| LlmError::StoreUnavailable)?;
        let (limit, offset) =
            pagination(page, page_size).map_err(|_| LlmError::StoreUnavailable)?;
        let items = sqlx::query_as::<_, UsageRow>(
            "SELECT id, request_id, auth_method, logical_model, status, error_code,
                    reserved_tokens, input_tokens, output_tokens,
                    cache_creation_input_tokens, cache_read_input_tokens, usage_source,
                    created_at, first_byte_at, ended_at, ttft_ms, duration_ms
             FROM message_calls
             WHERE user_id = $1
             ORDER BY created_at DESC, id DESC
             LIMIT $2 OFFSET $3",
        )
        .bind(user_id)
        .bind(limit)
        .bind(offset)
        .fetch_all(&self.pool)
        .await
        .map_err(|_| LlmError::StoreUnavailable)?
        .into_iter()
        .map(UsageView::try_from)
        .collect::<GovernanceResult<Vec<_>>>()?;

        Ok(UsagePage {
            items,
            page,
            page_size,
            total,
        })
    }
}
