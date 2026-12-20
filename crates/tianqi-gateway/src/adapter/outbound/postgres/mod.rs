mod asset;
mod discovery;
mod governance;
mod llm_identity;
mod llm_messages;
mod mcp;
mod record;

use std::{collections::BTreeMap, time::Duration};

use async_trait::async_trait;
use record::{AuditRow, UserRow};
use sqlx::{FromRow, PgPool, Postgres, QueryBuilder, Transaction};
use time::OffsetDateTime;
use uuid::Uuid;

use crate::{
    application::identity::{
        AuditEvent, AuditPage, AuditQuery, AuthStore, DirectoryStore, IdentityApplicationError,
        LoginAttempt, LoginTransaction, NewLoginAttempt, NewSession, SessionView, UserPage,
        UserQuery, UserUpdateTransaction, VerifiedIdentity,
    },
    domain::identity::{User, UserStatus, UserUpdate},
};

const USER_SELECT: &str = r#"
SELECT
    u.id,
    u.issuer,
    u.subject,
    u.email,
    u.display_name,
    u.source,
    t.slug AS tenant,
    u.status,
    COALESCE(
        (SELECT array_agg(ur.role ORDER BY ur.role)
         FROM user_roles ur WHERE ur.user_id = u.id),
        ARRAY[]::text[]
    ) AS roles,
    COALESCE(
        (SELECT array_agg(g.id ORDER BY g.id)
         FROM "groups" g
         JOIN user_group_memberships ugm ON ugm.group_id = g.id
         WHERE ugm.user_id = u.id),
        ARRAY[]::uuid[]
    ) AS group_ids,
    COALESCE(
        (SELECT array_agg(g.name ORDER BY g.name)
         FROM "groups" g
         JOIN user_group_memberships ugm ON ugm.group_id = g.id
         WHERE ugm.user_id = u.id),
        ARRAY[]::text[]
    ) AS groups,
    u.last_login_at,
    (SELECT count(*)::bigint
     FROM sessions s
     WHERE s.user_id = u.id
       AND s.revoked_at IS NULL
       AND s.idle_expires_at > CURRENT_TIMESTAMP
       AND s.absolute_expires_at > CURRENT_TIMESTAMP) AS session_count
FROM users u
JOIN tenants t ON t.id = u.tenant_id
"#;

const AUDIT_SELECT: &str = r#"
SELECT
    id,
    event_type,
    actor_user_id,
    subject_user_id,
    result,
    request_id,
    occurred_at,
    details::text AS details
FROM audit_events
"#;

type PgTransaction = Transaction<'static, Postgres>;
type StoreResult<T> = Result<T, IdentityApplicationError>;

#[derive(Clone)]
pub(crate) struct PostgresStore {
    pool: PgPool,
}

impl PostgresStore {
    pub(crate) fn new(pool: PgPool) -> Self {
        Self { pool }
    }

    pub(crate) async fn migrate(&self) -> Result<(), sqlx::migrate::MigrateError> {
        sqlx::migrate!("./migrations").run(&self.pool).await
    }
}

struct PostgresLoginTransaction {
    transaction: PgTransaction,
}

struct PostgresUserUpdateTransaction {
    transaction: PgTransaction,
    target_user_id: Uuid,
}

struct NewAuditEvent {
    event_type: &'static str,
    actor_user_id: Option<Uuid>,
    subject_user_id: Option<Uuid>,
    result: &'static str,
    request_id: String,
    occurred_at: OffsetDateTime,
    details: BTreeMap<String, serde_json::Value>,
}

#[derive(FromRow)]
struct AuthenticatedSessionRow {
    user_id: Uuid,
    idle_expires_at: OffsetDateTime,
}

fn store_unavailable<T>() -> StoreResult<T> {
    Err(IdentityApplicationError::StoreUnavailable)
}

async fn begin_locked_transaction(pool: &PgPool) -> StoreResult<PgTransaction> {
    let mut transaction = pool
        .begin()
        .await
        .map_err(|_| IdentityApplicationError::StoreUnavailable)?;
    sqlx::query("LOCK TABLE user_roles IN SHARE ROW EXCLUSIVE MODE")
        .execute(&mut *transaction)
        .await
        .map_err(|_| IdentityApplicationError::StoreUnavailable)?;
    Ok(transaction)
}

async fn fetch_user<'e, E>(
    executor: E,
    user_id: Uuid,
    for_update: bool,
) -> StoreResult<Option<User>>
where
    E: sqlx::Executor<'e, Database = Postgres>,
{
    let mut query = QueryBuilder::<Postgres>::new(USER_SELECT);
    query.push(" WHERE u.id = ");
    query.push_bind(user_id);
    if for_update {
        query.push(" FOR UPDATE OF u");
    }
    query
        .build_query_as::<UserRow>()
        .fetch_optional(executor)
        .await
        .map_err(|_| IdentityApplicationError::StoreUnavailable)?
        .map(User::try_from)
        .transpose()
}

async fn active_platform_admin_count<'e, E>(executor: E) -> StoreResult<u64>
where
    E: sqlx::Executor<'e, Database = Postgres>,
{
    let count = sqlx::query_scalar::<_, i64>(
        "SELECT count(*)::bigint
         FROM user_roles ur
         JOIN users u ON u.id = ur.user_id
         WHERE ur.role = 'platform_admin' AND u.status = 'active'",
    )
    .fetch_one(executor)
    .await
    .map_err(|_| IdentityApplicationError::StoreUnavailable)?;
    u64::try_from(count).map_err(|_| IdentityApplicationError::StoreUnavailable)
}

async fn insert_audit_event<'e, E>(executor: E, event: NewAuditEvent) -> StoreResult<()>
where
    E: sqlx::Executor<'e, Database = Postgres>,
{
    let details = serde_json::to_string(&event.details)
        .map_err(|_| IdentityApplicationError::StoreUnavailable)?;
    sqlx::query(
        "INSERT INTO audit_events (
            event_type, actor_user_id, subject_user_id, result,
            request_id, occurred_at, details
         ) VALUES ($1, $2, $3, $4, $5, $6, $7::jsonb)",
    )
    .bind(event.event_type)
    .bind(event.actor_user_id)
    .bind(event.subject_user_id)
    .bind(event.result)
    .bind(event.request_id)
    .bind(event.occurred_at)
    .bind(details)
    .execute(executor)
    .await
    .map_err(|_| IdentityApplicationError::StoreUnavailable)?;
    Ok(())
}

fn pagination(page: u64, page_size: u64) -> StoreResult<(i64, i64)> {
    let limit = i64::try_from(page_size).map_err(|_| IdentityApplicationError::StoreUnavailable)?;
    let offset = page
        .checked_sub(1)
        .and_then(|page| page.checked_mul(page_size))
        .and_then(|offset| i64::try_from(offset).ok())
        .ok_or(IdentityApplicationError::StoreUnavailable)?;
    Ok((limit, offset))
}

fn push_user_filters(query: &mut QueryBuilder<Postgres>, filters: &UserQuery) {
    if let Some(search) = filters.query.as_deref() {
        let pattern = format!("%{}%", escape_like_pattern(search));
        query.push(" AND (u.email ILIKE ");
        query.push_bind(pattern.clone());
        query.push(" ESCAPE '\\' OR u.display_name ILIKE ");
        query.push_bind(pattern.clone());
        query.push(" ESCAPE '\\' OR u.subject ILIKE ");
        query.push_bind(pattern);
        query.push(" ESCAPE '\\')");
    }
    if let Some(status) = filters.status {
        query.push(" AND u.status = ");
        query.push_bind(status.as_str());
    }
}

fn push_audit_filters(query: &mut QueryBuilder<Postgres>, filters: &AuditQuery) {
    if let Some(user_id) = filters.user_id {
        query.push(" AND subject_user_id = ");
        query.push_bind(user_id);
    }
    if let Some(actor_id) = filters.actor_id {
        query.push(" AND actor_user_id = ");
        query.push_bind(actor_id);
    }
    if let Some(from) = filters.from {
        query.push(" AND occurred_at >= ");
        query.push_bind(from);
    }
    if let Some(to) = filters.to {
        query.push(" AND occurred_at <= ");
        query.push_bind(to);
    }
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

fn user_audit_state(user: &User) -> serde_json::Value {
    let roles = user
        .roles
        .iter()
        .map(|role| role.as_str())
        .collect::<Vec<_>>();
    serde_json::json!({
        "status": user.status.as_str(),
        "roles": roles,
    })
}

#[async_trait]
impl AuthStore for PostgresStore {
    async fn create_login_attempt(&self, attempt: NewLoginAttempt) -> StoreResult<()> {
        let mut transaction = self
            .pool
            .begin()
            .await
            .map_err(|_| IdentityApplicationError::StoreUnavailable)?;
        sqlx::query("DELETE FROM login_attempts WHERE expires_at <= $1")
            .bind(OffsetDateTime::now_utc())
            .execute(&mut *transaction)
            .await
            .map_err(|_| IdentityApplicationError::StoreUnavailable)?;
        sqlx::query(
            "INSERT INTO login_attempts (
                state_hash, browser_hash, nonce, pkce_verifier, return_to, created_at, expires_at
             ) VALUES ($1, $2, $3, $4, $5, $6, $7)",
        )
        .bind(attempt.state_hash.as_slice())
        .bind(attempt.browser_hash.as_slice())
        .bind(attempt.nonce)
        .bind(attempt.pkce_verifier)
        .bind(attempt.return_to)
        .bind(OffsetDateTime::now_utc())
        .bind(attempt.expires_at)
        .execute(&mut *transaction)
        .await
        .map_err(|_| IdentityApplicationError::StoreUnavailable)?;
        transaction
            .commit()
            .await
            .map_err(|_| IdentityApplicationError::StoreUnavailable)
    }

    async fn consume_login_attempt(
        &self,
        state_hash: [u8; 32],
        browser_hash: [u8; 32],
        now: OffsetDateTime,
    ) -> StoreResult<Option<LoginAttempt>> {
        let mut transaction = self
            .pool
            .begin()
            .await
            .map_err(|_| IdentityApplicationError::StoreUnavailable)?;
        let consumed = sqlx::query_as::<_, (String, String, String)>(
            "DELETE FROM login_attempts
             WHERE state_hash = $1 AND browser_hash = $2 AND expires_at > $3
             RETURNING nonce, pkce_verifier, return_to",
        )
        .bind(state_hash.as_slice())
        .bind(browser_hash.as_slice())
        .bind(now)
        .fetch_optional(&mut *transaction)
        .await
        .map_err(|_| IdentityApplicationError::StoreUnavailable)?;
        sqlx::query("DELETE FROM login_attempts WHERE expires_at <= $1")
            .bind(now)
            .execute(&mut *transaction)
            .await
            .map_err(|_| IdentityApplicationError::StoreUnavailable)?;
        transaction
            .commit()
            .await
            .map_err(|_| IdentityApplicationError::StoreUnavailable)?;

        Ok(
            consumed.map(|(nonce, pkce_verifier, return_to)| LoginAttempt {
                nonce,
                pkce_verifier,
                return_to,
            }),
        )
    }

    async fn begin_login(&self) -> StoreResult<Box<dyn LoginTransaction>> {
        Ok(Box::new(PostgresLoginTransaction {
            transaction: begin_locked_transaction(&self.pool).await?,
        }))
    }

    async fn authenticate(
        &self,
        token_hash: [u8; 32],
        idle_timeout: Duration,
        now: OffsetDateTime,
    ) -> StoreResult<Option<SessionView>> {
        if idle_timeout.is_zero() {
            return Ok(None);
        }
        let idle_timeout = time::Duration::try_from(idle_timeout)
            .map_err(|_| IdentityApplicationError::StoreUnavailable)?;
        let next_idle_expiry = now
            .checked_add(idle_timeout)
            .ok_or(IdentityApplicationError::StoreUnavailable)?;
        let mut transaction = self
            .pool
            .begin()
            .await
            .map_err(|_| IdentityApplicationError::StoreUnavailable)?;
        let session = sqlx::query_as::<_, AuthenticatedSessionRow>(
            "UPDATE sessions AS s
             SET last_seen_at = $1,
                 idle_expires_at = LEAST($2, s.absolute_expires_at)
             FROM users AS u
             WHERE s.user_id = u.id
               AND s.token_hash = $3
               AND s.revoked_at IS NULL
               AND s.idle_expires_at > $1
               AND s.absolute_expires_at > $1
               AND u.status = 'active'
             RETURNING s.user_id, s.idle_expires_at",
        )
        .bind(now)
        .bind(next_idle_expiry)
        .bind(token_hash.as_slice())
        .fetch_optional(&mut *transaction)
        .await
        .map_err(|_| IdentityApplicationError::StoreUnavailable)?;

        let Some(session) = session else {
            transaction
                .rollback()
                .await
                .map_err(|_| IdentityApplicationError::StoreUnavailable)?;
            return Ok(None);
        };
        let user = fetch_user(&mut *transaction, session.user_id, false)
            .await?
            .ok_or(IdentityApplicationError::StoreUnavailable)?;
        if user.status != UserStatus::Active {
            transaction
                .rollback()
                .await
                .map_err(|_| IdentityApplicationError::StoreUnavailable)?;
            return Ok(None);
        }
        transaction
            .commit()
            .await
            .map_err(|_| IdentityApplicationError::StoreUnavailable)?;

        Ok(Some(SessionView {
            user,
            expires_at: session.idle_expires_at,
        }))
    }

    async fn logout(&self, token_hash: [u8; 32], request_id: String) -> StoreResult<Option<User>> {
        let now = OffsetDateTime::now_utc();
        let mut transaction = self
            .pool
            .begin()
            .await
            .map_err(|_| IdentityApplicationError::StoreUnavailable)?;
        let user_id = sqlx::query_scalar::<_, Uuid>(
            "UPDATE sessions
             SET revoked_at = $1
             WHERE token_hash = $2 AND revoked_at IS NULL
             RETURNING user_id",
        )
        .bind(now)
        .bind(token_hash.as_slice())
        .fetch_optional(&mut *transaction)
        .await
        .map_err(|_| IdentityApplicationError::StoreUnavailable)?;
        let Some(user_id) = user_id else {
            transaction
                .rollback()
                .await
                .map_err(|_| IdentityApplicationError::StoreUnavailable)?;
            return Ok(None);
        };
        let user = fetch_user(&mut *transaction, user_id, false)
            .await?
            .ok_or(IdentityApplicationError::StoreUnavailable)?;
        insert_audit_event(
            &mut *transaction,
            NewAuditEvent {
                event_type: "logout",
                actor_user_id: Some(user_id),
                subject_user_id: Some(user_id),
                result: "success",
                request_id,
                occurred_at: now,
                details: BTreeMap::new(),
            },
        )
        .await?;
        transaction
            .commit()
            .await
            .map_err(|_| IdentityApplicationError::StoreUnavailable)?;
        Ok(Some(user))
    }

    async fn record_login_failure(
        &self,
        request_id: String,
        reason: &'static str,
    ) -> StoreResult<()> {
        insert_audit_event(
            &self.pool,
            NewAuditEvent {
                event_type: "login",
                actor_user_id: None,
                subject_user_id: None,
                result: "failure",
                request_id,
                occurred_at: OffsetDateTime::now_utc(),
                details: BTreeMap::from([("reason".to_owned(), reason.into())]),
            },
        )
        .await
    }
}

#[async_trait]
impl LoginTransaction for PostgresLoginTransaction {
    async fn active_platform_admin_count(&mut self) -> StoreResult<u64> {
        active_platform_admin_count(&mut *self.transaction).await
    }

    async fn sync_identity(
        &mut self,
        identity: &VerifiedIdentity,
        bootstrap_administrator: bool,
        request_id: String,
    ) -> StoreResult<User> {
        let now = OffsetDateTime::now_utc();
        let tenant_id =
            sqlx::query_scalar::<_, Uuid>("SELECT id FROM tenants WHERE slug = 'default'")
                .fetch_one(&mut *self.transaction)
                .await
                .map_err(|_| IdentityApplicationError::StoreUnavailable)?;
        let existing_user = sqlx::query_scalar::<_, Uuid>(
            "SELECT id FROM users WHERE issuer = $1 AND subject = $2 FOR UPDATE",
        )
        .bind(&identity.issuer)
        .bind(&identity.subject)
        .fetch_optional(&mut *self.transaction)
        .await
        .map_err(|_| IdentityApplicationError::StoreUnavailable)?;

        let user_id = if let Some(user_id) = existing_user {
            sqlx::query(
                "UPDATE users
                 SET email = $2, display_name = $3, updated_at = $4
                 WHERE id = $1",
            )
            .bind(user_id)
            .bind(&identity.email)
            .bind(&identity.display_name)
            .bind(now)
            .execute(&mut *self.transaction)
            .await
            .map_err(|_| IdentityApplicationError::StoreUnavailable)?;
            user_id
        } else {
            sqlx::query_scalar::<_, Uuid>(
                "INSERT INTO users (
                    tenant_id, issuer, subject, email, display_name, source,
                    status, created_at, updated_at
                 ) VALUES ($1, $2, $3, $4, $5, 'oidc', 'active', $6, $6)
                 RETURNING id",
            )
            .bind(tenant_id)
            .bind(&identity.issuer)
            .bind(&identity.subject)
            .bind(&identity.email)
            .bind(&identity.display_name)
            .bind(now)
            .fetch_one(&mut *self.transaction)
            .await
            .map_err(|_| IdentityApplicationError::StoreUnavailable)?
        };

        for currency in ["CNY", "USD"] {
            sqlx::query(
                "INSERT INTO money_accounts (user_id, currency, updated_at) VALUES ($1, $2, $3)
                 ON CONFLICT (user_id, currency) DO NOTHING",
            )
            .bind(user_id)
            .bind(currency)
            .bind(now)
            .execute(&mut *self.transaction)
            .await
            .map_err(|_| IdentityApplicationError::StoreUnavailable)?;
        }

        sqlx::query("DELETE FROM user_group_memberships WHERE user_id = $1")
            .bind(user_id)
            .execute(&mut *self.transaction)
            .await
            .map_err(|_| IdentityApplicationError::StoreUnavailable)?;
        for group_name in &identity.groups {
            let group_id = sqlx::query_scalar::<_, Uuid>(
                "INSERT INTO \"groups\" (tenant_id, name, created_at)
                 VALUES ($1, $2, $3)
                 ON CONFLICT (tenant_id, name) DO UPDATE SET name = EXCLUDED.name
                 RETURNING id",
            )
            .bind(tenant_id)
            .bind(group_name)
            .bind(now)
            .fetch_one(&mut *self.transaction)
            .await
            .map_err(|_| IdentityApplicationError::StoreUnavailable)?;
            sqlx::query(
                "INSERT INTO user_group_memberships (user_id, group_id, created_at)
                 VALUES ($1, $2, $3)
                 ON CONFLICT (user_id, group_id) DO NOTHING",
            )
            .bind(user_id)
            .bind(group_id)
            .bind(now)
            .execute(&mut *self.transaction)
            .await
            .map_err(|_| IdentityApplicationError::StoreUnavailable)?;
        }

        if bootstrap_administrator {
            let inserted_administrator = sqlx::query(
                "INSERT INTO user_roles (user_id, role, created_at)
                 VALUES ($1, 'platform_admin', $2)
                 ON CONFLICT (user_id, role) DO NOTHING",
            )
            .bind(user_id)
            .bind(now)
            .execute(&mut *self.transaction)
            .await
            .map_err(|_| IdentityApplicationError::StoreUnavailable)?
            .rows_affected();
            if inserted_administrator == 1 {
                insert_audit_event(
                    &mut *self.transaction,
                    NewAuditEvent {
                        event_type: "user.bootstrap",
                        actor_user_id: Some(user_id),
                        subject_user_id: Some(user_id),
                        result: "success",
                        request_id,
                        occurred_at: now,
                        details: BTreeMap::from([(
                            "after".to_owned(),
                            serde_json::json!({"roles":["platform_admin"]}),
                        )]),
                    },
                )
                .await?;
            }
        }

        fetch_user(&mut *self.transaction, user_id, false)
            .await?
            .ok_or(IdentityApplicationError::StoreUnavailable)
    }

    async fn create_session(
        &mut self,
        user_id: Uuid,
        session: NewSession,
        previous_token_hash: Option<[u8; 32]>,
    ) -> StoreResult<()> {
        if let Some(previous_token_hash) = previous_token_hash {
            sqlx::query(
                "UPDATE sessions
                 SET revoked_at = $1
                 WHERE token_hash = $2 AND revoked_at IS NULL",
            )
            .bind(session.created_at)
            .bind(previous_token_hash.as_slice())
            .execute(&mut *self.transaction)
            .await
            .map_err(|_| IdentityApplicationError::StoreUnavailable)?;
        }
        sqlx::query(
            "INSERT INTO sessions (
                user_id, token_hash, created_at, last_seen_at,
                idle_expires_at, absolute_expires_at
             ) VALUES ($1, $2, $3, $3, $4, $5)",
        )
        .bind(user_id)
        .bind(session.token_hash.as_slice())
        .bind(session.created_at)
        .bind(session.idle_expires_at)
        .bind(session.absolute_expires_at)
        .execute(&mut *self.transaction)
        .await
        .map_err(|_| IdentityApplicationError::StoreUnavailable)?;
        Ok(())
    }

    async fn record_login_result(
        &mut self,
        user_id: Uuid,
        request_id: String,
        success: bool,
    ) -> StoreResult<()> {
        let now = OffsetDateTime::now_utc();
        if success {
            sqlx::query("UPDATE users SET last_login_at = $2, updated_at = $2 WHERE id = $1")
                .bind(user_id)
                .bind(now)
                .execute(&mut *self.transaction)
                .await
                .map_err(|_| IdentityApplicationError::StoreUnavailable)?;
        }
        insert_audit_event(
            &mut *self.transaction,
            NewAuditEvent {
                event_type: "login",
                actor_user_id: Some(user_id),
                subject_user_id: Some(user_id),
                result: if success { "success" } else { "failure" },
                request_id,
                occurred_at: now,
                details: BTreeMap::new(),
            },
        )
        .await
    }

    async fn commit(self: Box<Self>) -> StoreResult<()> {
        self.transaction
            .commit()
            .await
            .map_err(|_| IdentityApplicationError::StoreUnavailable)
    }
}

#[async_trait]
impl DirectoryStore for PostgresStore {
    async fn list_users(&self, query: UserQuery) -> StoreResult<UserPage> {
        let mut count =
            QueryBuilder::<Postgres>::new("SELECT count(*)::bigint FROM users u WHERE true");
        push_user_filters(&mut count, &query);
        let total = count
            .build_query_scalar::<i64>()
            .fetch_one(&self.pool)
            .await
            .map_err(|_| IdentityApplicationError::StoreUnavailable)?;
        let total = u64::try_from(total).map_err(|_| IdentityApplicationError::StoreUnavailable)?;
        let (limit, offset) = pagination(query.page, query.page_size)?;

        let mut users = QueryBuilder::<Postgres>::new(USER_SELECT);
        users.push(" WHERE true");
        push_user_filters(&mut users, &query);
        users.push(" ORDER BY u.created_at DESC, u.id DESC LIMIT ");
        users.push_bind(limit);
        users.push(" OFFSET ");
        users.push_bind(offset);
        let items = users
            .build_query_as::<UserRow>()
            .fetch_all(&self.pool)
            .await
            .map_err(|_| IdentityApplicationError::StoreUnavailable)?
            .into_iter()
            .map(User::try_from)
            .collect::<StoreResult<Vec<_>>>()?;

        Ok(UserPage {
            items,
            page: query.page,
            page_size: query.page_size,
            total,
        })
    }

    async fn user_detail(&self, user_id: Uuid) -> StoreResult<Option<(User, Vec<AuditEvent>)>> {
        let Some(user) = fetch_user(&self.pool, user_id, false).await? else {
            return Ok(None);
        };
        let audit = sqlx::query_as::<_, AuditRow>(
            "SELECT id, event_type, actor_user_id, subject_user_id, result,
                    request_id, occurred_at, details::text AS details
             FROM audit_events
             WHERE subject_user_id = $1 OR actor_user_id = $1
             ORDER BY occurred_at DESC, id DESC
             LIMIT 50",
        )
        .bind(user_id)
        .fetch_all(&self.pool)
        .await
        .map_err(|_| IdentityApplicationError::StoreUnavailable)?
        .into_iter()
        .map(AuditEvent::try_from)
        .collect::<StoreResult<Vec<_>>>()?;
        Ok(Some((user, audit)))
    }

    async fn begin_user_update(
        &self,
        user_id: Uuid,
    ) -> StoreResult<Box<dyn UserUpdateTransaction>> {
        Ok(Box::new(PostgresUserUpdateTransaction {
            transaction: begin_locked_transaction(&self.pool).await?,
            target_user_id: user_id,
        }))
    }

    async fn record_update_failure(
        &self,
        actor_user_id: Uuid,
        target_user_id: Uuid,
        update: UserUpdate,
        request_id: String,
        reason: &'static str,
    ) -> StoreResult<()> {
        let after = match &update {
            UserUpdate::SetStatus(status) => serde_json::json!({ "status": status.as_str() }),
            UserUpdate::SetRoles(roles) => serde_json::json!({
                "roles": roles.iter().map(|role| role.as_str()).collect::<Vec<_>>()
            }),
        };
        let subject_user_id = sqlx::query_scalar::<_, Uuid>("SELECT id FROM users WHERE id = $1")
            .bind(target_user_id)
            .fetch_optional(&self.pool)
            .await
            .map_err(|_| IdentityApplicationError::StoreUnavailable)?;
        insert_audit_event(
            &self.pool,
            NewAuditEvent {
                event_type: "user.update",
                actor_user_id: Some(actor_user_id),
                subject_user_id,
                result: "failure",
                request_id,
                occurred_at: OffsetDateTime::now_utc(),
                details: BTreeMap::from([
                    ("reason".to_owned(), reason.into()),
                    (
                        "target_user_id".to_owned(),
                        target_user_id.to_string().into(),
                    ),
                    ("after".to_owned(), after),
                ]),
            },
        )
        .await
    }

    async fn list_audit_events(&self, query: AuditQuery) -> StoreResult<AuditPage> {
        let mut count =
            QueryBuilder::<Postgres>::new("SELECT count(*)::bigint FROM audit_events WHERE true");
        push_audit_filters(&mut count, &query);
        let total = count
            .build_query_scalar::<i64>()
            .fetch_one(&self.pool)
            .await
            .map_err(|_| IdentityApplicationError::StoreUnavailable)?;
        let total = u64::try_from(total).map_err(|_| IdentityApplicationError::StoreUnavailable)?;
        let (limit, offset) = pagination(query.page, query.page_size)?;

        let mut events = QueryBuilder::<Postgres>::new(AUDIT_SELECT);
        events.push(" WHERE true");
        push_audit_filters(&mut events, &query);
        events.push(" ORDER BY occurred_at DESC, id DESC LIMIT ");
        events.push_bind(limit);
        events.push(" OFFSET ");
        events.push_bind(offset);
        let items = events
            .build_query_as::<AuditRow>()
            .fetch_all(&self.pool)
            .await
            .map_err(|_| IdentityApplicationError::StoreUnavailable)?
            .into_iter()
            .map(AuditEvent::try_from)
            .collect::<StoreResult<Vec<_>>>()?;

        Ok(AuditPage {
            items,
            page: query.page,
            page_size: query.page_size,
            total,
        })
    }
}

#[async_trait]
impl UserUpdateTransaction for PostgresUserUpdateTransaction {
    async fn target_user(&mut self) -> StoreResult<Option<User>> {
        fetch_user(&mut *self.transaction, self.target_user_id, true).await
    }

    async fn active_platform_admin_count(&mut self) -> StoreResult<u64> {
        active_platform_admin_count(&mut *self.transaction).await
    }

    async fn apply(
        &mut self,
        actor_user_id: Uuid,
        target_user_id: Uuid,
        update: UserUpdate,
        request_id: String,
    ) -> StoreResult<User> {
        if target_user_id != self.target_user_id {
            return store_unavailable();
        }
        let before = fetch_user(&mut *self.transaction, target_user_id, true)
            .await?
            .ok_or(IdentityApplicationError::UserNotFound)?;
        let now = OffsetDateTime::now_utc();

        match update {
            UserUpdate::SetRoles(roles) => {
                let roles_changed = before.roles != roles;
                sqlx::query("DELETE FROM user_roles WHERE user_id = $1")
                    .bind(target_user_id)
                    .execute(&mut *self.transaction)
                    .await
                    .map_err(|_| IdentityApplicationError::StoreUnavailable)?;
                for role in roles {
                    sqlx::query(
                        "INSERT INTO user_roles (user_id, role, created_at)
                         VALUES ($1, $2, $3)",
                    )
                    .bind(target_user_id)
                    .bind(role.as_str())
                    .bind(now)
                    .execute(&mut *self.transaction)
                    .await
                    .map_err(|_| IdentityApplicationError::StoreUnavailable)?;
                }
                if roles_changed {
                    sqlx::query(
                        "UPDATE sessions SET revoked_at = $2
                         WHERE user_id = $1 AND revoked_at IS NULL",
                    )
                    .bind(target_user_id)
                    .bind(now)
                    .execute(&mut *self.transaction)
                    .await
                    .map_err(|_| IdentityApplicationError::StoreUnavailable)?;
                }
            }
            UserUpdate::SetStatus(status) => {
                sqlx::query("UPDATE users SET status = $2, updated_at = $3 WHERE id = $1")
                    .bind(target_user_id)
                    .bind(status.as_str())
                    .bind(now)
                    .execute(&mut *self.transaction)
                    .await
                    .map_err(|_| IdentityApplicationError::StoreUnavailable)?;
                if status == UserStatus::Disabled {
                    sqlx::query(
                        "UPDATE sessions SET revoked_at = $2
                         WHERE user_id = $1 AND revoked_at IS NULL",
                    )
                    .bind(target_user_id)
                    .bind(now)
                    .execute(&mut *self.transaction)
                    .await
                    .map_err(|_| IdentityApplicationError::StoreUnavailable)?;
                }
            }
        }
        sqlx::query("UPDATE users SET updated_at = $2 WHERE id = $1")
            .bind(target_user_id)
            .bind(now)
            .execute(&mut *self.transaction)
            .await
            .map_err(|_| IdentityApplicationError::StoreUnavailable)?;

        let after = fetch_user(&mut *self.transaction, target_user_id, false)
            .await?
            .ok_or(IdentityApplicationError::StoreUnavailable)?;
        let details = BTreeMap::from([
            ("before".to_owned(), user_audit_state(&before)),
            ("after".to_owned(), user_audit_state(&after)),
        ]);
        insert_audit_event(
            &mut *self.transaction,
            NewAuditEvent {
                event_type: "user.update",
                actor_user_id: Some(actor_user_id),
                subject_user_id: Some(target_user_id),
                result: "success",
                request_id,
                occurred_at: now,
                details,
            },
        )
        .await?;
        Ok(after)
    }

    async fn commit(self: Box<Self>) -> StoreResult<()> {
        self.transaction
            .commit()
            .await
            .map_err(|_| IdentityApplicationError::StoreUnavailable)
    }
}

#[cfg(test)]
mod tests {
    use super::escape_like_pattern;

    #[test]
    fn user_search_escapes_like_wildcards() {
        assert_eq!(escape_like_pattern(r"a%b_c\d"), r"a\%b\_c\\d");
    }
}
