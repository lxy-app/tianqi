use sqlx::{PgPool, postgres::PgPoolOptions};
use time::OffsetDateTime;
use uuid::Uuid;

use super::*;
use crate::application::llm::{
    GovernanceStore, UsageBreakdownDimension, UsageBreakdownOrder, UsageGranularity,
    UsageListFilter, UsageListQuery, UsageStatus,
};
use crate::domain::pricing::ChargeBasis;

struct TestDatabase {
    pool: PgPool,
    admin: PgPool,
    schema: String,
}

impl TestDatabase {
    async fn new() -> Self {
        let url = std::env::var("TIANQI_TEST_DATABASE_URL")
            .expect("TIANQI_TEST_DATABASE_URL must point to an isolated PostgreSQL 18 database");
        let admin = PgPool::connect(&url).await.expect("connect test database");
        let schema = format!("usage_test_{}", Uuid::new_v4().simple());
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
        crate::adapter::outbound::postgres::PostgresStore::new(pool.clone())
            .migrate()
            .await
            .expect("run migrations");
        Self {
            pool,
            admin,
            schema,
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

fn timestamp(value: &str) -> OffsetDateTime {
    OffsetDateTime::parse(value, &time::format_description::well_known::Rfc3339)
        .expect("valid timestamp")
}

async fn insert_user(pool: &PgPool, id: Uuid, subject: &str, name: &str) {
    sqlx::query(
            "INSERT INTO users (id, tenant_id, issuer, subject, email, display_name, source, status, created_at, updated_at)
             SELECT $1, id, 'test', $2, $3, $4, 'test', 'active', NOW(), NOW()
             FROM tenants WHERE slug = 'default'",
        )
        .bind(id)
        .bind(subject)
        .bind(format!("{subject}@example.test"))
        .bind(name)
        .execute(pool)
        .await
        .expect("insert usage user");
}

async fn insert_model(pool: &PgPool, id: Uuid, name: &str, display_name: &str) {
    sqlx::query(
        "INSERT INTO assets (id, tenant_id, kind, name, created_at, updated_at)
             SELECT $1, id, 'model', $2, NOW(), NOW() FROM tenants WHERE slug = 'default'",
    )
    .bind(id)
    .bind(name)
    .execute(pool)
    .await
    .expect("insert usage model");
    sqlx::query(
        "INSERT INTO model_assets (asset_id, display_name, max_context_tokens, max_request_bytes,
                pricing_currency, price_input_micros, price_output_micros,
                price_cache_creation_input_micros, price_cache_read_input_micros)
             VALUES ($1, $2, 32000, 1048576, 'CNY', 2000000, 8000000, 2500000, 200000)",
    )
    .bind(id)
    .bind(display_name)
    .execute(pool)
    .await
    .expect("insert usage model definition");
}

#[allow(clippy::too_many_arguments)]
async fn insert_call(
    pool: &PgPool,
    id: Uuid,
    user_id: Uuid,
    model_id: Uuid,
    model: &str,
    status: &str,
    currency: &str,
    created_at: &str,
    input: Option<i64>,
    output: Option<i64>,
    cache_read: Option<i64>,
    usage_source: &str,
    charged: Option<i64>,
    basis: Option<&str>,
    reserved: i64,
) {
    sqlx::query(
        "INSERT INTO message_calls (
                id, request_id, user_id, tenant_id, auth_method, logical_model_id, logical_model,
                status, max_tokens, currency, price_input_micros, price_output_micros,
                price_cache_creation_input_micros, price_cache_read_input_micros,
                reserved_micros, charged_micros, charge_basis, input_tokens, output_tokens,
                cache_creation_input_tokens, cache_read_input_tokens, usage_source,
                created_at, first_byte_at, ended_at, ttft_ms, duration_ms
             ) VALUES ($1, $2, $3, (SELECT tenant_id FROM users WHERE id = $3), 'oidc', $4, $5, $6, 1000, $7,
                2000000, 8000000, 2500000, 200000, $8, $9, $10, $11, $12,
                $13, $14, $15, $16, $17, $18, $19, $20)",
    )
    .bind(id)
    .bind(format!("request-{id}"))
    .bind(user_id)
    .bind(model_id)
    .bind(model)
    .bind(status)
    .bind(currency)
    .bind(reserved)
    .bind(charged)
    .bind(basis)
    .bind(input)
    .bind(output)
    .bind(input.map(|_| 0))
    .bind(cache_read)
    .bind(usage_source)
    .bind(timestamp(created_at))
    .bind((status == "succeeded").then(|| timestamp(created_at)))
    .bind((status == "succeeded" || status == "failed").then(|| timestamp(created_at)))
    .bind((status == "succeeded").then_some(100_i64))
    .bind((status == "succeeded").then_some(500_i64))
    .execute(pool)
    .await
    .expect("insert usage call");
}

#[tokio::test]
#[ignore = "requires an isolated PostgreSQL 18 TIANQI_TEST_DATABASE_URL"]
async fn aggregates_confirm_tokens_and_keep_currencies_and_unsettled_amounts_separate() {
    let database = TestDatabase::new().await;
    let user_one = Uuid::from_u128(0x101);
    let user_two = Uuid::from_u128(0x102);
    let model_one = Uuid::from_u128(0x201);
    let model_two = Uuid::from_u128(0x202);
    insert_user(&database.pool, user_one, "usage-one", "Usage One").await;
    insert_user(&database.pool, user_two, "usage-two", "Usage Two").await;
    insert_model(&database.pool, model_one, "model-one", "Model One").await;
    insert_model(&database.pool, model_two, "model-two", "Model Two").await;

    insert_call(
        &database.pool,
        Uuid::from_u128(1),
        user_one,
        model_one,
        "model-one",
        "succeeded",
        "CNY",
        "2026-12-01T01:00:00+08:00",
        Some(100),
        Some(20),
        Some(10),
        "provider",
        Some(1000),
        Some("usage"),
        2000,
    )
    .await;
    insert_call(
        &database.pool,
        Uuid::from_u128(2),
        user_one,
        model_one,
        "model-one",
        "succeeded",
        "CNY",
        "2026-12-01T23:30:00+08:00",
        None,
        None,
        None,
        "missing",
        Some(5000),
        Some("reservation"),
        5000,
    )
    .await;
    insert_call(
        &database.pool,
        Uuid::from_u128(3),
        user_one,
        model_one,
        "model-one",
        "unknown",
        "CNY",
        "2026-12-02T00:30:00+08:00",
        None,
        None,
        None,
        "missing",
        None,
        None,
        7000,
    )
    .await;
    insert_call(
        &database.pool,
        Uuid::from_u128(4),
        user_two,
        model_two,
        "model-two",
        "failed",
        "USD",
        "2026-12-02T12:00:00+08:00",
        None,
        None,
        None,
        "missing",
        Some(0),
        Some("none"),
        1000,
    )
    .await;
    insert_call(
        &database.pool,
        Uuid::from_u128(5),
        user_one,
        model_two,
        "model-two",
        "succeeded",
        "USD",
        "2026-12-02T15:00:00+08:00",
        Some(50),
        Some(10),
        Some(0),
        "provider",
        Some(2000),
        Some("usage"),
        2000,
    )
    .await;

    let range = UsageRange::new(
        timestamp("2026-12-01T00:00:00+08:00"),
        timestamp("2026-12-03T00:00:00+08:00"),
        UsageGranularity::Day,
    )
    .expect("range");
    let summary = usage_summary(
        &database.pool,
        &UsageSummaryQuery {
            range,
            scope: UsageScope::default(),
            include_models: true,
        },
    )
    .await
    .expect("usage summary");
    assert_eq!(summary.totals.calls.total, 5);
    assert_eq!(summary.totals.calls.succeeded, 3);
    assert_eq!(summary.totals.calls.failed, 1);
    assert_eq!(summary.totals.calls.unknown, 1);
    assert_eq!(summary.totals.calls.missing_usage, 3);
    assert_eq!(summary.totals.tokens.input, 150);
    assert_eq!(summary.totals.tokens.output, 30);
    assert_eq!(summary.totals.tokens.cache_read_input, 10);
    assert_eq!(summary.totals.tokens.total, 190);
    assert_eq!(summary.totals.tokens.calls_with_usage, 2);
    assert_eq!(summary.totals.success_rate, Some(0.75));
    assert_eq!(summary.series.len(), 2);
    assert_eq!(summary.series[0].calls, 2);
    assert_eq!(summary.series[0].tokens.total, 130);
    assert_eq!(summary.series[1].calls, 3);
    assert_eq!(summary.series[1].tokens.total, 60);

    let cny = summary
        .totals
        .amounts
        .iter()
        .find(|amount| amount.currency == Currency::Cny)
        .expect("CNY");
    assert_eq!(cny.charged_micros, 6000);
    assert_eq!(cny.charged_by_usage_micros, 1000);
    assert_eq!(cny.charged_by_reservation_micros, 5000);
    assert_eq!(cny.reserved_outstanding_micros, 7000);
    assert_eq!(cny.calls_unsettled, 1);
    let usd = summary
        .totals
        .amounts
        .iter()
        .find(|amount| amount.currency == Currency::Usd)
        .expect("USD");
    assert_eq!(usd.charged_micros, 2000);
    assert_eq!(usd.reserved_outstanding_micros, 0);
    assert_eq!(summary.series[0].amounts.len(), 2);
    assert_eq!(summary.series[0].amounts[1].charged_micros, 0);
    assert_eq!(summary.by_model.len(), 2);
    let first_model = summary
        .by_model
        .iter()
        .find(|model| model.logical_model_id == model_one)
        .expect("model one");
    assert_eq!(first_model.calls, 3);
    assert_eq!(first_model.tokens.total, 130);
    assert_eq!(first_model.cache_hit_rate, Some(10.0 / 110.0));

    let store = crate::adapter::outbound::postgres::PostgresStore::new(database.pool.clone());
    let filtered = store
        .usage(UsageListQuery {
            user_id: user_one,
            filter: UsageListFilter {
                from: Some(timestamp("2026-12-01T00:00:00+08:00")),
                to: Some(timestamp("2026-12-02T00:00:00+08:00")),
                logical_model: Some("model-one".to_owned()),
                status: Some(UsageStatus::Succeeded),
                charge_basis: Some(ChargeBasis::Reservation),
            },
            page: 1,
            page_size: 20,
        })
        .await
        .expect("filtered usage list");
    assert_eq!(filtered.total, 1);
    assert_eq!(
        filtered.items[0].request_id,
        format!("request-{}", Uuid::from_u128(2))
    );

    let users = usage_breakdown(
        &database.pool,
        &UsageBreakdownQuery {
            range,
            scope: UsageScope::default(),
            dimension: UsageBreakdownDimension::User,
            order: UsageBreakdownOrder::Tokens,
            currency: None,
            page: 1,
            page_size: 20,
        },
    )
    .await
    .expect("user breakdown");
    assert_eq!(users.total, 2);
    assert_eq!(users.items.len(), 2);
    let UsageBreakdownItem::User(first_user) = &users.items[0] else {
        panic!("user item")
    };
    assert_eq!(first_user.user_id, user_one);
    assert_eq!(first_user.tokens.total, 190);
    assert_eq!(first_user.amounts.len(), 2);

    let models = usage_breakdown(
        &database.pool,
        &UsageBreakdownQuery {
            range,
            scope: UsageScope::default(),
            dimension: UsageBreakdownDimension::Model,
            order: UsageBreakdownOrder::Charged,
            currency: Some(Currency::Cny),
            page: 1,
            page_size: 20,
        },
    )
    .await
    .expect("model breakdown");
    let UsageBreakdownItem::Model(first) = &models.items[0] else {
        panic!("model item")
    };
    assert_eq!(first.logical_model_id, model_one);

    database.cleanup().await;
}
