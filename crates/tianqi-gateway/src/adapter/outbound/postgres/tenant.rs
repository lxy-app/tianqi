use std::collections::BTreeMap;

use async_trait::async_trait;
use serde_json::{Value, json};
use sqlx::{FromRow, Postgres, QueryBuilder};
use time::OffsetDateTime;
use uuid::Uuid;

use super::PostgresStore;
use crate::{
    application::identity::tenant::{
        IdentityBinding, TenantApplicationError, TenantPage, TenantQuery, TenantStore,
        TenantSummary,
    },
    domain::tenant::{Tenant, TenantDefinition, TenantStatus, TenantUpdate},
};

type TenantStoreResult<T> = Result<T, TenantApplicationError>;

const TENANT_SUMMARY_SELECT: &str = r#"
SELECT
    t.id,
    t.slug,
    t.name,
    t.description,
    t.status,
    t.api_keys_enabled,
    t.created_at,
    t.updated_at,
    t.disabled_at,
    (SELECT count(*)::bigint FROM users u WHERE u.tenant_id = t.id) AS user_count,
    (SELECT count(*)::bigint FROM users u
     WHERE u.tenant_id = t.id AND u.status = 'active') AS active_user_count,
    (SELECT count(*)::bigint FROM assets a
     WHERE a.tenant_id = t.id AND a.kind = 'model') AS model_count,
    (SELECT count(*)::bigint FROM assets a
     WHERE a.tenant_id = t.id AND a.kind = 'channel') AS channel_count,
    (SELECT count(*)::bigint FROM mcp_services s
     WHERE s.tenant_id = t.id) AS mcp_service_count
FROM tenants t
"#;

#[derive(FromRow)]
struct TenantSummaryRow {
    id: Uuid,
    slug: String,
    name: String,
    description: Option<String>,
    status: String,
    api_keys_enabled: bool,
    created_at: OffsetDateTime,
    updated_at: OffsetDateTime,
    disabled_at: Option<OffsetDateTime>,
    user_count: i64,
    active_user_count: i64,
    model_count: i64,
    channel_count: i64,
    mcp_service_count: i64,
}

impl TryFrom<TenantSummaryRow> for TenantSummary {
    type Error = TenantApplicationError;

    fn try_from(row: TenantSummaryRow) -> TenantStoreResult<Self> {
        let status =
            TenantStatus::from_str(&row.status).ok_or(TenantApplicationError::StoreUnavailable)?;
        Ok(Self {
            tenant: Tenant {
                id: row.id,
                slug: row.slug,
                name: row.name,
                description: row.description,
                status,
                api_keys_enabled: row.api_keys_enabled,
                created_at: row.created_at,
                updated_at: row.updated_at,
                disabled_at: row.disabled_at,
            },
            user_count: u64::try_from(row.user_count)
                .map_err(|_| TenantApplicationError::StoreUnavailable)?,
            active_user_count: u64::try_from(row.active_user_count)
                .map_err(|_| TenantApplicationError::StoreUnavailable)?,
            model_count: u64::try_from(row.model_count)
                .map_err(|_| TenantApplicationError::StoreUnavailable)?,
            channel_count: u64::try_from(row.channel_count)
                .map_err(|_| TenantApplicationError::StoreUnavailable)?,
            mcp_service_count: u64::try_from(row.mcp_service_count)
                .map_err(|_| TenantApplicationError::StoreUnavailable)?,
        })
    }
}

#[derive(FromRow)]
struct TenantStatusRow {
    slug: String,
    name: String,
    description: Option<String>,
    status: String,
}

#[derive(FromRow)]
struct IdentityBindingRow {
    id: Uuid,
    tenant_id: Uuid,
    issuer: String,
    subject: String,
    created_at: OffsetDateTime,
}

impl From<IdentityBindingRow> for IdentityBinding {
    fn from(row: IdentityBindingRow) -> Self {
        Self {
            id: row.id,
            tenant_id: row.tenant_id,
            issuer: row.issuer,
            subject: row.subject,
            created_at: row.created_at,
        }
    }
}

fn database_error_code(error: &sqlx::Error) -> Option<String> {
    error
        .as_database_error()
        .and_then(|database| database.code())
        .map(|code| code.to_string())
}

fn is_unique_violation(error: &sqlx::Error) -> bool {
    database_error_code(error).as_deref() == Some("23505")
}

fn create_tenant_write_error(error: &sqlx::Error) -> TenantApplicationError {
    if is_unique_violation(error) {
        TenantApplicationError::SlugConflict
    } else {
        TenantApplicationError::StoreUnavailable
    }
}

fn binding_write_error(error: &sqlx::Error) -> TenantApplicationError {
    match database_error_code(error).as_deref() {
        Some("23505") => TenantApplicationError::IdentityBindingConflict,
        Some("23503") => TenantApplicationError::NotFound,
        _ => TenantApplicationError::StoreUnavailable,
    }
}

fn can_disable_tenant(
    target_has_active_admin: bool,
    other_active_tenant_admin_exists: bool,
) -> bool {
    !target_has_active_admin || other_active_tenant_admin_exists
}

fn pagination(page: u64, page_size: u64) -> TenantStoreResult<(i64, i64)> {
    let limit = i64::try_from(page_size).map_err(|_| TenantApplicationError::InvalidQuery)?;
    let offset = page
        .checked_sub(1)
        .and_then(|page| page.checked_mul(page_size))
        .and_then(|offset| i64::try_from(offset).ok())
        .ok_or(TenantApplicationError::InvalidQuery)?;
    Ok((limit, offset))
}

fn escape_like_pattern(value: &str) -> String {
    let mut escaped = String::with_capacity(value.len());
    for character in value.chars() {
        if matches!(character, '\\' | '%' | '_') {
            escaped.push('\\');
        }
        escaped.push(character);
    }
    escaped
}

fn push_tenant_filters(query: &mut QueryBuilder<Postgres>, filters: &TenantQuery) {
    if let Some(search) = filters
        .query
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        let pattern = format!("%{}%", escape_like_pattern(search));
        query.push(" AND (t.slug ILIKE ");
        query.push_bind(pattern.clone());
        query.push(" ESCAPE '\\' OR t.name ILIKE ");
        query.push_bind(pattern);
        query.push(" ESCAPE '\\')");
    }
    if let Some(status) = filters.status {
        query.push(" AND t.status = ");
        query.push_bind(status.as_str());
    }
}

async fn fetch_tenant_summary<'e, E>(
    executor: E,
    tenant_id: Uuid,
) -> TenantStoreResult<Option<TenantSummary>>
where
    E: sqlx::Executor<'e, Database = Postgres>,
{
    let mut query = QueryBuilder::<Postgres>::new(TENANT_SUMMARY_SELECT);
    query.push(" WHERE t.id = ");
    query.push_bind(tenant_id);
    query
        .build_query_as::<TenantSummaryRow>()
        .fetch_optional(executor)
        .await
        .map_err(|_| TenantApplicationError::StoreUnavailable)?
        .map(TenantSummary::try_from)
        .transpose()
}

async fn lock_tenant_status(
    transaction: &mut sqlx::Transaction<'_, Postgres>,
    tenant_id: Uuid,
) -> TenantStoreResult<Option<TenantStatusRow>> {
    sqlx::query_as::<_, TenantStatusRow>(
        "SELECT slug, name, description, status FROM tenants WHERE id = $1 FOR UPDATE",
    )
    .bind(tenant_id)
    .fetch_optional(&mut **transaction)
    .await
    .map_err(|_| TenantApplicationError::StoreUnavailable)
}

struct NewTenantAudit {
    event_type: &'static str,
    actor_user_id: Uuid,
    tenant_id: Uuid,
    result: &'static str,
    request_id: String,
    occurred_at: OffsetDateTime,
    details: BTreeMap<String, Value>,
}

async fn insert_tenant_audit<'e, E>(executor: E, audit: NewTenantAudit) -> TenantStoreResult<()>
where
    E: sqlx::Executor<'e, Database = Postgres>,
{
    let details = serde_json::to_string(&audit.details)
        .map_err(|_| TenantApplicationError::StoreUnavailable)?;
    sqlx::query(
        "INSERT INTO audit_events (
            event_type, actor_user_id, subject_user_id, tenant_id, result,
            request_id, occurred_at, details
         ) VALUES ($1, $2, NULL, $3, $4, $5, $6, $7::jsonb)",
    )
    .bind(audit.event_type)
    .bind(audit.actor_user_id)
    .bind(audit.tenant_id)
    .bind(audit.result)
    .bind(audit.request_id)
    .bind(audit.occurred_at)
    .bind(details)
    .execute(executor)
    .await
    .map_err(|_| TenantApplicationError::StoreUnavailable)?;
    Ok(())
}

#[async_trait]
impl TenantStore for PostgresStore {
    async fn list_tenants(&self, query: TenantQuery) -> TenantStoreResult<TenantPage> {
        let (limit, offset) = pagination(query.page, query.page_size)?;

        let mut count =
            QueryBuilder::<Postgres>::new("SELECT count(*)::bigint FROM tenants t WHERE true");
        push_tenant_filters(&mut count, &query);
        let total = count
            .build_query_scalar::<i64>()
            .fetch_one(&self.pool)
            .await
            .map_err(|_| TenantApplicationError::StoreUnavailable)?;
        let total = u64::try_from(total).map_err(|_| TenantApplicationError::StoreUnavailable)?;

        let mut items = QueryBuilder::<Postgres>::new(TENANT_SUMMARY_SELECT);
        items.push(" WHERE true");
        push_tenant_filters(&mut items, &query);
        items.push(" ORDER BY t.created_at DESC, t.id DESC LIMIT ");
        items.push_bind(limit);
        items.push(" OFFSET ");
        items.push_bind(offset);
        let items = items
            .build_query_as::<TenantSummaryRow>()
            .fetch_all(&self.pool)
            .await
            .map_err(|_| TenantApplicationError::StoreUnavailable)?
            .into_iter()
            .map(TenantSummary::try_from)
            .collect::<TenantStoreResult<Vec<_>>>()?;

        Ok(TenantPage {
            items,
            page: query.page,
            page_size: query.page_size,
            total,
        })
    }

    async fn create_tenant(
        &self,
        actor_user_id: Uuid,
        definition: TenantDefinition,
        request_id: String,
    ) -> TenantStoreResult<TenantSummary> {
        let now = OffsetDateTime::now_utc();
        let mut transaction = self
            .pool
            .begin()
            .await
            .map_err(|_| TenantApplicationError::StoreUnavailable)?;

        let tenant_id = sqlx::query_scalar::<_, Uuid>(
            "INSERT INTO tenants (
                slug, name, description, status, api_keys_enabled,
                created_at, updated_at, disabled_at
             ) VALUES ($1, $2, $3, 'active', false, $4, $4, NULL)
             RETURNING id",
        )
        .bind(&definition.slug)
        .bind(&definition.name)
        .bind(&definition.description)
        .bind(now)
        .fetch_one(&mut *transaction)
        .await
        .map_err(|error| create_tenant_write_error(&error))?;

        sqlx::query(
            "INSERT INTO mcp_policy_state (tenant_id, current_release_id, updated_at)
             VALUES ($1, NULL, $2)",
        )
        .bind(tenant_id)
        .bind(now)
        .execute(&mut *transaction)
        .await
        .map_err(|_| TenantApplicationError::StoreUnavailable)?;

        insert_tenant_audit(
            &mut *transaction,
            NewTenantAudit {
                event_type: "tenant.create",
                actor_user_id,
                tenant_id,
                result: "success",
                request_id,
                occurred_at: now,
                details: BTreeMap::from([
                    ("slug".to_owned(), definition.slug.clone().into()),
                    ("before".to_owned(), Value::Null),
                    (
                        "after".to_owned(),
                        json!({
                            "slug": definition.slug,
                            "name": definition.name,
                            "description": definition.description,
                            "status": TenantStatus::Active.as_str(),
                            "api_keys_enabled": false,
                        }),
                    ),
                ]),
            },
        )
        .await?;

        let summary = fetch_tenant_summary(&mut *transaction, tenant_id)
            .await?
            .ok_or(TenantApplicationError::StoreUnavailable)?;
        transaction
            .commit()
            .await
            .map_err(|_| TenantApplicationError::StoreUnavailable)?;
        Ok(summary)
    }

    async fn tenant_detail(&self, tenant_id: Uuid) -> TenantStoreResult<Option<TenantSummary>> {
        fetch_tenant_summary(&self.pool, tenant_id).await
    }

    async fn update_tenant(
        &self,
        actor_user_id: Uuid,
        tenant_id: Uuid,
        update: TenantUpdate,
        request_id: String,
    ) -> TenantStoreResult<Option<TenantSummary>> {
        let mut transaction = self
            .pool
            .begin()
            .await
            .map_err(|_| TenantApplicationError::StoreUnavailable)?;
        let Some(before) = lock_tenant_status(&mut transaction, tenant_id).await? else {
            transaction
                .rollback()
                .await
                .map_err(|_| TenantApplicationError::StoreUnavailable)?;
            return Ok(None);
        };

        let now = OffsetDateTime::now_utc();
        sqlx::query(
            "UPDATE tenants SET name = $2, description = $3, updated_at = $4 WHERE id = $1",
        )
        .bind(tenant_id)
        .bind(&update.name)
        .bind(&update.description)
        .bind(now)
        .execute(&mut *transaction)
        .await
        .map_err(|_| TenantApplicationError::StoreUnavailable)?;

        insert_tenant_audit(
            &mut *transaction,
            NewTenantAudit {
                event_type: "tenant.update",
                actor_user_id,
                tenant_id,
                result: "success",
                request_id,
                occurred_at: now,
                details: BTreeMap::from([
                    ("slug".to_owned(), before.slug.clone().into()),
                    (
                        "before".to_owned(),
                        json!({ "name": before.name, "description": before.description }),
                    ),
                    (
                        "after".to_owned(),
                        json!({ "name": update.name, "description": update.description }),
                    ),
                ]),
            },
        )
        .await?;

        let summary = fetch_tenant_summary(&mut *transaction, tenant_id)
            .await?
            .ok_or(TenantApplicationError::StoreUnavailable)?;
        transaction
            .commit()
            .await
            .map_err(|_| TenantApplicationError::StoreUnavailable)?;
        Ok(Some(summary))
    }

    async fn disable_tenant(
        &self,
        actor_user_id: Uuid,
        tenant_id: Uuid,
        request_id: String,
    ) -> TenantStoreResult<Option<TenantSummary>> {
        let mut transaction = self
            .pool
            .begin()
            .await
            .map_err(|_| TenantApplicationError::StoreUnavailable)?;
        // SHARE ROW EXCLUSIVE conflicts with itself and with RowExclusive writes
        // on user_roles, so concurrent user disable/demote/bootstrap transactions
        // (which lock user_roles at start) and concurrent tenant disables cannot
        // race past the last-active-platform-admin check.
        sqlx::query("LOCK TABLE user_roles IN SHARE ROW EXCLUSIVE MODE")
            .execute(&mut *transaction)
            .await
            .map_err(|_| TenantApplicationError::StoreUnavailable)?;

        let Some(before) = lock_tenant_status(&mut transaction, tenant_id).await? else {
            transaction
                .rollback()
                .await
                .map_err(|_| TenantApplicationError::StoreUnavailable)?;
            return Ok(None);
        };
        let before_status = TenantStatus::from_str(&before.status)
            .ok_or(TenantApplicationError::StoreUnavailable)?;
        if before_status == TenantStatus::Disabled {
            transaction
                .rollback()
                .await
                .map_err(|_| TenantApplicationError::StoreUnavailable)?;
            return fetch_tenant_summary(&self.pool, tenant_id).await;
        }

        let target_has_active_admin = sqlx::query_scalar::<_, bool>(
            "SELECT EXISTS (
                SELECT 1
                FROM user_roles ur
                JOIN users u ON u.id = ur.user_id
                WHERE ur.role = 'platform_admin'
                  AND u.status = 'active'
                  AND u.tenant_id = $1
             )",
        )
        .bind(tenant_id)
        .fetch_one(&mut *transaction)
        .await
        .map_err(|_| TenantApplicationError::StoreUnavailable)?;

        let other_active_admin_exists = sqlx::query_scalar::<_, bool>(
            "SELECT EXISTS (
                SELECT 1
                FROM user_roles ur
                JOIN users u ON u.id = ur.user_id
                JOIN tenants t ON t.id = u.tenant_id
                WHERE ur.role = 'platform_admin'
                  AND u.status = 'active'
                  AND t.status = 'active'
                  AND u.tenant_id <> $1
             )",
        )
        .bind(tenant_id)
        .fetch_one(&mut *transaction)
        .await
        .map_err(|_| TenantApplicationError::StoreUnavailable)?;

        if !can_disable_tenant(target_has_active_admin, other_active_admin_exists) {
            transaction
                .rollback()
                .await
                .map_err(|_| TenantApplicationError::StoreUnavailable)?;
            insert_tenant_audit(
                &self.pool,
                NewTenantAudit {
                    event_type: "tenant.disable",
                    actor_user_id,
                    tenant_id,
                    result: "failure",
                    request_id,
                    occurred_at: OffsetDateTime::now_utc(),
                    details: BTreeMap::from([
                        ("reason".to_owned(), "last_platform_admin".into()),
                        ("slug".to_owned(), before.slug.into()),
                    ]),
                },
            )
            .await?;
            return Err(TenantApplicationError::LastPlatformAdministrator);
        }

        let now = OffsetDateTime::now_utc();
        sqlx::query(
            "UPDATE tenants
             SET status = 'disabled', disabled_at = $2, updated_at = $2
             WHERE id = $1",
        )
        .bind(tenant_id)
        .bind(now)
        .execute(&mut *transaction)
        .await
        .map_err(|_| TenantApplicationError::StoreUnavailable)?;

        let revoked_sessions = sqlx::query(
            "UPDATE sessions
             SET revoked_at = $2
             WHERE revoked_at IS NULL
               AND user_id IN (SELECT id FROM users WHERE tenant_id = $1)",
        )
        .bind(tenant_id)
        .bind(now)
        .execute(&mut *transaction)
        .await
        .map_err(|_| TenantApplicationError::StoreUnavailable)?
        .rows_affected();

        insert_tenant_audit(
            &mut *transaction,
            NewTenantAudit {
                event_type: "tenant.disable",
                actor_user_id,
                tenant_id,
                result: "success",
                request_id,
                occurred_at: now,
                details: BTreeMap::from([
                    ("slug".to_owned(), before.slug.into()),
                    (
                        "before".to_owned(),
                        json!({ "status": before_status.as_str() }),
                    ),
                    (
                        "after".to_owned(),
                        json!({ "status": TenantStatus::Disabled.as_str() }),
                    ),
                    ("revoked_session_count".to_owned(), json!(revoked_sessions)),
                ]),
            },
        )
        .await?;

        let summary = fetch_tenant_summary(&mut *transaction, tenant_id)
            .await?
            .ok_or(TenantApplicationError::StoreUnavailable)?;
        transaction
            .commit()
            .await
            .map_err(|_| TenantApplicationError::StoreUnavailable)?;
        Ok(Some(summary))
    }

    async fn enable_tenant(
        &self,
        actor_user_id: Uuid,
        tenant_id: Uuid,
        request_id: String,
    ) -> TenantStoreResult<Option<TenantSummary>> {
        let mut transaction = self
            .pool
            .begin()
            .await
            .map_err(|_| TenantApplicationError::StoreUnavailable)?;
        let Some(before) = lock_tenant_status(&mut transaction, tenant_id).await? else {
            transaction
                .rollback()
                .await
                .map_err(|_| TenantApplicationError::StoreUnavailable)?;
            return Ok(None);
        };
        let before_status = TenantStatus::from_str(&before.status)
            .ok_or(TenantApplicationError::StoreUnavailable)?;
        if before_status == TenantStatus::Active {
            transaction
                .rollback()
                .await
                .map_err(|_| TenantApplicationError::StoreUnavailable)?;
            return fetch_tenant_summary(&self.pool, tenant_id).await;
        }

        // Enabling only re-activates the tenant row; revoked sessions stay
        // revoked and users must authenticate to obtain fresh sessions.
        let now = OffsetDateTime::now_utc();
        sqlx::query(
            "UPDATE tenants
             SET status = 'active', disabled_at = NULL, updated_at = $2
             WHERE id = $1",
        )
        .bind(tenant_id)
        .bind(now)
        .execute(&mut *transaction)
        .await
        .map_err(|_| TenantApplicationError::StoreUnavailable)?;

        insert_tenant_audit(
            &mut *transaction,
            NewTenantAudit {
                event_type: "tenant.enable",
                actor_user_id,
                tenant_id,
                result: "success",
                request_id,
                occurred_at: now,
                details: BTreeMap::from([
                    ("slug".to_owned(), before.slug.into()),
                    (
                        "before".to_owned(),
                        json!({ "status": before_status.as_str() }),
                    ),
                    (
                        "after".to_owned(),
                        json!({ "status": TenantStatus::Active.as_str() }),
                    ),
                ]),
            },
        )
        .await?;

        let summary = fetch_tenant_summary(&mut *transaction, tenant_id)
            .await?
            .ok_or(TenantApplicationError::StoreUnavailable)?;
        transaction
            .commit()
            .await
            .map_err(|_| TenantApplicationError::StoreUnavailable)?;
        Ok(Some(summary))
    }

    async fn list_identity_bindings(
        &self,
        tenant_id: Uuid,
    ) -> TenantStoreResult<Option<Vec<IdentityBinding>>> {
        let tenant_exists =
            sqlx::query_scalar::<_, bool>("SELECT EXISTS (SELECT 1 FROM tenants WHERE id = $1)")
                .bind(tenant_id)
                .fetch_one(&self.pool)
                .await
                .map_err(|_| TenantApplicationError::StoreUnavailable)?;
        if !tenant_exists {
            return Ok(None);
        }

        let items = sqlx::query_as::<_, IdentityBindingRow>(
            "SELECT id, tenant_id, issuer, subject, created_at
             FROM tenant_identity_bindings
             WHERE tenant_id = $1
             ORDER BY created_at DESC, id DESC",
        )
        .bind(tenant_id)
        .fetch_all(&self.pool)
        .await
        .map_err(|_| TenantApplicationError::StoreUnavailable)?
        .into_iter()
        .map(IdentityBinding::from)
        .collect();
        Ok(Some(items))
    }

    async fn create_identity_binding(
        &self,
        actor_user_id: Uuid,
        tenant_id: Uuid,
        issuer: String,
        subject: String,
        request_id: String,
    ) -> TenantStoreResult<Option<IdentityBinding>> {
        let now = OffsetDateTime::now_utc();
        let mut transaction = self
            .pool
            .begin()
            .await
            .map_err(|_| TenantApplicationError::StoreUnavailable)?;
        let locked_tenant_status =
            sqlx::query_scalar::<_, String>("SELECT status FROM tenants WHERE id = $1 FOR UPDATE")
                .bind(tenant_id)
                .fetch_optional(&mut *transaction)
                .await
                .map_err(|_| TenantApplicationError::StoreUnavailable)?;
        let Some(locked_tenant_status) = locked_tenant_status else {
            transaction
                .rollback()
                .await
                .map_err(|_| TenantApplicationError::StoreUnavailable)?;
            return Ok(None);
        };
        if TenantStatus::from_str(&locked_tenant_status) != Some(TenantStatus::Active) {
            transaction
                .rollback()
                .await
                .map_err(|_| TenantApplicationError::StoreUnavailable)?;
            insert_tenant_audit(
                &self.pool,
                NewTenantAudit {
                    event_type: "tenant.identity_binding.create",
                    actor_user_id,
                    tenant_id,
                    result: "failure",
                    request_id,
                    occurred_at: now,
                    details: BTreeMap::from([
                        ("reason".to_owned(), "tenant_disabled".into()),
                        ("issuer".to_owned(), issuer.into()),
                        ("subject".to_owned(), subject.into()),
                    ]),
                },
            )
            .await?;
            return Err(TenantApplicationError::IdentityBindingConflict);
        }

        // Existing users keep their current tenant ownership. A binding can
        // never reassign a user who already belongs to another tenant.
        let existing_user_tenant = sqlx::query_scalar::<_, Uuid>(
            "SELECT tenant_id FROM users WHERE issuer = $1 AND subject = $2",
        )
        .bind(&issuer)
        .bind(&subject)
        .fetch_optional(&mut *transaction)
        .await
        .map_err(|_| TenantApplicationError::StoreUnavailable)?;
        if let Some(existing_tenant_id) = existing_user_tenant
            && existing_tenant_id != tenant_id
        {
            transaction
                .rollback()
                .await
                .map_err(|_| TenantApplicationError::StoreUnavailable)?;
            insert_tenant_audit(
                &self.pool,
                NewTenantAudit {
                    event_type: "tenant.identity_binding.create",
                    actor_user_id,
                    tenant_id,
                    result: "failure",
                    request_id,
                    occurred_at: now,
                    details: BTreeMap::from([
                        ("reason".to_owned(), "user_belongs_to_another_tenant".into()),
                        ("issuer".to_owned(), issuer.into()),
                        ("subject".to_owned(), subject.into()),
                    ]),
                },
            )
            .await?;
            return Err(TenantApplicationError::IdentityBindingConflict);
        }

        let binding = sqlx::query_as::<_, IdentityBindingRow>(
            "INSERT INTO tenant_identity_bindings (tenant_id, issuer, subject, created_at)
             VALUES ($1, $2, $3, $4)
             RETURNING id, tenant_id, issuer, subject, created_at",
        )
        .bind(tenant_id)
        .bind(&issuer)
        .bind(&subject)
        .bind(now)
        .fetch_one(&mut *transaction)
        .await
        .map_err(|error| binding_write_error(&error))?;
        let binding = IdentityBinding::from(binding);

        insert_tenant_audit(
            &mut *transaction,
            NewTenantAudit {
                event_type: "tenant.identity_binding.create",
                actor_user_id,
                tenant_id,
                result: "success",
                request_id,
                occurred_at: now,
                details: BTreeMap::from([
                    ("binding_id".to_owned(), binding.id.to_string().into()),
                    ("issuer".to_owned(), binding.issuer.clone().into()),
                    ("subject".to_owned(), binding.subject.clone().into()),
                ]),
            },
        )
        .await?;

        transaction
            .commit()
            .await
            .map_err(|_| TenantApplicationError::StoreUnavailable)?;
        Ok(Some(binding))
    }

    async fn delete_identity_binding(
        &self,
        actor_user_id: Uuid,
        tenant_id: Uuid,
        binding_id: Uuid,
        request_id: String,
    ) -> TenantStoreResult<bool> {
        let now = OffsetDateTime::now_utc();
        let mut transaction = self
            .pool
            .begin()
            .await
            .map_err(|_| TenantApplicationError::StoreUnavailable)?;

        // Deleting only removes the pre-binding row; existing users rows and
        // their tenant_id are intentionally left untouched.
        let deleted = sqlx::query_as::<_, IdentityBindingRow>(
            "DELETE FROM tenant_identity_bindings
             WHERE id = $1 AND tenant_id = $2
             RETURNING id, tenant_id, issuer, subject, created_at",
        )
        .bind(binding_id)
        .bind(tenant_id)
        .fetch_optional(&mut *transaction)
        .await
        .map_err(|_| TenantApplicationError::StoreUnavailable)?;
        let Some(deleted) = deleted else {
            transaction
                .rollback()
                .await
                .map_err(|_| TenantApplicationError::StoreUnavailable)?;
            return Ok(false);
        };
        let deleted = IdentityBinding::from(deleted);

        insert_tenant_audit(
            &mut *transaction,
            NewTenantAudit {
                event_type: "tenant.identity_binding.delete",
                actor_user_id,
                tenant_id,
                result: "success",
                request_id,
                occurred_at: now,
                details: BTreeMap::from([
                    ("binding_id".to_owned(), deleted.id.to_string().into()),
                    ("issuer".to_owned(), deleted.issuer.clone().into()),
                    ("subject".to_owned(), deleted.subject.clone().into()),
                ]),
            },
        )
        .await?;

        transaction
            .commit()
            .await
            .map_err(|_| TenantApplicationError::StoreUnavailable)?;
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn like_pattern_escapes_wildcards() {
        assert_eq!(escape_like_pattern(r"a%b_c\d"), r"a\%b\_c\\d");
    }

    #[test]
    fn pagination_rejects_overflow_without_panicking() {
        assert_eq!(pagination(1, 20), Ok((20, 0)));
        assert_eq!(
            pagination(u64::MAX, 100),
            Err(TenantApplicationError::InvalidQuery)
        );
    }

    #[test]
    fn tenant_without_active_platform_admin_can_always_be_disabled() {
        // A newly created tenant with no platform admin of its own must be
        // disableable even if no other tenant currently has an active admin.
        assert!(can_disable_tenant(false, false));
        assert!(can_disable_tenant(false, true));
    }

    #[test]
    fn tenant_with_active_platform_admin_requires_other_active_tenant_admin() {
        assert!(!can_disable_tenant(true, false));
        assert!(can_disable_tenant(true, true));
    }

    #[test]
    fn tenant_summary_select_has_all_summary_columns() {
        for column in [
            "id",
            "slug",
            "name",
            "description",
            "status",
            "api_keys_enabled",
            "created_at",
            "updated_at",
            "disabled_at",
            "user_count",
            "active_user_count",
            "model_count",
            "channel_count",
            "mcp_service_count",
        ] {
            assert!(
                TENANT_SUMMARY_SELECT.contains(column),
                "missing summary column {column}"
            );
        }
    }
}

#[cfg(test)]
mod postgres_tests {
    use sqlx::{PgPool, postgres::PgPoolOptions};

    use super::*;

    struct TestDatabase {
        store: PostgresStore,
        pool: PgPool,
        admin: PgPool,
        schema: String,
    }

    impl TestDatabase {
        async fn new() -> Self {
            let url = std::env::var("TIANQI_TEST_DATABASE_URL").expect(
                "TIANQI_TEST_DATABASE_URL must point to an isolated PostgreSQL 18 database",
            );
            let admin = PgPool::connect(&url).await.expect("connect test database");
            let schema = format!("tenant_pg_test_{}", Uuid::new_v4().simple());
            sqlx::query(sqlx::AssertSqlSafe(format!("CREATE SCHEMA {schema}")))
                .execute(&admin)
                .await
                .expect("create isolated schema");
            let connection_schema = schema.clone();
            let pool = PgPoolOptions::new()
                .max_connections(6)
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
            let store = PostgresStore::new(pool.clone());
            store.migrate().await.expect("run all migrations");
            Self {
                store,
                pool,
                admin,
                schema,
            }
        }

        async fn cleanup(self) {
            self.pool.close().await;
            sqlx::query(sqlx::AssertSqlSafe(format!(
                "DROP SCHEMA {} CASCADE",
                self.schema
            )))
            .execute(&self.admin)
            .await
            .expect("drop isolated schema");
            self.admin.close().await;
        }
    }

    async fn default_tenant_id(pool: &PgPool) -> Uuid {
        sqlx::query_scalar::<_, Uuid>("SELECT id FROM tenants WHERE slug = 'default'")
            .fetch_one(pool)
            .await
            .expect("default tenant")
    }

    async fn insert_user(
        pool: &PgPool,
        tenant_id: Uuid,
        issuer: &str,
        subject: &str,
        status: &str,
        platform_admin: bool,
    ) -> Uuid {
        let user_id = sqlx::query_scalar::<_, Uuid>(
            "INSERT INTO users (
                tenant_id, issuer, subject, display_name, source, status, created_at, updated_at
             ) VALUES ($1, $2, $3, $3, 'oidc', $4, NOW(), NOW())
             RETURNING id",
        )
        .bind(tenant_id)
        .bind(issuer)
        .bind(subject)
        .bind(status)
        .fetch_one(pool)
        .await
        .expect("insert user");
        if platform_admin {
            sqlx::query(
                "INSERT INTO user_roles (user_id, role, created_at)
                 VALUES ($1, 'platform_admin', NOW())",
            )
            .bind(user_id)
            .execute(pool)
            .await
            .expect("insert platform admin role");
        }
        user_id
    }

    async fn insert_session(pool: &PgPool, user_id: Uuid, tag: u64) -> [u8; 32] {
        let mut hash = [0_u8; 32];
        hash[..8].copy_from_slice(&tag.to_be_bytes());
        sqlx::query(
            "INSERT INTO sessions (
                user_id, token_hash, created_at, last_seen_at,
                idle_expires_at, absolute_expires_at
             ) VALUES ($1, $2, NOW(), NOW(), NOW() + interval '1 hour', NOW() + interval '2 hours')",
        )
        .bind(user_id)
        .bind(hash.as_slice())
        .execute(pool)
        .await
        .expect("insert session");
        hash
    }

    async fn unrevoked_session_count(pool: &PgPool, tenant_id: Uuid) -> i64 {
        sqlx::query_scalar::<_, i64>(
            "SELECT count(*)::bigint
             FROM sessions s JOIN users u ON u.id = s.user_id
             WHERE u.tenant_id = $1 AND s.revoked_at IS NULL",
        )
        .bind(tenant_id)
        .fetch_one(pool)
        .await
        .expect("count unrevoked sessions")
    }

    async fn create_test_tenant(store: &PostgresStore, actor: Uuid, slug: &str) -> TenantSummary {
        store
            .create_tenant(
                actor,
                TenantDefinition::new(slug.to_owned(), format!("Name {slug}"), None)
                    .expect("valid definition"),
                format!("req-create-{slug}"),
            )
            .await
            .expect("create tenant")
    }

    #[tokio::test]
    #[ignore = "requires an isolated PostgreSQL 18 TIANQI_TEST_DATABASE_URL"]
    async fn postgres_tenant_crud_counts_mcp_policy_and_audit() {
        let database = TestDatabase::new().await;
        let pool = &database.pool;
        let default_id = default_tenant_id(pool).await;

        // Migration backfill for default tenant.
        let default_summary = database
            .store
            .tenant_detail(default_id)
            .await
            .expect("load default")
            .expect("default exists");
        assert_eq!(default_summary.tenant.slug, "default");
        assert_eq!(default_summary.tenant.name, "default");
        assert_eq!(default_summary.tenant.status, TenantStatus::Active);
        assert_eq!(default_summary.tenant.disabled_at, None);
        assert_eq!(
            default_summary.tenant.created_at,
            default_summary.tenant.updated_at
        );
        assert!(!default_summary.tenant.api_keys_enabled);

        let actor = insert_user(
            pool,
            default_id,
            "https://idp.example",
            "actor-admin",
            "active",
            true,
        )
        .await;

        let created = create_test_tenant(&database.store, actor, "tenant-a").await;
        assert_eq!(created.tenant.slug, "tenant-a");
        assert!(!created.tenant.api_keys_enabled);
        assert_eq!(created.tenant.status, TenantStatus::Active);
        assert_eq!(created.user_count, 0);
        assert_eq!(created.model_count, 0);

        // mcp_policy_state initialized in the same transaction.
        let release_id = sqlx::query_scalar::<_, Option<Uuid>>(
            "SELECT current_release_id FROM mcp_policy_state WHERE tenant_id = $1",
        )
        .bind(created.tenant.id)
        .fetch_one(pool)
        .await
        .expect("mcp_policy_state row exists");
        assert_eq!(release_id, None);

        // Slug conflicts map to SlugConflict, missing detail to None.
        let duplicate = database
            .store
            .create_tenant(
                actor,
                TenantDefinition::new("tenant-a".to_owned(), "Dup".to_owned(), None)
                    .expect("valid definition"),
                "req-dup".to_owned(),
            )
            .await;
        assert_eq!(duplicate, Err(TenantApplicationError::SlugConflict));
        assert_eq!(database.store.tenant_detail(Uuid::new_v4()).await, Ok(None));

        // Summary counts reflect tenant-scoped rows.
        insert_user(
            pool,
            created.tenant.id,
            "https://idp.example",
            "member-1",
            "active",
            false,
        )
        .await;
        insert_user(
            pool,
            created.tenant.id,
            "https://idp.example",
            "member-2",
            "disabled",
            false,
        )
        .await;
        for (kind, name) in [("model", "m1"), ("model", "m2"), ("channel", "c1")] {
            sqlx::query(
                "INSERT INTO assets (tenant_id, kind, name, created_at, updated_at)
                 VALUES ($1, $2, $3, NOW(), NOW())",
            )
            .bind(created.tenant.id)
            .bind(kind)
            .bind(name)
            .execute(pool)
            .await
            .expect("insert asset");
        }
        sqlx::query(
            "INSERT INTO mcp_services (tenant_id, name, created_at, updated_at)
             VALUES ($1, 'svc-1', NOW(), NOW())",
        )
        .bind(created.tenant.id)
        .execute(pool)
        .await
        .expect("insert mcp service");

        let detail = database
            .store
            .tenant_detail(created.tenant.id)
            .await
            .expect("detail")
            .expect("exists");
        assert_eq!(detail.user_count, 2);
        assert_eq!(detail.active_user_count, 1);
        assert_eq!(detail.model_count, 2);
        assert_eq!(detail.channel_count, 1);
        assert_eq!(detail.mcp_service_count, 1);

        let page = database
            .store
            .list_tenants(TenantQuery {
                page: 1,
                page_size: 20,
                query: Some("tenant-a".to_owned()),
                status: Some(TenantStatus::Active),
            })
            .await
            .expect("list tenants");
        assert_eq!(page.total, 1);
        assert_eq!(page.items[0].tenant.id, created.tenant.id);

        let updated = database
            .store
            .update_tenant(
                actor,
                created.tenant.id,
                TenantUpdate::new("Renamed".to_owned(), Some("new desc".to_owned()))
                    .expect("valid update"),
                "req-update".to_owned(),
            )
            .await
            .expect("update tenant")
            .expect("exists");
        assert_eq!(updated.tenant.name, "Renamed");
        assert_eq!(updated.tenant.description.as_deref(), Some("new desc"));
        assert_eq!(updated.tenant.slug, "tenant-a");

        let cleared = database
            .store
            .update_tenant(
                actor,
                created.tenant.id,
                TenantUpdate::new("Renamed".to_owned(), None).expect("valid update"),
                "req-update-clear".to_owned(),
            )
            .await
            .expect("clear description")
            .expect("exists");
        assert_eq!(cleared.tenant.description, None);

        assert_eq!(
            database
                .store
                .update_tenant(
                    actor,
                    Uuid::new_v4(),
                    TenantUpdate::new("Nobody".to_owned(), None).expect("valid update"),
                    "req-missing".to_owned(),
                )
                .await,
            Ok(None)
        );

        let audit_counts: (i64, i64) = sqlx::query_as(
            "SELECT
                (SELECT count(*)::bigint FROM audit_events WHERE tenant_id = $1 AND result = 'success') AS count,
                (SELECT count(*)::bigint FROM audit_events WHERE tenant_id = $1 AND (subject_user_id IS NOT NULL OR actor_user_id <> $2)) AS wrong",
        )
        .bind(created.tenant.id)
        .bind(actor)
        .fetch_one(pool)
        .await
        .expect("query audit counts");
        assert_eq!(audit_counts.0, 3);
        assert_eq!(audit_counts.1, 0);

        database.cleanup().await;
    }

    #[tokio::test]
    #[ignore = "requires an isolated PostgreSQL 18 TIANQI_TEST_DATABASE_URL"]
    async fn postgres_tenant_disable_sessions_last_admin_enable_and_race() {
        let database = TestDatabase::new().await;
        let pool = &database.pool;
        let default_id = default_tenant_id(pool).await;

        // Start with NO platform_admin anywhere: a fresh admin-less tenant can be disabled.
        let actor = insert_user(
            pool,
            default_id,
            "https://idp.example",
            "bootstrap-actor",
            "active",
            false,
        )
        .await;
        let admin_less = create_test_tenant(&database.store, actor, "tenant-empty").await;
        let disabled_admin_less = database
            .store
            .disable_tenant(actor, admin_less.tenant.id, "req-disable-empty".to_owned())
            .await
            .expect("disable admin-less tenant")
            .expect("admin-less tenant exists");
        assert_eq!(disabled_admin_less.tenant.status, TenantStatus::Disabled);
        assert!(disabled_admin_less.tenant.disabled_at.is_some());

        // Grant platform_admin to actor in default and admin_b in tenant-b.
        sqlx::query(
            "INSERT INTO user_roles (user_id, role, created_at) VALUES ($1, 'platform_admin', NOW())",
        )
        .bind(actor)
        .execute(pool)
        .await
        .expect("grant actor admin");
        let tenant_b = create_test_tenant(&database.store, actor, "tenant-b").await;
        let admin_b = insert_user(
            pool,
            tenant_b.tenant.id,
            "https://idp.example",
            "admin-b",
            "active",
            true,
        )
        .await;
        let member_b = insert_user(
            pool,
            tenant_b.tenant.id,
            "https://idp.example",
            "member-b",
            "active",
            false,
        )
        .await;
        insert_session(pool, actor, 1).await;
        insert_session(pool, admin_b, 2).await;
        insert_session(pool, member_b, 3).await;

        let disabled_b = database
            .store
            .disable_tenant(actor, tenant_b.tenant.id, "req-disable-b".to_owned())
            .await
            .expect("disable tenant b")
            .expect("tenant b exists");
        assert_eq!(disabled_b.tenant.status, TenantStatus::Disabled);
        assert_eq!(unrevoked_session_count(pool, tenant_b.tenant.id).await, 0);
        assert_eq!(unrevoked_session_count(pool, default_id).await, 1);

        // Re-enable never restores revoked sessions.
        let enabled_b = database
            .store
            .enable_tenant(actor, tenant_b.tenant.id, "req-enable-b".to_owned())
            .await
            .expect("enable tenant b")
            .expect("tenant b exists");
        assert_eq!(enabled_b.tenant.status, TenantStatus::Active);
        assert_eq!(enabled_b.tenant.disabled_at, None);
        assert_eq!(unrevoked_session_count(pool, tenant_b.tenant.id).await, 0);

        // Leave default as the sole tenant with an active platform admin.
        sqlx::query("DELETE FROM user_roles WHERE user_id = $1")
            .bind(admin_b)
            .execute(pool)
            .await
            .expect("revoke admin_b platform_admin");
        let lockout = database
            .store
            .disable_tenant(actor, default_id, "req-lockout".to_owned())
            .await;
        assert_eq!(
            lockout,
            Err(TenantApplicationError::LastPlatformAdministrator)
        );
        assert_eq!(unrevoked_session_count(pool, default_id).await, 1);
        let default_after = database
            .store
            .tenant_detail(default_id)
            .await
            .expect("detail")
            .expect("default exists");
        assert_eq!(default_after.tenant.status, TenantStatus::Active);

        let failure_audit: String = sqlx::query_scalar(
            "SELECT details::text FROM audit_events
             WHERE tenant_id = $1 AND event_type = 'tenant.disable' AND result = 'failure'
             ORDER BY occurred_at DESC, id DESC LIMIT 1",
        )
        .bind(default_id)
        .fetch_one(pool)
        .await
        .expect("failure audit row");
        assert!(failure_audit.contains("last_platform_admin"));

        // Concurrent disables on the two remaining admin-holding tenants:
        // exactly one commits and the other is rejected by last_platform_admin.
        sqlx::query(
            "INSERT INTO user_roles (user_id, role, created_at)
             VALUES ($1, 'platform_admin', NOW())
             ON CONFLICT (user_id, role) DO NOTHING",
        )
        .bind(admin_b)
        .execute(pool)
        .await
        .expect("restore admin_b role");
        insert_session(pool, admin_b, 4).await;

        let disable_a = database
            .store
            .disable_tenant(actor, default_id, "race-a".to_owned());
        let disable_b =
            database
                .store
                .disable_tenant(actor, tenant_b.tenant.id, "race-b".to_owned());
        let (outcome_a, outcome_b) = tokio::join!(disable_a, disable_b);
        let successes = [&outcome_a, &outcome_b]
            .into_iter()
            .filter(|outcome| matches!(outcome, Ok(Some(_))))
            .count();
        let last_admin_rejections = [&outcome_a, &outcome_b]
            .into_iter()
            .filter(|outcome| **outcome == Err(TenantApplicationError::LastPlatformAdministrator))
            .count();
        assert_eq!(successes, 1, "exactly one concurrent disable succeeds");
        assert_eq!(last_admin_rejections, 1, "other is rejected as last admin");

        database.cleanup().await;
    }

    #[tokio::test]
    #[ignore = "requires an isolated PostgreSQL 18 TIANQI_TEST_DATABASE_URL"]
    async fn postgres_identity_bindings_ownership_uniqueness_active_and_delete() {
        let database = TestDatabase::new().await;
        let pool = &database.pool;
        let default_id = default_tenant_id(pool).await;
        let actor = insert_user(
            pool,
            default_id,
            "https://idp.example",
            "binding-actor",
            "active",
            true,
        )
        .await;
        let tenant_a = create_test_tenant(&database.store, actor, "tenant-a").await;
        let tenant_b = create_test_tenant(&database.store, actor, "tenant-b").await;
        let issuer = "https://idp.example";

        let binding = database
            .store
            .create_identity_binding(
                actor,
                tenant_a.tenant.id,
                issuer.to_owned(),
                "subject-new".to_owned(),
                "req-bind-1".to_owned(),
            )
            .await
            .expect("create binding")
            .expect("tenant a exists");
        assert_eq!(binding.tenant_id, tenant_a.tenant.id);
        assert!(!binding.id.is_nil());

        // Global (issuer, subject) uniqueness across same or different tenants.
        assert_eq!(
            database
                .store
                .create_identity_binding(
                    actor,
                    tenant_b.tenant.id,
                    issuer.to_owned(),
                    "subject-new".to_owned(),
                    "req-bind-dup".to_owned(),
                )
                .await,
            Err(TenantApplicationError::IdentityBindingConflict)
        );
        assert_eq!(
            database
                .store
                .create_identity_binding(
                    actor,
                    tenant_a.tenant.id,
                    issuer.to_owned(),
                    "subject-new".to_owned(),
                    "req-bind-dup2".to_owned(),
                )
                .await,
            Err(TenantApplicationError::IdentityBindingConflict)
        );

        // Existing user in another tenant cannot be claimed by a binding.
        let user_b = insert_user(
            pool,
            tenant_b.tenant.id,
            issuer,
            "existing-b",
            "active",
            false,
        )
        .await;
        assert_eq!(
            database
                .store
                .create_identity_binding(
                    actor,
                    tenant_a.tenant.id,
                    issuer.to_owned(),
                    "existing-b".to_owned(),
                    "req-bind-foreign".to_owned(),
                )
                .await,
            Err(TenantApplicationError::IdentityBindingConflict)
        );
        let user_b_tenant: Uuid = sqlx::query_scalar("SELECT tenant_id FROM users WHERE id = $1")
            .bind(user_b)
            .fetch_one(pool)
            .await
            .expect("user_b tenant");
        assert_eq!(user_b_tenant, tenant_b.tenant.id);

        // Existing user in the same tenant may have a binding; deleting it never
        // alters or deletes the user.
        let same_tenant_user = insert_user(
            pool,
            tenant_a.tenant.id,
            issuer,
            "same-tenant",
            "active",
            false,
        )
        .await;
        let same_binding = database
            .store
            .create_identity_binding(
                actor,
                tenant_a.tenant.id,
                issuer.to_owned(),
                "same-tenant".to_owned(),
                "req-bind-same".to_owned(),
            )
            .await
            .expect("create same-tenant binding")
            .expect("tenant exists");
        assert!(
            !database
                .store
                .delete_identity_binding(
                    actor,
                    tenant_b.tenant.id,
                    same_binding.id,
                    "req-del-wrong-tenant".to_owned(),
                )
                .await
                .expect("wrong tenant delete")
        );
        assert_eq!(
            database
                .store
                .delete_identity_binding(
                    actor,
                    tenant_a.tenant.id,
                    same_binding.id,
                    "req-del-ok".to_owned(),
                )
                .await,
            Ok(true)
        );
        let user_still_there: Option<(Uuid, String)> =
            sqlx::query_as("SELECT tenant_id, status FROM users WHERE id = $1")
                .bind(same_tenant_user)
                .fetch_optional(pool)
                .await
                .expect("user still exists");
        assert_eq!(
            user_still_there,
            Some((tenant_a.tenant.id, "active".to_owned()))
        );

        // Disabled tenant rejects new identity bindings.
        database
            .store
            .disable_tenant(actor, tenant_a.tenant.id, "req-disable-a".to_owned())
            .await
            .expect("disable tenant a");
        assert_eq!(
            database
                .store
                .create_identity_binding(
                    actor,
                    tenant_a.tenant.id,
                    issuer.to_owned(),
                    "after-disable".to_owned(),
                    "req-bind-disabled".to_owned(),
                )
                .await,
            Err(TenantApplicationError::IdentityBindingConflict)
        );
        assert_eq!(
            database
                .store
                .create_identity_binding(
                    actor,
                    Uuid::new_v4(),
                    issuer.to_owned(),
                    "missing-tenant".to_owned(),
                    "req-bind-missing".to_owned(),
                )
                .await,
            Ok(None)
        );

        let listed = database
            .store
            .list_identity_bindings(tenant_a.tenant.id)
            .await
            .expect("list bindings")
            .expect("tenant a exists");
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].id, binding.id);
        assert_eq!(
            database.store.list_identity_bindings(Uuid::new_v4()).await,
            Ok(None)
        );

        // Audit rows for these operations never carry sensitive credential keys.
        let details_rows: Vec<String> =
            sqlx::query_scalar("SELECT details::text FROM audit_events WHERE tenant_id = $1")
                .bind(tenant_a.tenant.id)
                .fetch_all(pool)
                .await
                .expect("audit details");
        assert!(details_rows.len() >= 4);
        fn assert_no_credential_keys(value: &serde_json::Value) {
            match value {
                serde_json::Value::Object(map) => {
                    for (key, inner) in map {
                        for forbidden in [
                            "token_hash",
                            "password",
                            "api_key",
                            "secret",
                            "ciphertext",
                            "nonce",
                            "authorization",
                        ] {
                            assert_ne!(key, forbidden, "audit details contain credential key");
                        }
                        assert_no_credential_keys(inner);
                    }
                }
                serde_json::Value::Array(items) => {
                    for item in items {
                        assert_no_credential_keys(item);
                    }
                }
                _ => {}
            }
        }
        for details in details_rows {
            let value: serde_json::Value =
                serde_json::from_str(&details).expect("valid audit details json");
            assert_no_credential_keys(&value);
        }

        database.cleanup().await;
    }
}
