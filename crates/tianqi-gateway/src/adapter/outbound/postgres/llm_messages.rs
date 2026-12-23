use std::collections::BTreeSet;

use async_trait::async_trait;
use time::OffsetDateTime;
use uuid::Uuid;

use super::PostgresStore;
use crate::{
    application::llm::{
        BeginMessage, BegunMessage, FinishMessage, LlmError, MessageStore, MessageTarget,
        MessageTerminalStatus,
    },
    domain::{
        pricing::{ChargeBasis, Currency, ModelPricing},
        quota::{MoneyAccount, TokenUsage},
    },
};

#[derive(sqlx::FromRow)]
struct CallSettlementRow {
    tenant_id: Uuid,
    user_id: Uuid,
    reserved_micros: i64,
    status: String,
    ended_at: Option<OffsetDateTime>,
    currency: String,
    price_input_micros: i64,
    price_output_micros: i64,
    price_cache_creation_input_micros: i64,
    price_cache_read_input_micros: i64,
}

#[async_trait]
impl MessageStore for PostgresStore {
    async fn begin_message(&self, begin: BeginMessage) -> Result<BegunMessage, LlmError> {
        let mut transaction = self
            .pool
            .begin()
            .await
            .map_err(|_| LlmError::StoreUnavailable)?;

        // Authenticate the effective user/tenant/key inside the reservation
        // transaction and hold row-share locks until commit. This rejects a
        // tenant or user disabled after HTTP authentication and serializes
        // reservation creation with disable/revoke transactions.
        let tenant_id = if let Some(key_id) = begin.api_key_id {
            sqlx::query_scalar::<_, Uuid>(
                "SELECT u.tenant_id
                 FROM user_api_keys AS key
                 JOIN users AS u ON u.id = key.user_id
                 JOIN tenants AS tenant ON tenant.id = u.tenant_id
                 WHERE key.id = $1
                   AND key.user_id = $2
                   AND key.revoked_at IS NULL
                   AND (key.expires_at IS NULL OR key.expires_at > now())
                   AND key.route_group_id IS NOT DISTINCT FROM $3
                   AND u.status = 'active'
                   AND tenant.status = 'active'
                   AND (u.api_keys_enabled OR tenant.api_keys_enabled)
                 FOR SHARE OF u, tenant, key",
            )
            .bind(key_id)
            .bind(begin.user_id)
            .bind(begin.api_key_route_group_id)
            .fetch_optional(&mut *transaction)
            .await
            .map_err(|_| LlmError::StoreUnavailable)?
        } else {
            sqlx::query_scalar::<_, Uuid>(
                "SELECT u.tenant_id
                 FROM users AS u
                 JOIN tenants AS tenant ON tenant.id = u.tenant_id
                 WHERE u.id = $1
                   AND u.status = 'active'
                   AND tenant.status = 'active'
                 FOR SHARE OF u, tenant",
            )
            .bind(begin.user_id)
            .fetch_optional(&mut *transaction)
            .await
            .map_err(|_| LlmError::StoreUnavailable)?
        };
        let Some(tenant_id) = tenant_id else {
            transaction
                .rollback()
                .await
                .map_err(|_| LlmError::StoreUnavailable)?;
            return Err(LlmError::Unauthenticated);
        };

        let authorized_group_ids = sqlx::query_scalar::<_, Uuid>(
            "SELECT DISTINCT membership.group_id
                FROM user_group_memberships membership
                JOIN \"groups\" g
                  ON g.id = membership.group_id
                 AND g.tenant_id = $4
                JOIN group_model_grants model_grant ON model_grant.group_id = membership.group_id
                JOIN assets model_asset
                  ON model_asset.id = model_grant.model_asset_id
                 AND model_asset.tenant_id = $4
                 AND model_asset.kind = 'model'
                 AND model_asset.disabled_at IS NULL
                WHERE membership.user_id = $1
                  AND model_grant.model_asset_id = $2
                  AND ($3::uuid IS NULL OR membership.group_id = $3)
                ORDER BY membership.group_id",
        )
        .bind(begin.user_id)
        .bind(begin.model_id)
        .bind(begin.api_key_route_group_id)
        .bind(tenant_id)
        .fetch_all(&mut *transaction)
        .await
        .map_err(|_| LlmError::StoreUnavailable)?;
        if authorized_group_ids.is_empty() {
            transaction
                .rollback()
                .await
                .map_err(|_| LlmError::StoreUnavailable)?;
            return Err(LlmError::Forbidden);
        }
        let authorized_group_ids = authorized_group_ids.into_iter().collect::<BTreeSet<_>>();
        if begin.max_tokens <= 0 || begin.reserved_micros <= 0 {
            return Err(LlmError::InvalidRequest);
        }
        let currency = begin.pricing.currency.as_str();
        sqlx::query(
            "INSERT INTO money_accounts (user_id, currency, updated_at) VALUES ($1, $2, $3)
             ON CONFLICT (user_id, currency) DO NOTHING",
        )
        .bind(begin.user_id)
        .bind(currency)
        .bind(begin.created_at)
        .execute(&mut *transaction)
        .await
        .map_err(|_| LlmError::StoreUnavailable)?;
        let current = sqlx::query_as::<_, (i64, i64)>(
            "SELECT balance_micros, reserved_micros FROM money_accounts
             WHERE user_id = $1 AND currency = $2 FOR UPDATE",
        )
        .bind(begin.user_id)
        .bind(currency)
        .fetch_one(&mut *transaction)
        .await
        .map_err(|_| LlmError::StoreUnavailable)?;
        let current = MoneyAccount {
            balance: current.0,
            reserved: current.1,
        };
        if !current.can_reserve(begin.reserved_micros) {
            return Err(LlmError::QuotaExceeded);
        }
        let account = sqlx::query_as::<_, (i64, i64)>(
            "UPDATE money_accounts
             SET reserved_micros = reserved_micros + $3, updated_at = $4
             WHERE user_id = $1 AND currency = $2
               AND balance_micros - reserved_micros >= $3
               AND reserved_micros + $3 >= 0
             RETURNING balance_micros, reserved_micros",
        )
        .bind(begin.user_id)
        .bind(currency)
        .bind(begin.reserved_micros)
        .bind(begin.created_at)
        .fetch_optional(&mut *transaction)
        .await
        .map_err(|_| LlmError::StoreUnavailable)?
        .ok_or(LlmError::QuotaExceeded)?;
        let call_id = sqlx::query_scalar::<_, Uuid>(
            "INSERT INTO message_calls (
                request_id, user_id, api_key_id, auth_method,
                logical_model_id, logical_model, status, max_tokens,
                currency, price_input_micros, price_output_micros,
                price_cache_creation_input_micros, price_cache_read_input_micros,
                reserved_micros, usage_source, created_at, tenant_id
             ) VALUES (
                $1, $2, $3, $4, $5, $6, 'pending', $7,
                $8, $9, $10, $11, $12, $13, 'missing', $14, $15
             )
             RETURNING id",
        )
        .bind(&begin.request_id)
        .bind(begin.user_id)
        .bind(begin.api_key_id)
        .bind(begin.auth_method.as_str())
        .bind(begin.model_id)
        .bind(&begin.logical_model)
        .bind(begin.max_tokens)
        .bind(currency)
        .bind(begin.pricing.input)
        .bind(begin.pricing.output)
        .bind(begin.pricing.cache_creation_input)
        .bind(begin.pricing.cache_read_input)
        .bind(begin.reserved_micros)
        .bind(begin.created_at)
        .bind(tenant_id)
        .fetch_one(&mut *transaction)
        .await
        .map_err(|_| LlmError::StoreUnavailable)?;
        insert_ledger(
            &mut transaction,
            begin.user_id,
            currency,
            Some(call_id),
            None,
            "reservation",
            0,
            begin.reserved_micros,
            account.0,
            account.1,
            begin.created_at,
            tenant_id,
        )
        .await?;
        transaction
            .commit()
            .await
            .map_err(|_| LlmError::StoreUnavailable)?;
        Ok(BegunMessage {
            call_id,
            authorized_group_ids,
        })
    }

    async fn attach_message_target(&self, target: MessageTarget) -> Result<(), LlmError> {
        let updated = sqlx::query(
            "UPDATE message_calls
             SET route_id = $2, snapshot_revision = $3, channel_id = $4,
                 channel_model_id = $5, credential_id = $6,
                 upstream_started_at = $7, matched_group_id = $8,
                 route_selection = $9, route_priority = $10, status = 'unknown'
             WHERE id = $1 AND status = 'pending'",
        )
        .bind(target.call_id)
        .bind(target.route_id)
        .bind(i64::try_from(target.snapshot_revision).map_err(|_| LlmError::StoreUnavailable)?)
        .bind(target.channel_id)
        .bind(target.channel_model_id)
        .bind(target.credential_id)
        .bind(target.upstream_started_at)
        .bind(target.matched_group_id)
        .bind(target.route_selection.as_str())
        .bind(
            target
                .route_priority
                .map(|priority| i32::try_from(priority).map_err(|_| LlmError::StoreUnavailable))
                .transpose()?,
        )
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
        let call = sqlx::query_as::<_, CallSettlementRow>(
            "SELECT tenant_id, user_id, reserved_micros, status, ended_at, currency,
                    price_input_micros, price_output_micros,
                    price_cache_creation_input_micros, price_cache_read_input_micros
             FROM message_calls
             WHERE id = $1 FOR UPDATE",
        )
        .bind(finish.call_id)
        .fetch_optional(&mut *transaction)
        .await
        .map_err(|_| LlmError::StoreUnavailable)?
        .ok_or(LlmError::NotFound)?;
        if !matches!(call.status.as_str(), "pending" | "unknown") {
            transaction
                .commit()
                .await
                .map_err(|_| LlmError::StoreUnavailable)?;
            return Ok(());
        }
        if call.status == "unknown"
            && call.ended_at.is_some()
            && finish.status == MessageTerminalStatus::Unknown
        {
            transaction
                .commit()
                .await
                .map_err(|_| LlmError::StoreUnavailable)?;
            return Ok(());
        }
        let (charged_micros, charge_basis) = if finish.status != MessageTerminalStatus::Unknown {
            settle_and_release(&mut transaction, &finish, &call).await?
        } else {
            (None, None)
        };
        sqlx::query(
            "UPDATE message_calls
             SET status = $2, error_code = $3,
                 input_tokens = $4, output_tokens = $5,
                 cache_creation_input_tokens = $6, cache_read_input_tokens = $7,
                 usage_source = $8, first_byte_at = $9, ended_at = $10,
                 ttft_ms = $11, duration_ms = $12,
                 charged_micros = $13, charge_basis = $14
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
        .bind(charged_micros)
        .bind(charge_basis)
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
    call: &CallSettlementRow,
) -> Result<(Option<i64>, Option<&'static str>), LlmError> {
    let currency = Currency::from_str(&call.currency).ok_or(LlmError::StoreUnavailable)?;
    let pricing = ModelPricing {
        currency,
        input: call.price_input_micros,
        output: call.price_output_micros,
        cache_creation_input: call.price_cache_creation_input_micros,
        cache_read_input: call.price_cache_read_input_micros,
    };
    let (charge, basis) = pricing
        .settle(
            finish.usage,
            call.reserved_micros,
            finish.charge_reserved_when_usage_missing(),
        )
        .map_err(|_| LlmError::InvalidUpstreamResponse)?;
    let balance_delta = charge
        .checked_neg()
        .ok_or(LlmError::InvalidUpstreamResponse)?;
    let account = sqlx::query_as::<_, (i64, i64)>(
        "UPDATE money_accounts
         SET balance_micros = balance_micros + $3,
             reserved_micros = reserved_micros - $4,
             updated_at = $5
         WHERE user_id = $1 AND currency = $2 AND reserved_micros >= $4
         RETURNING balance_micros, reserved_micros",
    )
    .bind(call.user_id)
    .bind(currency.as_str())
    .bind(balance_delta)
    .bind(call.reserved_micros)
    .bind(finish.ended_at)
    .fetch_optional(&mut **transaction)
    .await
    .map_err(|_| LlmError::StoreUnavailable)?
    .ok_or(LlmError::Conflict)?;
    let kind = match basis {
        ChargeBasis::Usage | ChargeBasis::Reservation => "settlement",
        ChargeBasis::None => "release",
    };
    insert_ledger(
        transaction,
        call.user_id,
        currency.as_str(),
        Some(finish.call_id),
        None,
        kind,
        balance_delta,
        -call.reserved_micros,
        account.0,
        account.1,
        finish.ended_at,
        call.tenant_id,
    )
    .await?;
    Ok((Some(charge), Some(basis.as_str())))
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
    currency: &str,
    call_id: Option<Uuid>,
    adjustment_id: Option<Uuid>,
    kind: &str,
    balance_delta: i64,
    reserved_delta: i64,
    balance_after: i64,
    reserved_after: i64,
    created_at: OffsetDateTime,
    tenant_id: Uuid,
) -> Result<(), LlmError> {
    sqlx::query(
        "INSERT INTO money_ledger (
            user_id, currency, message_call_id, balance_adjustment_id, kind,
            balance_delta_micros, reserved_delta_micros,
            balance_after_micros, reserved_after_micros, created_at, tenant_id
         ) VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11)",
    )
    .bind(user_id)
    .bind(currency)
    .bind(call_id)
    .bind(adjustment_id)
    .bind(kind)
    .bind(balance_delta)
    .bind(reserved_delta)
    .bind(balance_after)
    .bind(reserved_after)
    .bind(created_at)
    .bind(tenant_id)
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
        UsageListFilter, UsageListQuery,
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
        currency: String,
        kind: String,
        balance_delta_micros: i64,
        reserved_delta_micros: i64,
        balance_after_micros: i64,
        reserved_after_micros: i64,
    }

    const USD_BALANCE: i64 = 12_345;

    fn pricing() -> ModelPricing {
        ModelPricing {
            currency: Currency::Cny,
            input: 2_000_000,
            output: 8_000_000,
            cache_creation_input: 2_500_000,
            cache_read_input: 200_000,
        }
    }

    impl TestDatabase {
        async fn new() -> Self {
            let url = std::env::var("TIANQI_TEST_DATABASE_URL").expect(
                "TIANQI_TEST_DATABASE_URL must point to an isolated PostgreSQL 18 database",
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
            for (currency, amount) in [("CNY", balance), ("USD", USD_BALANCE)] {
                sqlx::query(
                    "INSERT INTO money_accounts (
                        user_id, currency, balance_micros, reserved_micros, updated_at
                     ) VALUES ($1, $2, $3, 0, NOW())",
                )
                .bind(user_id)
                .bind(currency)
                .bind(amount)
                .execute(&self.store.pool)
                .await
                .expect("insert money account");
            }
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
                    asset_id, max_context_tokens, max_request_bytes,
                    pricing_currency, price_input_micros, price_output_micros,
                    price_cache_creation_input_micros, price_cache_read_input_micros
                 ) VALUES ($1, 32000, 1048576, 'CNY', 2000000, 8000000, 2500000, 200000)",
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

    fn begin(fixture: &Fixture, request_id: &str, reserved_micros: i64) -> BeginMessage {
        BeginMessage {
            request_id: request_id.to_owned(),
            user_id: fixture.user_id,
            auth_method: DataPlaneAuthMethod::Oidc,
            api_key_id: None,
            api_key_route_group_id: None,
            model_id: fixture.model_id,
            logical_model: "test-chat".to_owned(),
            max_tokens: 1000,
            pricing: pricing(),
            reserved_micros,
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

    async fn account(database: &TestDatabase, user_id: Uuid, currency: &str) -> (i64, i64) {
        sqlx::query_as::<_, (i64, i64)>(
            "SELECT balance_micros, reserved_micros FROM money_accounts
             WHERE user_id = $1 AND currency = $2",
        )
        .bind(user_id)
        .bind(currency)
        .fetch_one(&database.store.pool)
        .await
        .expect("read money account")
    }

    async fn ledger(database: &TestDatabase, call_id: Uuid) -> Vec<LedgerEntry> {
        sqlx::query_as::<_, LedgerEntry>(
            "SELECT currency, kind, balance_delta_micros, reserved_delta_micros,
                    balance_after_micros, reserved_after_micros
             FROM money_ledger WHERE message_call_id = $1
             ORDER BY created_at, id",
        )
        .bind(call_id)
        .fetch_all(&database.store.pool)
        .await
        .expect("read money ledger")
    }

    async fn persisted_call(
        database: &TestDatabase,
        call_id: Uuid,
    ) -> (
        String,
        Option<i64>,
        Option<i64>,
        String,
        Option<i64>,
        Option<String>,
    ) {
        sqlx::query_as::<
            _,
            (
                String,
                Option<i64>,
                Option<i64>,
                String,
                Option<i64>,
                Option<String>,
            ),
        >(
            "SELECT status, input_tokens, output_tokens, usage_source,
                    charged_micros, charge_basis
             FROM message_calls WHERE id = $1",
        )
        .bind(call_id)
        .fetch_one(&database.store.pool)
        .await
        .expect("read message call")
    }

    const USAGE: TokenUsage = TokenUsage {
        input: Some(50_000),
        output: Some(20_000),
        cache_creation_input: None,
        cache_read_input: None,
    };

    #[tokio::test]
    #[ignore = "requires an isolated PostgreSQL 18 TIANQI_TEST_DATABASE_URL"]
    async fn concurrent_reservations_allow_one_winner_and_settlement_is_idempotent() {
        let database = TestDatabase::new().await;
        let fixture = database.fixture(1_000_000).await;
        let barrier = Arc::new(Barrier::new(2));
        let first = {
            let store = database.store.clone();
            let barrier = barrier.clone();
            let begin = begin(&fixture, "req-concurrent-first", 600_000);
            async move {
                barrier.wait().await;
                store.begin_message(begin).await
            }
        };
        let second = {
            let store = database.store.clone();
            let barrier = barrier.clone();
            let begin = begin(&fixture, "req-concurrent-second", 600_000);
            async move {
                barrier.wait().await;
                store.begin_message(begin).await
            }
        };
        let (first, second) = tokio::join!(first, second);
        let call_id = match (first, second) {
            (Ok(call_id), Err(LlmError::QuotaExceeded))
            | (Err(LlmError::QuotaExceeded), Ok(call_id)) => call_id.call_id,
            (first, second) => {
                panic!("expected one reservation and one quota error: {first:?}, {second:?}")
            }
        };
        assert_eq!(
            account(&database, fixture.user_id, "CNY").await,
            (1_000_000, 600_000)
        );

        let ended_at = OffsetDateTime::now_utc();
        let finish = || finish(call_id, MessageTerminalStatus::Succeeded, USAGE, ended_at);
        database
            .store
            .finish_message(finish())
            .await
            .expect("settle confirmed usage");
        assert_eq!(
            account(&database, fixture.user_id, "CNY").await,
            (740_000, 0)
        );
        assert_eq!(
            account(&database, fixture.user_id, "USD").await,
            (USD_BALANCE, 0)
        );
        database
            .store
            .finish_message(finish())
            .await
            .expect("replay identical finish");
        assert_eq!(
            account(&database, fixture.user_id, "CNY").await,
            (740_000, 0)
        );
        assert_eq!(
            persisted_call(&database, call_id).await,
            (
                "succeeded".to_owned(),
                Some(50_000),
                Some(20_000),
                "provider".to_owned(),
                Some(260_000),
                Some("usage".to_owned())
            )
        );
        assert_eq!(
            ledger(&database, call_id).await,
            vec![
                LedgerEntry {
                    currency: "CNY".to_owned(),
                    kind: "reservation".to_owned(),
                    balance_delta_micros: 0,
                    reserved_delta_micros: 600_000,
                    balance_after_micros: 1_000_000,
                    reserved_after_micros: 600_000,
                },
                LedgerEntry {
                    currency: "CNY".to_owned(),
                    kind: "settlement".to_owned(),
                    balance_delta_micros: -260_000,
                    reserved_delta_micros: -600_000,
                    balance_after_micros: 740_000,
                    reserved_after_micros: 0,
                },
            ]
        );
        database.cleanup().await;
    }

    #[tokio::test]
    #[ignore = "requires an isolated PostgreSQL 18 TIANQI_TEST_DATABASE_URL"]
    async fn unknown_holds_reservation_until_final_overdraw_settlement() {
        let database = TestDatabase::new().await;
        let fixture = database.fixture(250_000).await;
        let call_id = database
            .store
            .begin_message(begin(&fixture, "req-overdraw", 200_000))
            .await
            .expect("reserve within remaining balance")
            .call_id;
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
            assert_eq!(
                account(&database, fixture.user_id, "CNY").await,
                (250_000, 200_000)
            );
        }
        assert_eq!(ledger(&database, call_id).await.len(), 1);
        database
            .store
            .finish_message(finish(
                call_id,
                MessageTerminalStatus::Succeeded,
                USAGE,
                OffsetDateTime::now_utc(),
            ))
            .await
            .expect("allow final settlement to overdraw");
        assert_eq!(
            account(&database, fixture.user_id, "CNY").await,
            (-10_000, 0)
        );
        let next = database
            .store
            .begin_message(begin(&fixture, "req-after-overdraw", 200_000))
            .await;
        assert!(matches!(next, Err(LlmError::QuotaExceeded)));
        assert_eq!(
            account(&database, fixture.user_id, "CNY").await,
            (-10_000, 0)
        );
        database.cleanup().await;
    }

    #[tokio::test]
    #[ignore = "requires an isolated PostgreSQL 18 TIANQI_TEST_DATABASE_URL"]
    async fn missing_usage_without_output_releases_and_revoked_grant_forbids_begin() {
        let database = TestDatabase::new().await;
        let fixture = database.fixture(1_000_000).await;
        let call_id = database
            .store
            .begin_message(begin(&fixture, "req-missing-usage", 600_000))
            .await
            .expect("reserve")
            .call_id;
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
        assert_eq!(
            account(&database, fixture.user_id, "CNY").await,
            (1_000_000, 0)
        );
        assert_eq!(
            persisted_call(&database, call_id).await,
            (
                "incomplete".to_owned(),
                None,
                None,
                "missing".to_owned(),
                Some(0),
                Some("none".to_owned())
            )
        );
        assert_eq!(
            ledger(&database, call_id).await,
            vec![
                LedgerEntry {
                    currency: "CNY".to_owned(),
                    kind: "reservation".to_owned(),
                    balance_delta_micros: 0,
                    reserved_delta_micros: 600_000,
                    balance_after_micros: 1_000_000,
                    reserved_after_micros: 600_000,
                },
                LedgerEntry {
                    currency: "CNY".to_owned(),
                    kind: "release".to_owned(),
                    balance_delta_micros: 0,
                    reserved_delta_micros: -600_000,
                    balance_after_micros: 1_000_000,
                    reserved_after_micros: 0,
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
            .begin_message(begin(&fixture, "req-after-revoke", 600_000))
            .await;
        assert!(matches!(revoked, Err(LlmError::Forbidden)));
        database.cleanup().await;
    }

    #[tokio::test]
    #[ignore = "requires an isolated PostgreSQL 18 TIANQI_TEST_DATABASE_URL"]
    async fn missing_usage_charges_the_reservation_only_after_output_or_completion() {
        let database = TestDatabase::new().await;
        for (status, delivered, expected_charge, expected_basis) in [
            (
                MessageTerminalStatus::Succeeded,
                false,
                600_000,
                "reservation",
            ),
            (
                MessageTerminalStatus::Incomplete,
                true,
                600_000,
                "reservation",
            ),
            (MessageTerminalStatus::Incomplete, false, 0, "none"),
            (MessageTerminalStatus::Failed, true, 0, "none"),
        ] {
            let fixture = database.fixture(1_000_000).await;
            let call_id = database
                .store
                .begin_message(begin(&fixture, "req-missing-usage", 600_000))
                .await
                .expect("reserve")
                .call_id;
            let mut finish = finish(
                call_id,
                status,
                TokenUsage::default(),
                OffsetDateTime::now_utc(),
            );
            finish.first_byte_at = delivered.then_some(finish.ended_at);
            database
                .store
                .finish_message(finish)
                .await
                .expect("settle missing usage");
            assert_eq!(
                account(&database, fixture.user_id, "CNY").await,
                (1_000_000 - expected_charge, 0),
                "{status:?} delivered={delivered}"
            );
            assert_eq!(
                persisted_call(&database, call_id).await,
                (
                    status.as_str().to_owned(),
                    None,
                    None,
                    "missing".to_owned(),
                    Some(expected_charge),
                    Some(expected_basis.to_owned())
                ),
                "{status:?} delivered={delivered}"
            );
        }
        database.cleanup().await;
    }

    #[tokio::test]
    #[ignore = "requires an isolated PostgreSQL 18 TIANQI_TEST_DATABASE_URL"]
    async fn api_key_route_group_limits_authorization_and_fails_closed_on_revocation() {
        let database = TestDatabase::new().await;
        let fixture = database.fixture(1_000_000).await;
        let bound_group = sqlx::query_scalar::<_, Uuid>(
            "INSERT INTO \"groups\" (tenant_id, name, created_at)
             SELECT id, 'bound-group', NOW() FROM tenants WHERE slug = 'default'
             RETURNING id",
        )
        .fetch_one(&database.store.pool)
        .await
        .expect("insert bound group");
        sqlx::query(
            "INSERT INTO user_group_memberships (user_id, group_id, created_at)
             VALUES ($1, $2, NOW())",
        )
        .bind(fixture.user_id)
        .bind(bound_group)
        .execute(&database.store.pool)
        .await
        .expect("bind second group");
        sqlx::query(
            "INSERT INTO group_model_grants (group_id, model_asset_id, created_at)
             VALUES ($1, $2, NOW())",
        )
        .bind(bound_group)
        .bind(fixture.model_id)
        .execute(&database.store.pool)
        .await
        .expect("grant bound group");
        sqlx::query("UPDATE users SET api_keys_enabled = true WHERE id = $1")
            .bind(fixture.user_id)
            .execute(&database.store.pool)
            .await
            .expect("enable user keys");
        let key_id = sqlx::query_scalar::<_, Uuid>(
            "INSERT INTO user_api_keys (
                user_id, label, prefix, token_hash, route_group_id, created_at
             ) VALUES ($1, 'bound-key', 'tq_sk_test', $2, $3, NOW())
             RETURNING id",
        )
        .bind(fixture.user_id)
        .bind([9_u8; 32].as_slice())
        .bind(bound_group)
        .fetch_one(&database.store.pool)
        .await
        .expect("insert bound key");

        let mut bound = begin(&fixture, "req-bound-group", 1000);
        bound.auth_method = DataPlaneAuthMethod::ApiKey;
        bound.api_key_id = Some(key_id);
        bound.api_key_route_group_id = Some(bound_group);
        let begun = database
            .store
            .begin_message(bound.clone())
            .await
            .expect("bound group is authorized");
        assert_eq!(begun.authorized_group_ids, BTreeSet::from([bound_group]));

        sqlx::query(
            "UPDATE message_calls
             SET matched_group_id = $1, route_selection = 'api_key_group', route_priority = 10
             WHERE id = $2",
        )
        .bind(bound_group)
        .bind(begun.call_id)
        .execute(&database.store.pool)
        .await
        .expect("attach route attribution");
        let usage = database
            .store
            .usage(UsageListQuery {
                user_id: fixture.user_id,
                filter: UsageListFilter::default(),
                page: 1,
                page_size: 20,
            })
            .await
            .expect("query route attribution");
        assert_eq!(usage.items.len(), 1);
        assert_eq!(usage.items[0].matched_group_id, Some(bound_group));
        assert_eq!(
            usage.items[0].matched_group_name.as_deref(),
            Some("bound-group")
        );
        assert_eq!(
            usage.items[0].route_selection.as_deref(),
            Some("api_key_group")
        );
        assert_eq!(usage.items[0].route_priority, Some(10));

        let mut mismatched = bound.clone();
        mismatched.request_id = "req-mismatched-group".to_owned();
        mismatched.api_key_route_group_id = Some(fixture.group_id);
        assert!(matches!(
            database.store.begin_message(mismatched).await,
            Err(LlmError::Unauthenticated)
        ));

        sqlx::query("DELETE FROM group_model_grants WHERE group_id = $1")
            .bind(bound_group)
            .execute(&database.store.pool)
            .await
            .expect("revoke bound grant");
        let mut revoked_grant = bound.clone();
        revoked_grant.request_id = "req-revoked-bound-grant".to_owned();
        assert!(matches!(
            database.store.begin_message(revoked_grant).await,
            Err(LlmError::Forbidden)
        ));

        sqlx::query(
            "INSERT INTO group_model_grants (group_id, model_asset_id, created_at)
             VALUES ($1, $2, NOW())",
        )
        .bind(bound_group)
        .bind(fixture.model_id)
        .execute(&database.store.pool)
        .await
        .expect("restore bound grant");
        sqlx::query("DELETE FROM user_group_memberships WHERE group_id = $1")
            .bind(bound_group)
            .execute(&database.store.pool)
            .await
            .expect("revoke bound membership");
        let mut revoked_membership = bound;
        revoked_membership.request_id = "req-revoked-bound-membership".to_owned();
        assert!(matches!(
            database.store.begin_message(revoked_membership).await,
            Err(LlmError::Forbidden)
        ));
        database.cleanup().await;
    }

    #[tokio::test]
    #[ignore = "requires an isolated PostgreSQL 18 TIANQI_TEST_DATABASE_URL"]
    async fn quota_adjustment_replay_is_idempotent_and_delta_change_conflicts() {
        let database = TestDatabase::new().await;
        let fixture = database.fixture(100_000).await;
        let operation_id = Uuid::new_v4();
        let created_at = OffsetDateTime::now_utc();
        let adjustment =
            |currency: Currency, delta_micros: i64, request_id: &str| QuotaAdjustment {
                actor_user_id: fixture.user_id,
                target_user_id: fixture.user_id,
                operation_id,
                currency,
                delta_micros,
                request_id: request_id.to_owned(),
                created_at,
            };
        let adjusted = database
            .store
            .adjust_quota(adjustment(Currency::Cny, 25_000, "req-quota-adjust"))
            .await
            .expect("apply quota adjustment");
        assert_eq!(adjusted.len(), 2);
        assert_eq!(adjusted[0].currency, Currency::Cny);
        assert_eq!((adjusted[0].balance, adjusted[0].reserved), (125_000, 0));
        assert_eq!(
            (adjusted[1].balance, adjusted[1].reserved),
            (USD_BALANCE, 0)
        );
        let replayed = database
            .store
            .adjust_quota(adjustment(Currency::Cny, 25_000, "req-quota-replay"))
            .await
            .expect("replay identical adjustment");
        assert_eq!((replayed[0].balance, replayed[0].reserved), (125_000, 0));
        let conflict = database
            .store
            .adjust_quota(adjustment(Currency::Cny, 30_000, "req-quota-conflict"))
            .await;
        assert!(matches!(conflict, Err(LlmError::Conflict)));
        let currency_conflict = database
            .store
            .adjust_quota(adjustment(Currency::Usd, 25_000, "req-quota-currency"))
            .await;
        assert!(matches!(currency_conflict, Err(LlmError::Conflict)));
        assert_eq!(
            account(&database, fixture.user_id, "CNY").await,
            (125_000, 0)
        );
        assert_eq!(
            account(&database, fixture.user_id, "USD").await,
            (USD_BALANCE, 0)
        );

        let adjustments = sqlx::query_scalar::<_, i64>(
            "SELECT count(*) FROM balance_adjustments
             WHERE user_id = $1 AND operation_id = $2",
        )
        .bind(fixture.user_id)
        .bind(operation_id)
        .fetch_one(&database.store.pool)
        .await
        .expect("count balance adjustments");
        let ledger_entries = sqlx::query_scalar::<_, i64>(
            "SELECT count(*) FROM money_ledger ledger
             JOIN balance_adjustments adjustment
               ON adjustment.id = ledger.balance_adjustment_id
             WHERE adjustment.user_id = $1 AND adjustment.operation_id = $2
               AND ledger.kind = 'adjustment' AND ledger.currency = 'CNY'",
        )
        .bind(fixture.user_id)
        .bind(operation_id)
        .fetch_one(&database.store.pool)
        .await
        .expect("count adjustment ledger entries");
        let audits = sqlx::query_scalar::<_, i64>(
            "SELECT count(*) FROM audit_events
             WHERE event_type = 'balance.adjust' AND subject_user_id = $1",
        )
        .bind(fixture.user_id)
        .fetch_one(&database.store.pool)
        .await
        .expect("count adjustment audits");
        assert_eq!((adjustments, ledger_entries, audits), (1, 1, 1));
        database.cleanup().await;
    }

    async fn insert_tenant_fixture(pool: &PgPool, tenant_id: Uuid, balance: i64) -> Fixture {
        let suffix = Uuid::new_v4().simple().to_string();
        let user_id = sqlx::query_scalar::<_, Uuid>(
            "INSERT INTO users (
                tenant_id, issuer, subject, display_name, source, status,
                api_keys_enabled, created_at, updated_at
             ) VALUES ($1, 'test', $2, 'Tenant User', 'test', 'active', true, NOW(), NOW())
             RETURNING id",
        )
        .bind(tenant_id)
        .bind(format!("subject-{suffix}"))
        .fetch_one(pool)
        .await
        .expect("insert tenant user");
        sqlx::query(
            "INSERT INTO money_accounts (user_id, currency, balance_micros, reserved_micros, updated_at)
             VALUES ($1, 'CNY', $2, 0, NOW())",
        )
        .bind(user_id)
        .bind(balance)
        .execute(pool)
        .await
        .expect("insert tenant money account");
        let group_id = sqlx::query_scalar::<_, Uuid>(
            "INSERT INTO \"groups\" (tenant_id, name, created_at)
             VALUES ($1, $2, NOW()) RETURNING id",
        )
        .bind(tenant_id)
        .bind(format!("group-{suffix}"))
        .fetch_one(pool)
        .await
        .expect("insert tenant group");
        sqlx::query(
            "INSERT INTO user_group_memberships (user_id, group_id, created_at)
             VALUES ($1, $2, NOW())",
        )
        .bind(user_id)
        .bind(group_id)
        .execute(pool)
        .await
        .expect("insert tenant membership");
        let model_id = sqlx::query_scalar::<_, Uuid>(
            "INSERT INTO assets (tenant_id, kind, name, created_at, updated_at)
             VALUES ($1, 'model', $2, NOW(), NOW()) RETURNING id",
        )
        .bind(tenant_id)
        .bind(format!("model-{suffix}"))
        .fetch_one(pool)
        .await
        .expect("insert tenant model");
        sqlx::query(
            "INSERT INTO model_assets (
                asset_id, max_context_tokens, max_request_bytes,
                pricing_currency, price_input_micros, price_output_micros,
                price_cache_creation_input_micros, price_cache_read_input_micros
             ) VALUES ($1, 32000, 1048576, 'CNY', 2000000, 8000000, 2500000, 200000)",
        )
        .bind(model_id)
        .execute(pool)
        .await
        .expect("insert tenant model definition");
        sqlx::query(
            "INSERT INTO group_model_grants (group_id, model_asset_id, created_at)
             VALUES ($1, $2, NOW())",
        )
        .bind(group_id)
        .bind(model_id)
        .execute(pool)
        .await
        .expect("insert tenant model grant");
        Fixture {
            user_id,
            group_id,
            model_id,
        }
    }

    async fn new_tenant(database: &TestDatabase, slug: &str) -> Uuid {
        sqlx::query_scalar::<_, Uuid>(
            "INSERT INTO tenants (slug, name, created_at)
             VALUES ($1, $1, NOW()) RETURNING id",
        )
        .bind(slug)
        .fetch_one(&database.store.pool)
        .await
        .expect("insert tenant")
    }

    #[tokio::test]
    #[ignore = "requires an isolated PostgreSQL 18 TIANQI_TEST_DATABASE_URL"]
    async fn postgres_begin_message_records_tenant_id_and_rechecks_tenant_status() {
        let database = TestDatabase::new().await;
        let pool = &database.store.pool;
        let tenant_b = new_tenant(&database, "msg-tenant-b").await;
        let fixture = insert_tenant_fixture(pool, tenant_b, 1_000_000).await;
        let key_id = sqlx::query_scalar::<_, Uuid>(
            "INSERT INTO user_api_keys (
                user_id, label, prefix, token_hash, route_group_id, created_at
             ) VALUES ($1, 'bound-key', 'tq_sk_bkey', $2, $3, NOW()) RETURNING id",
        )
        .bind(fixture.user_id)
        .bind([91_u8; 32].as_slice())
        .bind(fixture.group_id)
        .fetch_one(pool)
        .await
        .expect("insert api key");

        let mut key_begin = begin(&fixture, "req-tenant-b-key", 500_000);
        key_begin.auth_method = DataPlaneAuthMethod::ApiKey;
        key_begin.api_key_id = Some(key_id);
        key_begin.api_key_route_group_id = Some(fixture.group_id);
        let begun = database
            .store
            .begin_message(key_begin.clone())
            .await
            .expect("reserve for active tenant api key");
        assert_eq!(
            begun.authorized_group_ids,
            BTreeSet::from([fixture.group_id])
        );
        assert_eq!(
            sqlx::query_scalar::<_, Uuid>("SELECT tenant_id FROM message_calls WHERE id = $1")
                .bind(begun.call_id)
                .fetch_one(pool)
                .await
                .expect("call tenant_id"),
            tenant_b
        );
        database
            .store
            .finish_message(finish(
                begun.call_id,
                MessageTerminalStatus::Succeeded,
                USAGE,
                OffsetDateTime::now_utc(),
            ))
            .await
            .expect("settle call");
        let ledger_tenants = sqlx::query_scalar::<_, Uuid>(
            "SELECT tenant_id FROM money_ledger WHERE message_call_id = $1 ORDER BY kind",
        )
        .bind(begun.call_id)
        .fetch_all(pool)
        .await
        .expect("ledger tenant_ids");
        assert_eq!(ledger_tenants, vec![tenant_b, tenant_b]);

        sqlx::query("UPDATE tenants SET status = 'disabled', disabled_at = NOW() WHERE id = $1")
            .bind(tenant_b)
            .execute(pool)
            .await
            .expect("disable tenant");

        assert!(matches!(
            database
                .store
                .begin_message(begin(&fixture, "req-disabled-oidc", 100_000))
                .await,
            Err(LlmError::Unauthenticated)
        ));
        key_begin.request_id = "req-disabled-key".to_owned();
        assert!(matches!(
            database.store.begin_message(key_begin).await,
            Err(LlmError::Unauthenticated)
        ));
        assert_eq!(
            sqlx::query_scalar::<_, i64>("SELECT count(*) FROM message_calls WHERE user_id = $1")
                .bind(fixture.user_id)
                .fetch_one(pool)
                .await
                .expect("call count after disabled attempts"),
            1
        );
        assert_eq!(account(&database, fixture.user_id, "CNY").await.1, 0);

        sqlx::query("UPDATE tenants SET status = 'active', disabled_at = NULL WHERE id = $1")
            .bind(tenant_b)
            .execute(pool)
            .await
            .expect("re-enable tenant");
        sqlx::query("UPDATE users SET status = 'disabled' WHERE id = $1")
            .bind(fixture.user_id)
            .execute(pool)
            .await
            .expect("disable user");
        assert!(matches!(
            database
                .store
                .begin_message(begin(&fixture, "req-disabled-user", 100_000))
                .await,
            Err(LlmError::Unauthenticated)
        ));

        database.cleanup().await;
    }

    #[tokio::test]
    #[ignore = "requires an isolated PostgreSQL 18 TIANQI_TEST_DATABASE_URL"]
    async fn postgres_begin_message_enforces_same_tenant_user_group_model_and_binding() {
        let database = TestDatabase::new().await;
        let pool = &database.store.pool;
        let tenant_a = new_tenant(&database, "msg-tenant-a").await;
        let tenant_b = new_tenant(&database, "msg-tenant-b").await;
        let a = insert_tenant_fixture(pool, tenant_a, 1_000_000).await;
        let b = insert_tenant_fixture(pool, tenant_b, 1_000_000).await;

        // Cross-tenant grant on a group in A must not authorize B's model.
        sqlx::query(
            "INSERT INTO group_model_grants (group_id, model_asset_id, created_at)
             VALUES ($1, $2, NOW())",
        )
        .bind(a.group_id)
        .bind(b.model_id)
        .execute(pool)
        .await
        .expect("insert cross-tenant model grant");
        let mut cross_model = begin(&a, "req-cross-model", 100_000);
        cross_model.model_id = b.model_id;
        assert!(matches!(
            database.store.begin_message(cross_model).await,
            Err(LlmError::Forbidden)
        ));

        // Dirty cross-tenant membership into B's group cannot surface as an
        // authorized group or be selected through route_group_id for user A.
        sqlx::query(
            "INSERT INTO user_group_memberships (user_id, group_id, created_at)
             VALUES ($1, $2, NOW())",
        )
        .bind(a.user_id)
        .bind(b.group_id)
        .execute(pool)
        .await
        .expect("insert cross-tenant membership");
        sqlx::query(
            "INSERT INTO group_model_grants (group_id, model_asset_id, created_at)
             VALUES ($1, $2, NOW())",
        )
        .bind(b.group_id)
        .bind(a.model_id)
        .execute(pool)
        .await
        .expect("grant model a to foreign group");

        let unbound = database
            .store
            .begin_message(begin(&a, "req-unbound-clean-groups", 100_000))
            .await
            .expect("unbound authorization uses only same-tenant groups");
        assert_eq!(unbound.authorized_group_ids, BTreeSet::from([a.group_id]));

        let mut foreign_binding = begin(&a, "req-foreign-binding", 100_000);
        foreign_binding.api_key_route_group_id = Some(b.group_id);
        assert!(matches!(
            database.store.begin_message(foreign_binding).await,
            Err(LlmError::Forbidden)
        ));
        assert_eq!(account(&database, a.user_id, "CNY").await.1, 100_000);

        database.cleanup().await;
    }
}
