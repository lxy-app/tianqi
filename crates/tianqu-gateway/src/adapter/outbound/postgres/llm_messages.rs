use async_trait::async_trait;
use time::OffsetDateTime;
use uuid::Uuid;

use super::PostgresStore;
use crate::{
    application::llm::{
        BeginMessage, FinishMessage, LlmError, MessageStore, MessageTarget, MessageTerminalStatus,
    },
    domain::{
        identity::UserStatus,
        quota::{TokenAccount, TokenUsage},
    },
};

#[async_trait]
impl MessageStore for PostgresStore {
    async fn begin_message(&self, begin: BeginMessage) -> Result<Uuid, LlmError> {
        let mut transaction = self
            .pool
            .begin()
            .await
            .map_err(|_| LlmError::StoreUnavailable)?;
        let authorized = sqlx::query_scalar::<_, bool>(
            "SELECT EXISTS (
                SELECT 1 FROM user_group_memberships membership
                JOIN group_model_grants model_grant ON model_grant.group_id = membership.group_id
                WHERE membership.user_id = $1 AND model_grant.model_asset_id = $2
             )",
        )
        .bind(begin.user_id)
        .bind(begin.model_id)
        .fetch_one(&mut *transaction)
        .await
        .map_err(|_| LlmError::StoreUnavailable)?;
        if !authorized {
            return Err(LlmError::Forbidden);
        }
        let status = sqlx::query_scalar::<_, String>("SELECT status FROM users WHERE id = $1")
            .bind(begin.user_id)
            .fetch_optional(&mut *transaction)
            .await
            .map_err(|_| LlmError::StoreUnavailable)?
            .ok_or(LlmError::Unauthenticated)?;
        if status != UserStatus::Active.as_str() {
            return Err(LlmError::Unauthenticated);
        }
        if let Some(key_id) = begin.api_key_id {
            let allowed = sqlx::query_scalar::<_, bool>(
                "SELECT EXISTS (
                    SELECT 1 FROM user_api_keys key
                    JOIN users u ON u.id = key.user_id
                    JOIN tenants tenant ON tenant.id = u.tenant_id
                    WHERE key.id = $1 AND key.user_id = $2
                      AND key.revoked_at IS NULL
                      AND (key.expires_at IS NULL OR key.expires_at > now())
                      AND (u.api_keys_enabled OR tenant.api_keys_enabled)
                 )",
            )
            .bind(key_id)
            .bind(begin.user_id)
            .fetch_one(&mut *transaction)
            .await
            .map_err(|_| LlmError::StoreUnavailable)?;
            if !allowed {
                return Err(LlmError::Unauthenticated);
            }
        }
        sqlx::query(
            "INSERT INTO token_accounts (user_id, updated_at) VALUES ($1, $2)
             ON CONFLICT (user_id) DO NOTHING",
        )
        .bind(begin.user_id)
        .bind(begin.created_at)
        .execute(&mut *transaction)
        .await
        .map_err(|_| LlmError::StoreUnavailable)?;
        let current = sqlx::query_as::<_, (i64, i64)>(
            "SELECT balance_tokens, reserved_tokens FROM token_accounts
             WHERE user_id = $1 FOR UPDATE",
        )
        .bind(begin.user_id)
        .fetch_one(&mut *transaction)
        .await
        .map_err(|_| LlmError::StoreUnavailable)?;
        let current = TokenAccount {
            balance: current.0,
            reserved: current.1,
        };
        if !current.can_reserve(begin.reserved_tokens) {
            return Err(LlmError::QuotaExceeded);
        }
        let account = sqlx::query_as::<_, (i64, i64)>(
            "UPDATE token_accounts
             SET reserved_tokens = reserved_tokens + $2, updated_at = $3
             WHERE user_id = $1
               AND balance_tokens - reserved_tokens >= $2
               AND reserved_tokens + $2 >= 0
             RETURNING balance_tokens, reserved_tokens",
        )
        .bind(begin.user_id)
        .bind(begin.reserved_tokens)
        .bind(begin.created_at)
        .fetch_optional(&mut *transaction)
        .await
        .map_err(|_| LlmError::StoreUnavailable)?
        .ok_or(LlmError::QuotaExceeded)?;
        let call_id = sqlx::query_scalar::<_, Uuid>(
            "INSERT INTO message_calls (
                request_id, user_id, api_key_id, auth_method,
                logical_model_id, logical_model, status, reserved_tokens,
                usage_source, created_at
             ) VALUES ($1, $2, $3, $4, $5, $6, 'pending', $7, 'missing', $8)
             RETURNING id",
        )
        .bind(&begin.request_id)
        .bind(begin.user_id)
        .bind(begin.api_key_id)
        .bind(begin.auth_method.as_str())
        .bind(begin.model_id)
        .bind(&begin.logical_model)
        .bind(begin.reserved_tokens)
        .bind(begin.created_at)
        .fetch_one(&mut *transaction)
        .await
        .map_err(|_| LlmError::StoreUnavailable)?;
        insert_ledger(
            &mut transaction,
            begin.user_id,
            Some(call_id),
            None,
            "reservation",
            0,
            begin.reserved_tokens,
            account.0,
            account.1,
            begin.created_at,
        )
        .await?;
        transaction
            .commit()
            .await
            .map_err(|_| LlmError::StoreUnavailable)?;
        Ok(call_id)
    }

    async fn attach_message_target(&self, target: MessageTarget) -> Result<(), LlmError> {
        let updated = sqlx::query(
            "UPDATE message_calls
             SET route_id = $2, snapshot_revision = $3, channel_id = $4,
                 channel_model_id = $5, credential_id = $6,
                 upstream_started_at = $7, status = 'unknown'
             WHERE id = $1 AND status = 'pending'",
        )
        .bind(target.call_id)
        .bind(target.route_id)
        .bind(i64::try_from(target.snapshot_revision).map_err(|_| LlmError::StoreUnavailable)?)
        .bind(target.channel_id)
        .bind(target.channel_model_id)
        .bind(target.credential_id)
        .bind(target.upstream_started_at)
        .execute(&self.pool)
        .await
        .map_err(|_| LlmError::StoreUnavailable)?
        .rows_affected();
        if updated == 1 {
            Ok(())
        } else {
            Err(LlmError::Conflict)
        }
    }

    async fn finish_message(&self, finish: FinishMessage) -> Result<(), LlmError> {
        let mut transaction = self
            .pool
            .begin()
            .await
            .map_err(|_| LlmError::StoreUnavailable)?;
        let call = sqlx::query_as::<_, (Uuid, i64, String, Option<OffsetDateTime>)>(
            "SELECT user_id, reserved_tokens, status, ended_at FROM message_calls
             WHERE id = $1 FOR UPDATE",
        )
        .bind(finish.call_id)
        .fetch_optional(&mut *transaction)
        .await
        .map_err(|_| LlmError::StoreUnavailable)?
        .ok_or(LlmError::NotFound)?;
        if !matches!(call.2.as_str(), "pending" | "unknown") {
            transaction
                .commit()
                .await
                .map_err(|_| LlmError::StoreUnavailable)?;
            return Ok(());
        }
        if call.2 == "unknown"
            && call.3.is_some()
            && finish.status == MessageTerminalStatus::Unknown
        {
            transaction
                .commit()
                .await
                .map_err(|_| LlmError::StoreUnavailable)?;
            return Ok(());
        }
        if finish.status != MessageTerminalStatus::Unknown {
            settle_and_release(&mut transaction, &finish, &call).await?;
        }
        sqlx::query(
            "UPDATE message_calls
             SET status = $2, error_code = $3,
                 input_tokens = $4, output_tokens = $5,
                 cache_creation_input_tokens = $6, cache_read_input_tokens = $7,
                 usage_source = $8, first_byte_at = $9, ended_at = $10,
                 ttft_ms = $11, duration_ms = $12
             WHERE id = $1",
        )
        .bind(finish.call_id)
        .bind(finish.status.as_str())
        .bind(finish.error_code)
        .bind(finish.usage.input)
        .bind(finish.usage.output)
        .bind(finish.usage.cache_creation_input)
        .bind(finish.usage.cache_read_input)
        .bind(usage_source(finish.usage))
        .bind(finish.first_byte_at)
        .bind(finish.ended_at)
        .bind(optional_i64(finish.ttft_ms)?)
        .bind(optional_i64(finish.duration_ms)?)
        .execute(&mut *transaction)
        .await
        .map_err(|_| LlmError::StoreUnavailable)?;
        transaction
            .commit()
            .await
            .map_err(|_| LlmError::StoreUnavailable)
    }
}

async fn settle_and_release(
    transaction: &mut super::PgTransaction,
    finish: &FinishMessage,
    call: &(Uuid, i64, String, Option<OffsetDateTime>),
) -> Result<(), LlmError> {
    let confirmed_total = match finish.usage.confirmed_total() {
        Some(total) => Some(
            total
                .checked_neg()
                .ok_or(LlmError::InvalidUpstreamResponse)?,
        ),
        None => None,
    };
    let balance_delta = confirmed_total.unwrap_or(0);
    let account = sqlx::query_as::<_, (i64, i64)>(
        "UPDATE token_accounts
         SET balance_tokens = balance_tokens + $2,
             reserved_tokens = reserved_tokens - $3,
             updated_at = $4
         WHERE user_id = $1 AND reserved_tokens >= $3
         RETURNING balance_tokens, reserved_tokens",
    )
    .bind(call.0)
    .bind(balance_delta)
    .bind(call.1)
    .bind(finish.ended_at)
    .fetch_optional(&mut **transaction)
    .await
    .map_err(|_| LlmError::StoreUnavailable)?
    .ok_or(LlmError::Conflict)?;
    let kind = if confirmed_total.is_some() {
        "settlement"
    } else {
        "release"
    };
    insert_ledger(
        transaction,
        call.0,
        Some(finish.call_id),
        None,
        kind,
        balance_delta,
        -call.1,
        account.0,
        account.1,
        finish.ended_at,
    )
    .await
}

fn usage_source(usage: TokenUsage) -> &'static str {
    match (usage.input, usage.output) {
        (None, None) => "missing",
        (Some(_), Some(_)) => "provider",
        _ => "partial",
    }
}

fn optional_i64(value: Option<u64>) -> Result<Option<i64>, LlmError> {
    value
        .map(i64::try_from)
        .transpose()
        .map_err(|_| LlmError::StoreUnavailable)
}

#[allow(clippy::too_many_arguments)]
async fn insert_ledger(
    transaction: &mut super::PgTransaction,
    user_id: Uuid,
    call_id: Option<Uuid>,
    adjustment_id: Option<Uuid>,
    kind: &str,
    balance_delta: i64,
    reserved_delta: i64,
    balance_after: i64,
    reserved_after: i64,
    created_at: OffsetDateTime,
) -> Result<(), LlmError> {
    sqlx::query(
        "INSERT INTO token_ledger (
            user_id, message_call_id, quota_adjustment_id, kind,
            balance_delta, reserved_delta, balance_after, reserved_after, created_at
         ) VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9)",
    )
    .bind(user_id)
    .bind(call_id)
    .bind(adjustment_id)
    .bind(kind)
    .bind(balance_delta)
    .bind(reserved_delta)
    .bind(balance_after)
    .bind(reserved_after)
    .bind(created_at)
    .execute(&mut **transaction)
    .await
    .map_err(|_| LlmError::StoreUnavailable)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use sqlx::{PgPool, postgres::PgPoolOptions};
    use tokio::sync::Barrier;

    use super::*;
    use crate::application::llm::{
        DataPlaneAuthMethod, GovernanceStore, MessageTerminalStatus, QuotaAdjustment,
    };

    struct TestDatabase {
        store: Arc<PostgresStore>,
        admin: PgPool,
        schema: String,
    }

    struct Fixture {
        user_id: Uuid,
        group_id: Uuid,
        model_id: Uuid,
    }

    #[derive(Debug, Eq, PartialEq, sqlx::FromRow)]
    struct LedgerEntry {
        kind: String,
        balance_delta: i64,
        reserved_delta: i64,
        balance_after: i64,
        reserved_after: i64,
    }

    impl TestDatabase {
        async fn new() -> Self {
            let url = std::env::var("TIANQU_TEST_DATABASE_URL").expect(
                "TIANQU_TEST_DATABASE_URL must point to an isolated PostgreSQL 18 database",
            );
            let admin = PgPool::connect(&url).await.expect("connect test database");
            let schema = format!("llm_messages_test_{}", Uuid::new_v4().simple());
            // Schema names are generated exclusively from UUID hex digits above.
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
            let store = Arc::new(PostgresStore::new(pool));
            store.migrate().await.expect("run all migrations");
            Self {
                store,
                admin,
                schema,
            }
        }

        async fn fixture(&self, balance: i64) -> Fixture {
            let fixture_id = Uuid::new_v4().simple().to_string();
            let user_id = sqlx::query_scalar::<_, Uuid>(
                "INSERT INTO users (
                    tenant_id, issuer, subject, display_name, source, status,
                    created_at, updated_at
                 ) SELECT id, 'test', $1, 'Test User', 'test', 'active', NOW(), NOW()
                 FROM tenants WHERE slug = 'default'
                 RETURNING id",
            )
            .bind(format!("subject-{fixture_id}"))
            .fetch_one(&self.store.pool)
            .await
            .expect("insert test user");
            sqlx::query(
                "INSERT INTO token_accounts (
                    user_id, balance_tokens, reserved_tokens, updated_at
                 ) VALUES ($1, $2, 0, NOW())",
            )
            .bind(user_id)
            .bind(balance)
            .execute(&self.store.pool)
            .await
            .expect("insert token account");
            let group_id = sqlx::query_scalar::<_, Uuid>(
                "INSERT INTO \"groups\" (tenant_id, name, created_at)
                 SELECT id, $1, NOW() FROM tenants WHERE slug = 'default'
                 RETURNING id",
            )
            .bind(format!("group-{fixture_id}"))
            .fetch_one(&self.store.pool)
            .await
            .expect("insert test group");
            sqlx::query(
                "INSERT INTO user_group_memberships (user_id, group_id, created_at)
                 VALUES ($1, $2, NOW())",
            )
            .bind(user_id)
            .bind(group_id)
            .execute(&self.store.pool)
            .await
            .expect("insert group membership");
            let model_id = sqlx::query_scalar::<_, Uuid>(
                "INSERT INTO assets (tenant_id, kind, name, created_at, updated_at)
                 SELECT id, 'model', $1, NOW(), NOW()
                 FROM tenants WHERE slug = 'default'
                 RETURNING id",
            )
            .bind(format!("model-{fixture_id}"))
            .fetch_one(&self.store.pool)
            .await
            .expect("insert model asset");
            sqlx::query(
                "INSERT INTO model_assets (
                    asset_id, text_chat, max_context_tokens, max_request_bytes
                 ) VALUES ($1, true, 32000, 1048576)",
            )
            .bind(model_id)
            .execute(&self.store.pool)
            .await
            .expect("insert model definition");
            sqlx::query(
                "INSERT INTO group_model_grants (group_id, model_asset_id, created_at)
                 VALUES ($1, $2, NOW())",
            )
            .bind(group_id)
            .bind(model_id)
            .execute(&self.store.pool)
            .await
            .expect("insert model grant");
            Fixture {
                user_id,
                group_id,
                model_id,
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

    fn begin(fixture: &Fixture, request_id: &str, reserved_tokens: i64) -> BeginMessage {
        BeginMessage {
            request_id: request_id.to_owned(),
            user_id: fixture.user_id,
            auth_method: DataPlaneAuthMethod::Oidc,
            api_key_id: None,
            model_id: fixture.model_id,
            logical_model: "test-chat".to_owned(),
            reserved_tokens,
            created_at: OffsetDateTime::now_utc(),
        }
    }

    fn finish(
        call_id: Uuid,
        status: MessageTerminalStatus,
        usage: TokenUsage,
        ended_at: OffsetDateTime,
    ) -> FinishMessage {
        FinishMessage {
            call_id,
            status,
            error_code: None,
            usage,
            first_byte_at: None,
            ended_at,
            ttft_ms: None,
            duration_ms: None,
        }
    }

    async fn account(database: &TestDatabase, user_id: Uuid) -> (i64, i64) {
        sqlx::query_as::<_, (i64, i64)>(
            "SELECT balance_tokens, reserved_tokens FROM token_accounts WHERE user_id = $1",
        )
        .bind(user_id)
        .fetch_one(&database.store.pool)
        .await
        .expect("read token account")
    }

    async fn ledger(database: &TestDatabase, call_id: Uuid) -> Vec<LedgerEntry> {
        sqlx::query_as::<_, LedgerEntry>(
            "SELECT kind, balance_delta, reserved_delta, balance_after, reserved_after
             FROM token_ledger WHERE message_call_id = $1
             ORDER BY created_at, id",
        )
        .bind(call_id)
        .fetch_all(&database.store.pool)
        .await
        .expect("read token ledger")
    }

    async fn persisted_call(
        database: &TestDatabase,
        call_id: Uuid,
    ) -> (String, Option<i64>, Option<i64>, String) {
        sqlx::query_as::<_, (String, Option<i64>, Option<i64>, String)>(
            "SELECT status, input_tokens, output_tokens, usage_source
             FROM message_calls WHERE id = $1",
        )
        .bind(call_id)
        .fetch_one(&database.store.pool)
        .await
        .expect("read message call")
    }

    #[tokio::test]
    #[ignore = "requires an isolated PostgreSQL 18 TIANQU_TEST_DATABASE_URL"]
    async fn concurrent_reservations_allow_one_winner_and_settlement_is_idempotent() {
        let database = TestDatabase::new().await;
        let fixture = database.fixture(100).await;
        let barrier = Arc::new(Barrier::new(2));
        let first = {
            let store = database.store.clone();
            let barrier = barrier.clone();
            let begin = begin(&fixture, "req-concurrent-first", 60);
            async move {
                barrier.wait().await;
                store.begin_message(begin).await
            }
        };
        let second = {
            let store = database.store.clone();
            let barrier = barrier.clone();
            let begin = begin(&fixture, "req-concurrent-second", 60);
            async move {
                barrier.wait().await;
                store.begin_message(begin).await
            }
        };
        let (first, second) = tokio::join!(first, second);
        let call_id = match (first, second) {
            (Ok(call_id), Err(LlmError::QuotaExceeded))
            | (Err(LlmError::QuotaExceeded), Ok(call_id)) => call_id,
            (first, second) => {
                panic!("expected one reservation and one quota error: {first:?}, {second:?}")
            }
        };
        assert_eq!(account(&database, fixture.user_id).await, (100, 60));

        let ended_at = OffsetDateTime::now_utc();
        let finish = || {
            finish(
                call_id,
                MessageTerminalStatus::Succeeded,
                TokenUsage {
                    input: Some(50),
                    output: Some(20),
                    ..TokenUsage::default()
                },
                ended_at,
            )
        };
        database
            .store
            .finish_message(finish())
            .await
            .expect("settle confirmed usage");
        assert_eq!(account(&database, fixture.user_id).await, (30, 0));
        database
            .store
            .finish_message(finish())
            .await
            .expect("replay identical finish");
        assert_eq!(account(&database, fixture.user_id).await, (30, 0));
        assert_eq!(
            persisted_call(&database, call_id).await,
            (
                "succeeded".to_owned(),
                Some(50),
                Some(20),
                "provider".to_owned()
            )
        );
        assert_eq!(
            ledger(&database, call_id).await,
            vec![
                LedgerEntry {
                    kind: "reservation".to_owned(),
                    balance_delta: 0,
                    reserved_delta: 60,
                    balance_after: 100,
                    reserved_after: 60,
                },
                LedgerEntry {
                    kind: "settlement".to_owned(),
                    balance_delta: -70,
                    reserved_delta: -60,
                    balance_after: 30,
                    reserved_after: 0,
                },
            ]
        );
        database.cleanup().await;
    }

    #[tokio::test]
    #[ignore = "requires an isolated PostgreSQL 18 TIANQU_TEST_DATABASE_URL"]
    async fn unknown_holds_reservation_until_final_overdraw_settlement() {
        let database = TestDatabase::new().await;
        let fixture = database.fixture(65).await;
        let call_id = database
            .store
            .begin_message(begin(&fixture, "req-overdraw", 60))
            .await
            .expect("reserve within remaining balance");
        for _ in 0..2 {
            database
                .store
                .finish_message(finish(
                    call_id,
                    MessageTerminalStatus::Unknown,
                    TokenUsage::default(),
                    OffsetDateTime::now_utc(),
                ))
                .await
                .expect("record and replay unknown without releasing the reservation");
            assert_eq!(account(&database, fixture.user_id).await, (65, 60));
        }
        assert_eq!(ledger(&database, call_id).await.len(), 1);
        database
            .store
            .finish_message(finish(
                call_id,
                MessageTerminalStatus::Succeeded,
                TokenUsage {
                    input: Some(50),
                    output: Some(20),
                    ..TokenUsage::default()
                },
                OffsetDateTime::now_utc(),
            ))
            .await
            .expect("allow final settlement to overdraw");
        assert_eq!(account(&database, fixture.user_id).await, (-5, 0));
        let next = database
            .store
            .begin_message(begin(&fixture, "req-after-overdraw", 60))
            .await;
        assert!(matches!(next, Err(LlmError::QuotaExceeded)));
        assert_eq!(account(&database, fixture.user_id).await, (-5, 0));
        database.cleanup().await;
    }

    #[tokio::test]
    #[ignore = "requires an isolated PostgreSQL 18 TIANQU_TEST_DATABASE_URL"]
    async fn missing_usage_releases_reservation_and_revoked_grant_forbids_begin() {
        let database = TestDatabase::new().await;
        let fixture = database.fixture(100).await;
        let call_id = database
            .store
            .begin_message(begin(&fixture, "req-missing-usage", 60))
            .await
            .expect("reserve tokens");
        database
            .store
            .finish_message(finish(
                call_id,
                MessageTerminalStatus::Incomplete,
                TokenUsage::default(),
                OffsetDateTime::now_utc(),
            ))
            .await
            .expect("release reservation without confirmed usage");
        assert_eq!(account(&database, fixture.user_id).await, (100, 0));
        assert_eq!(
            persisted_call(&database, call_id).await,
            ("incomplete".to_owned(), None, None, "missing".to_owned())
        );
        assert_eq!(
            ledger(&database, call_id).await,
            vec![
                LedgerEntry {
                    kind: "reservation".to_owned(),
                    balance_delta: 0,
                    reserved_delta: 60,
                    balance_after: 100,
                    reserved_after: 60,
                },
                LedgerEntry {
                    kind: "release".to_owned(),
                    balance_delta: 0,
                    reserved_delta: -60,
                    balance_after: 100,
                    reserved_after: 0,
                },
            ]
        );

        sqlx::query("DELETE FROM group_model_grants WHERE group_id = $1 AND model_asset_id = $2")
            .bind(fixture.group_id)
            .bind(fixture.model_id)
            .execute(&database.store.pool)
            .await
            .expect("revoke model grant");
        let revoked = database
            .store
            .begin_message(begin(&fixture, "req-after-revoke", 60))
            .await;
        assert!(matches!(revoked, Err(LlmError::Forbidden)));
        database.cleanup().await;
    }

    #[tokio::test]
    #[ignore = "requires an isolated PostgreSQL 18 TIANQU_TEST_DATABASE_URL"]
    async fn quota_adjustment_replay_is_idempotent_and_delta_change_conflicts() {
        let database = TestDatabase::new().await;
        let fixture = database.fixture(100).await;
        let operation_id = Uuid::new_v4();
        let created_at = OffsetDateTime::now_utc();
        let adjustment = |delta: i64, request_id: &str| QuotaAdjustment {
            actor_user_id: fixture.user_id,
            target_user_id: fixture.user_id,
            operation_id,
            delta,
            request_id: request_id.to_owned(),
            created_at,
        };
        let adjusted = database
            .store
            .adjust_quota(adjustment(25, "req-quota-adjust"))
            .await
            .expect("apply quota adjustment");
        assert_eq!((adjusted.balance, adjusted.reserved), (125, 0));
        let replayed = database
            .store
            .adjust_quota(adjustment(25, "req-quota-replay"))
            .await
            .expect("replay identical adjustment");
        assert_eq!((replayed.balance, replayed.reserved), (125, 0));
        let conflict = database
            .store
            .adjust_quota(adjustment(30, "req-quota-conflict"))
            .await;
        assert!(matches!(conflict, Err(LlmError::Conflict)));
        assert_eq!(account(&database, fixture.user_id).await, (125, 0));

        let adjustments = sqlx::query_scalar::<_, i64>(
            "SELECT count(*) FROM quota_adjustments
             WHERE user_id = $1 AND operation_id = $2",
        )
        .bind(fixture.user_id)
        .bind(operation_id)
        .fetch_one(&database.store.pool)
        .await
        .expect("count quota adjustments");
        let ledger_entries = sqlx::query_scalar::<_, i64>(
            "SELECT count(*) FROM token_ledger ledger
             JOIN quota_adjustments adjustment
               ON adjustment.id = ledger.quota_adjustment_id
             WHERE adjustment.user_id = $1 AND adjustment.operation_id = $2
               AND ledger.kind = 'adjustment'",
        )
        .bind(fixture.user_id)
        .bind(operation_id)
        .fetch_one(&database.store.pool)
        .await
        .expect("count adjustment ledger entries");
        let audits = sqlx::query_scalar::<_, i64>(
            "SELECT count(*) FROM audit_events
             WHERE event_type = 'quota.adjust' AND subject_user_id = $1",
        )
        .bind(fixture.user_id)
        .fetch_one(&database.store.pool)
        .await
        .expect("count adjustment audits");
        assert_eq!((adjustments, ledger_entries, audits), (1, 1, 1));
        database.cleanup().await;
    }
}
