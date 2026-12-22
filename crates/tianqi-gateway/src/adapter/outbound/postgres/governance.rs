use std::collections::BTreeMap;

use async_trait::async_trait;
use serde_json::Value;
use sqlx::FromRow;
use time::OffsetDateTime;
use uuid::Uuid;

use super::{NewAuditEvent, PgTransaction, PostgresStore, insert_audit_event, pagination};
use crate::{
    application::llm::{
        AccountModelView, ApiKeyPolicyView, BalanceView, DataPlaneAuthMethod, GovernanceStore,
        GroupView, LlmError, QuotaAdjustment, UsagePage, UsageView,
    },
    domain::{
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
             WHERE u.id = $1 AND t.slug = 'default'",
        )
        .bind(user_id)
        .fetch_optional(&self.pool)
        .await
        .map_err(|_| LlmError::StoreUnavailable)?
        .map(ApiKeyPolicyView::from)
        .ok_or(LlmError::NotFound)
    }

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
                user_id, currency, operation_id, actor_user_id, delta_micros, request_id, created_at
             ) VALUES ($1, $2, $3, $4, $5, $6, $7)
             RETURNING id",
        )
        .bind(target_user_id)
        .bind(currency.as_str())
        .bind(operation_id)
        .bind(actor_user_id)
        .bind(delta_micros)
        .bind(&request_id)
        .bind(created_at)
        .fetch_one(&mut *transaction)
        .await
        .map_err(|_| LlmError::StoreUnavailable)?;
        sqlx::query(
            "INSERT INTO money_ledger (
                user_id, currency, balance_adjustment_id, kind,
                balance_delta_micros, reserved_delta_micros,
                balance_after_micros, reserved_after_micros, created_at
             ) VALUES ($1, $2, $3, 'adjustment', $4, 0, $5, $6, $7)",
        )
        .bind(target_user_id)
        .bind(currency.as_str())
        .bind(adjustment_id)
        .bind(delta_micros)
        .bind(next_balance)
        .bind(current.reserved)
        .bind(created_at)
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
            "SELECT message_calls.*, route_group.name AS matched_group_name
             FROM message_calls
             LEFT JOIN groups route_group ON route_group.id = message_calls.matched_group_id
             WHERE message_calls.user_id = $1
             ORDER BY message_calls.created_at DESC, message_calls.id DESC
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

#[cfg(test)]
mod tests {
    use sqlx::{PgPool, postgres::PgPoolOptions};

    use super::*;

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

        sqlx::query("INSERT INTO tenants (id, slug, created_at) VALUES ($1, 'other', NOW())")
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
}
