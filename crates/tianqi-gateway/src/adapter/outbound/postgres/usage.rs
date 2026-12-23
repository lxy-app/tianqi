//! Usage analytics queries: totals, UTC+8 buckets, per-model and per-user
//! breakdowns over `message_calls`.
//!
//! Bucket indexes are computed from the validated range instead of database
//! time-zone functions, so the UTC+8 natural-day contract lives in one place
//! (`application::llm::usage`) and does not depend on the server's tzdata.

use std::collections::BTreeMap;

use sqlx::{FromRow, PgPool, Postgres, QueryBuilder};
use time::OffsetDateTime;
use uuid::Uuid;

use crate::{
    application::llm::{
        LlmError, UsageAmounts, UsageBreakdownDimension, UsageBreakdownItem, UsageBreakdownOrder,
        UsageBreakdownPage, UsageBreakdownQuery, UsageBucket, UsageCallCounts, UsageModelUsage,
        UsagePerformance, UsageRange, UsageScope, UsageSummary, UsageSummaryQuery,
        UsageTokenTotals, UsageTotals, UsageUserUsage, cache_hit_rate, success_rate,
    },
    domain::pricing::Currency,
};

type UsageResult<T> = Result<T, LlmError>;

const CALLS_TABLE: &str = "message_calls.";

#[derive(FromRow)]
struct UsageMetricsRow {
    calls_total: i64,
    calls_succeeded: i64,
    calls_failed: i64,
    calls_incomplete: i64,
    calls_unknown: i64,
    calls_pending: i64,
    calls_missing_usage: i64,
    calls_partial_usage: i64,
    calls_with_usage: i64,
    tokens_input: i64,
    tokens_output: i64,
    tokens_cache_creation_input: i64,
    tokens_cache_read_input: i64,
    tokens_total: i64,
}

impl UsageMetricsRow {
    fn call_counts(&self) -> UsageCallCounts {
        UsageCallCounts {
            total: self.calls_total,
            succeeded: self.calls_succeeded,
            failed: self.calls_failed,
            incomplete: self.calls_incomplete,
            unknown: self.calls_unknown,
            pending: self.calls_pending,
            missing_usage: self.calls_missing_usage,
            partial_usage: self.calls_partial_usage,
        }
    }

    fn token_totals(&self) -> UsageTokenTotals {
        UsageTokenTotals {
            input: self.tokens_input,
            output: self.tokens_output,
            cache_creation_input: self.tokens_cache_creation_input,
            cache_read_input: self.tokens_cache_read_input,
            total: self.tokens_total,
            calls_with_usage: self.calls_with_usage,
        }
    }
}

#[derive(FromRow)]
struct UsageAmountMetricsRow {
    charged_micros: i64,
    charged_by_usage_micros: i64,
    charged_by_reservation_micros: i64,
    reserved_outstanding_micros: i64,
    calls_charged_none: i64,
    calls_unsettled: i64,
}

impl UsageAmountMetricsRow {
    fn amounts(&self, currency: Currency) -> UsageAmounts {
        UsageAmounts {
            currency,
            charged_micros: self.charged_micros,
            charged_by_usage_micros: self.charged_by_usage_micros,
            charged_by_reservation_micros: self.charged_by_reservation_micros,
            reserved_outstanding_micros: self.reserved_outstanding_micros,
            calls_charged_none: self.calls_charged_none,
            calls_unsettled: self.calls_unsettled,
        }
    }
}

#[derive(FromRow)]
struct UsagePerformanceRow {
    ttft_p50_ms: Option<f64>,
    ttft_p95_ms: Option<f64>,
    duration_p50_ms: Option<f64>,
    duration_p95_ms: Option<f64>,
}

impl UsagePerformanceRow {
    fn performance(&self) -> UsagePerformance {
        UsagePerformance {
            ttft_p50_ms: self.ttft_p50_ms,
            ttft_p95_ms: self.ttft_p95_ms,
            duration_p50_ms: self.duration_p50_ms,
            duration_p95_ms: self.duration_p95_ms,
        }
    }
}

#[derive(FromRow)]
struct UsageBucketRow {
    is_total: bool,
    bucket_index: Option<i64>,
    #[sqlx(flatten)]
    metrics: UsageMetricsRow,
    cache_hit_numerator: i64,
    cache_hit_denominator: i64,
    #[sqlx(flatten)]
    performance: UsagePerformanceRow,
}

#[derive(FromRow)]
struct UsageBucketAmountRow {
    is_total: bool,
    bucket_index: Option<i64>,
    currency: String,
    #[sqlx(flatten)]
    amounts: UsageAmountMetricsRow,
}

#[derive(FromRow)]
struct UsageModelRow {
    logical_model_id: Uuid,
    logical_model: String,
    model_name: Option<String>,
    model_display_name: Option<String>,
    #[sqlx(flatten)]
    metrics: UsageMetricsRow,
    cache_hit_numerator: i64,
    cache_hit_denominator: i64,
    #[sqlx(flatten)]
    performance: UsagePerformanceRow,
}

#[derive(FromRow)]
struct UsageModelAmountRow {
    logical_model_id: Uuid,
    currency: String,
    #[sqlx(flatten)]
    amounts: UsageAmountMetricsRow,
}

#[derive(FromRow)]
struct UsageUserRow {
    user_id: Uuid,
    display_name: String,
    email: Option<String>,
    status: String,
    #[sqlx(flatten)]
    metrics: UsageMetricsRow,
}

#[derive(FromRow)]
struct UsageUserAmountRow {
    user_id: Uuid,
    currency: String,
    #[sqlx(flatten)]
    amounts: UsageAmountMetricsRow,
}

fn metric_columns(prefix: &str) -> String {
    format!(
        "COUNT(*)::bigint AS calls_total, \
         (COUNT(*) FILTER (WHERE {p}status = 'succeeded'))::bigint AS calls_succeeded, \
         (COUNT(*) FILTER (WHERE {p}status = 'failed'))::bigint AS calls_failed, \
         (COUNT(*) FILTER (WHERE {p}status = 'incomplete'))::bigint AS calls_incomplete, \
         (COUNT(*) FILTER (WHERE {p}status = 'unknown'))::bigint AS calls_unknown, \
         (COUNT(*) FILTER (WHERE {p}status = 'pending'))::bigint AS calls_pending, \
         (COUNT(*) FILTER (WHERE {p}usage_source = 'missing'))::bigint AS calls_missing_usage, \
         (COUNT(*) FILTER (WHERE {p}usage_source = 'partial'))::bigint AS calls_partial_usage, \
         (COUNT(*) FILTER (WHERE {p}usage_source <> 'missing'))::bigint AS calls_with_usage, \
         COALESCE(SUM({p}input_tokens), 0)::bigint AS tokens_input, \
         COALESCE(SUM({p}output_tokens), 0)::bigint AS tokens_output, \
         COALESCE(SUM({p}cache_creation_input_tokens), 0)::bigint AS tokens_cache_creation_input, \
         COALESCE(SUM({p}cache_read_input_tokens), 0)::bigint AS tokens_cache_read_input, \
         (COALESCE(SUM({p}input_tokens), 0) + COALESCE(SUM({p}output_tokens), 0) \
           + COALESCE(SUM({p}cache_creation_input_tokens), 0) \
           + COALESCE(SUM({p}cache_read_input_tokens), 0))::bigint AS tokens_total",
        p = prefix
    )
}

fn cache_hit_columns(prefix: &str) -> String {
    let confirmed = format!(
        "{p}input_tokens IS NOT NULL AND {p}cache_creation_input_tokens IS NOT NULL \
         AND {p}cache_read_input_tokens IS NOT NULL",
        p = prefix
    );
    format!(
        "COALESCE(SUM({p}cache_read_input_tokens) FILTER (WHERE {confirmed}), 0)::bigint \
           AS cache_hit_numerator, \
         COALESCE(SUM({p}input_tokens + {p}cache_creation_input_tokens \
           + {p}cache_read_input_tokens) FILTER (WHERE {confirmed}), 0)::bigint \
           AS cache_hit_denominator",
        p = prefix,
        confirmed = confirmed
    )
}

fn performance_columns(prefix: &str) -> String {
    format!(
        "percentile_cont(0.5) WITHIN GROUP (ORDER BY {p}ttft_ms) \
           FILTER (WHERE {p}status = 'succeeded' AND {p}ttft_ms IS NOT NULL) AS ttft_p50_ms, \
         percentile_cont(0.95) WITHIN GROUP (ORDER BY {p}ttft_ms) \
           FILTER (WHERE {p}status = 'succeeded' AND {p}ttft_ms IS NOT NULL) AS ttft_p95_ms, \
         percentile_cont(0.5) WITHIN GROUP (ORDER BY {p}duration_ms) \
           FILTER (WHERE {p}status = 'succeeded' AND {p}duration_ms IS NOT NULL) \
           AS duration_p50_ms, \
         percentile_cont(0.95) WITHIN GROUP (ORDER BY {p}duration_ms) \
           FILTER (WHERE {p}status = 'succeeded' AND {p}duration_ms IS NOT NULL) \
           AS duration_p95_ms",
        p = prefix
    )
}

fn amount_columns(prefix: &str) -> String {
    format!(
        "COALESCE(SUM({p}charged_micros), 0)::bigint AS charged_micros, \
         COALESCE(SUM({p}charged_micros) FILTER (WHERE {p}charge_basis = 'usage'), 0)::bigint \
           AS charged_by_usage_micros, \
         COALESCE(SUM({p}charged_micros) FILTER (WHERE {p}charge_basis = 'reservation'), 0)::bigint \
           AS charged_by_reservation_micros, \
         COALESCE(SUM({p}reserved_micros) FILTER (WHERE {p}status IN ('pending', 'unknown')), \
           0)::bigint AS reserved_outstanding_micros, \
         (COUNT(*) FILTER (WHERE {p}charge_basis = 'none'))::bigint AS calls_charged_none, \
         (COUNT(*) FILTER (WHERE {p}charged_micros IS NULL))::bigint AS calls_unsettled",
        p = prefix
    )
}

fn push_scope_where(builder: &mut QueryBuilder<Postgres>, range: UsageRange, scope: UsageScope) {
    builder.push(" WHERE message_calls.created_at >= ");
    builder.push_bind(range.from());
    builder.push(" AND message_calls.created_at < ");
    builder.push_bind(range.to());
    if let Some(user_id) = scope.user_id {
        builder.push(" AND message_calls.user_id = ");
        builder.push_bind(user_id);
    }
    if let Some(logical_model_id) = scope.logical_model_id {
        builder.push(" AND message_calls.logical_model_id = ");
        builder.push_bind(logical_model_id);
    }
    if let Some(tenant_id) = scope.tenant_id {
        builder.push(" AND message_calls.tenant_id = ");
        builder.push_bind(tenant_id);
    }
}

/// `created_at` is stored in UTC; the shifted epoch keeps UTC+8 day and hour
/// boundaries without relying on database time-zone tables.
fn push_bucket_index(builder: &mut QueryBuilder<Postgres>, range: UsageRange) {
    builder.push("((FLOOR(EXTRACT(EPOCH FROM message_calls.created_at))::bigint - ");
    builder.push_bind(range.from().unix_timestamp());
    builder.push(") / ");
    builder.push_bind(range.step_seconds());
    builder.push(") AS bucket_index");
}

fn push_breakdown_order(
    builder: &mut QueryBuilder<Postgres>,
    order: UsageBreakdownOrder,
    currency: Option<Currency>,
    tie_breaker: &str,
) -> UsageResult<()> {
    match order {
        UsageBreakdownOrder::Tokens => {
            builder.push("tokens_total DESC");
        }
        UsageBreakdownOrder::Calls => {
            builder.push("calls_total DESC");
        }
        UsageBreakdownOrder::Charged => {
            let currency = currency.ok_or(LlmError::InvalidRequest)?;
            builder.push("COALESCE(SUM(message_calls.charged_micros) FILTER (WHERE message_calls.currency = ");
            builder.push_bind(currency.as_str());
            builder.push("), 0) DESC");
        }
    }
    builder.push(", ");
    builder.push(tie_breaker);
    Ok(())
}

fn push_page(builder: &mut QueryBuilder<Postgres>, page: (i64, i64)) {
    builder.push(" LIMIT ");
    builder.push_bind(page.0);
    builder.push(" OFFSET ");
    builder.push_bind(page.1);
}

fn limit_offset(page: u64, page_size: u64) -> UsageResult<(i64, i64)> {
    let limit = i64::try_from(page_size).map_err(|_| LlmError::StoreUnavailable)?;
    let offset = page
        .checked_sub(1)
        .and_then(|page| page.checked_mul(page_size))
        .and_then(|offset| i64::try_from(offset).ok())
        .ok_or(LlmError::StoreUnavailable)?;
    Ok((limit, offset))
}

fn parse_currency(value: &str) -> UsageResult<Currency> {
    Currency::from_str(value).ok_or(LlmError::StoreUnavailable)
}

async fn load_bucket_rows(
    pool: &PgPool,
    range: UsageRange,
    scope: UsageScope,
) -> UsageResult<Vec<UsageBucketRow>> {
    let mut builder = QueryBuilder::<Postgres>::new(
        "WITH scoped AS (SELECT status, usage_source, input_tokens, output_tokens, cache_creation_input_tokens, cache_read_input_tokens, ttft_ms, duration_ms, ",
    );
    push_bucket_index(&mut builder, range);
    builder.push(" FROM message_calls");
    push_scope_where(&mut builder, range, scope);
    builder.push(") SELECT GROUPING(bucket_index) = 1 AS is_total, bucket_index, ");
    builder.push(metric_columns(""));
    builder.push(", ");
    builder.push(cache_hit_columns(""));
    builder.push(", ");
    builder.push(performance_columns(""));
    builder.push(" FROM scoped GROUP BY GROUPING SETS ((bucket_index), ())");
    builder
        .build_query_as::<UsageBucketRow>()
        .fetch_all(pool)
        .await
        .map_err(|_| LlmError::StoreUnavailable)
}

async fn load_bucket_amounts(
    pool: &PgPool,
    range: UsageRange,
    scope: UsageScope,
) -> UsageResult<Vec<UsageBucketAmountRow>> {
    let mut builder = QueryBuilder::<Postgres>::new(
        "WITH scoped AS (SELECT currency, charged_micros, charge_basis, status, reserved_micros, ",
    );
    push_bucket_index(&mut builder, range);
    builder.push(" FROM message_calls");
    push_scope_where(&mut builder, range, scope);
    builder.push(") SELECT GROUPING(bucket_index) = 1 AS is_total, bucket_index, currency, ");
    builder.push(amount_columns(""));
    builder.push(
        " FROM scoped GROUP BY GROUPING SETS ((bucket_index, currency), (currency)) \
          ORDER BY currency, is_total DESC, bucket_index",
    );
    builder
        .build_query_as::<UsageBucketAmountRow>()
        .fetch_all(pool)
        .await
        .map_err(|_| LlmError::StoreUnavailable)
}

async fn load_model_rows(
    pool: &PgPool,
    range: UsageRange,
    scope: UsageScope,
    order: UsageBreakdownOrder,
    currency: Option<Currency>,
    page: Option<(i64, i64)>,
) -> UsageResult<Vec<UsageModelRow>> {
    let mut builder = QueryBuilder::<Postgres>::new(
        "SELECT message_calls.logical_model_id, \
         (ARRAY_AGG(message_calls.logical_model ORDER BY message_calls.created_at DESC))[1] \
           AS logical_model, \
         assets.name AS model_name, model_assets.display_name AS model_display_name, ",
    );
    builder.push(metric_columns(CALLS_TABLE));
    builder.push(", ");
    builder.push(cache_hit_columns(CALLS_TABLE));
    builder.push(", ");
    builder.push(performance_columns(CALLS_TABLE));
    builder.push(
        " FROM message_calls \
          LEFT JOIN assets ON assets.id = message_calls.logical_model_id \
          LEFT JOIN model_assets ON model_assets.asset_id = message_calls.logical_model_id",
    );
    push_scope_where(&mut builder, range, scope);
    builder.push(
        " GROUP BY message_calls.logical_model_id, assets.name, model_assets.display_name ORDER BY ",
    );
    push_breakdown_order(
        &mut builder,
        order,
        currency,
        "message_calls.logical_model_id",
    )?;
    if let Some(page) = page {
        push_page(&mut builder, page);
    }
    builder
        .build_query_as::<UsageModelRow>()
        .fetch_all(pool)
        .await
        .map_err(|_| LlmError::StoreUnavailable)
}

async fn load_model_amounts(
    pool: &PgPool,
    range: UsageRange,
    scope: UsageScope,
    model_ids: &[Uuid],
) -> UsageResult<Vec<UsageModelAmountRow>> {
    if model_ids.is_empty() {
        return Ok(Vec::new());
    }
    let mut builder =
        QueryBuilder::<Postgres>::new("SELECT message_calls.logical_model_id, currency, ");
    builder.push(amount_columns(CALLS_TABLE));
    builder.push(" FROM message_calls");
    push_scope_where(&mut builder, range, scope);
    builder.push(" AND message_calls.logical_model_id = ANY(");
    builder.push_bind(model_ids.to_vec());
    builder.push(") GROUP BY message_calls.logical_model_id, currency ORDER BY message_calls.logical_model_id, currency");
    builder
        .build_query_as::<UsageModelAmountRow>()
        .fetch_all(pool)
        .await
        .map_err(|_| LlmError::StoreUnavailable)
}

async fn load_user_rows(
    pool: &PgPool,
    range: UsageRange,
    scope: UsageScope,
    order: UsageBreakdownOrder,
    currency: Option<Currency>,
    page: (i64, i64),
) -> UsageResult<Vec<UsageUserRow>> {
    let mut builder = QueryBuilder::<Postgres>::new(
        "SELECT users.id AS user_id, users.display_name, users.email, users.status, ",
    );
    builder.push(metric_columns(CALLS_TABLE));
    builder.push(" FROM message_calls JOIN users ON users.id = message_calls.user_id");
    push_scope_where(&mut builder, range, scope);
    builder.push(" GROUP BY users.id, users.display_name, users.email, users.status ORDER BY ");
    push_breakdown_order(&mut builder, order, currency, "users.id")?;
    push_page(&mut builder, page);
    builder
        .build_query_as::<UsageUserRow>()
        .fetch_all(pool)
        .await
        .map_err(|_| LlmError::StoreUnavailable)
}

async fn load_user_amounts(
    pool: &PgPool,
    range: UsageRange,
    scope: UsageScope,
    user_ids: &[Uuid],
) -> UsageResult<Vec<UsageUserAmountRow>> {
    if user_ids.is_empty() {
        return Ok(Vec::new());
    }
    let mut builder = QueryBuilder::<Postgres>::new("SELECT message_calls.user_id, currency, ");
    builder.push(amount_columns(CALLS_TABLE));
    builder.push(" FROM message_calls");
    push_scope_where(&mut builder, range, scope);
    builder.push(" AND message_calls.user_id = ANY(");
    builder.push_bind(user_ids.to_vec());
    builder.push(
        ") GROUP BY message_calls.user_id, currency ORDER BY message_calls.user_id, currency",
    );
    builder
        .build_query_as::<UsageUserAmountRow>()
        .fetch_all(pool)
        .await
        .map_err(|_| LlmError::StoreUnavailable)
}

async fn count_dimension(
    pool: &PgPool,
    range: UsageRange,
    scope: UsageScope,
    dimension: UsageBreakdownDimension,
) -> UsageResult<u64> {
    let column = match dimension {
        UsageBreakdownDimension::User => "user_id",
        UsageBreakdownDimension::Model => "logical_model_id",
    };
    let mut builder = QueryBuilder::<Postgres>::new(format!(
        "SELECT COUNT(DISTINCT message_calls.{column})::bigint FROM message_calls"
    ));
    push_scope_where(&mut builder, range, scope);
    let total = builder
        .build_query_scalar::<i64>()
        .fetch_one(pool)
        .await
        .map_err(|_| LlmError::StoreUnavailable)?;
    u64::try_from(total).map_err(|_| LlmError::StoreUnavailable)
}

fn amounts_by_currency<'rows, Row, Key>(
    rows: &'rows [Row],
    key: impl Fn(&'rows Row) -> Key,
    currency: impl Fn(&'rows Row) -> &'rows str,
    amounts: impl Fn(&'rows Row) -> &'rows UsageAmountMetricsRow,
) -> UsageResult<BTreeMap<Key, Vec<UsageAmounts>>>
where
    Key: Copy + Ord,
{
    let mut grouped: BTreeMap<Key, BTreeMap<Currency, UsageAmounts>> = BTreeMap::new();
    for row in rows {
        let currency = parse_currency(currency(row))?;
        if grouped
            .entry(key(row))
            .or_default()
            .insert(currency, amounts(row).amounts(currency))
            .is_some()
        {
            return Err(LlmError::StoreUnavailable);
        }
    }
    Ok(grouped
        .into_iter()
        .map(|(key, currencies)| (key, currencies.into_values().collect()))
        .collect())
}

fn assemble_model(
    row: UsageModelRow,
    amounts: &BTreeMap<Uuid, Vec<UsageAmounts>>,
) -> UsageModelUsage {
    let calls = row.metrics.call_counts();
    UsageModelUsage {
        logical_model_id: row.logical_model_id,
        logical_model: row.logical_model,
        model_name: row.model_name,
        model_display_name: row.model_display_name,
        calls: calls.total,
        tokens: row.metrics.token_totals(),
        amounts: amounts
            .get(&row.logical_model_id)
            .cloned()
            .unwrap_or_default(),
        performance: row.performance.performance(),
        cache_hit_rate: cache_hit_rate(row.cache_hit_numerator, row.cache_hit_denominator),
    }
}

/// Builds the summary from bucket rows. Every bucket of the range is present,
/// zero-filled when it has no calls, and every bucket reports the same
/// currencies as the totals.
fn assemble_summary(
    range: UsageRange,
    bucket_rows: Vec<UsageBucketRow>,
    amount_rows: Vec<UsageBucketAmountRow>,
) -> UsageResult<UsageSummary> {
    let bucket_count = range.bucket_count();
    let mut totals_row: Option<UsageBucketRow> = None;
    let mut buckets: BTreeMap<i64, UsageBucketRow> = BTreeMap::new();
    for row in bucket_rows {
        if row.is_total {
            if totals_row.replace(row).is_some() {
                return Err(LlmError::StoreUnavailable);
            }
            continue;
        }
        let index = row.bucket_index.ok_or(LlmError::StoreUnavailable)?;
        if index < 0 || index >= bucket_count || buckets.insert(index, row).is_some() {
            return Err(LlmError::StoreUnavailable);
        }
    }
    let totals_row = totals_row.ok_or(LlmError::StoreUnavailable)?;

    let mut total_amounts: BTreeMap<Currency, UsageAmounts> = BTreeMap::new();
    let mut bucket_amounts: BTreeMap<i64, BTreeMap<Currency, UsageAmounts>> = BTreeMap::new();
    for row in amount_rows {
        let currency = parse_currency(&row.currency)?;
        let amounts = row.amounts.amounts(currency);
        if row.is_total {
            if total_amounts.insert(currency, amounts).is_some() {
                return Err(LlmError::StoreUnavailable);
            }
            continue;
        }
        let index = row.bucket_index.ok_or(LlmError::StoreUnavailable)?;
        if index < 0 || index >= bucket_count {
            return Err(LlmError::StoreUnavailable);
        }
        if bucket_amounts
            .entry(index)
            .or_default()
            .insert(currency, amounts)
            .is_some()
        {
            return Err(LlmError::StoreUnavailable);
        }
    }
    let currencies: Vec<Currency> = total_amounts.keys().copied().collect();

    let calls = totals_row.metrics.call_counts();
    let totals = UsageTotals {
        success_rate: success_rate(&calls),
        cache_hit_rate: cache_hit_rate(
            totals_row.cache_hit_numerator,
            totals_row.cache_hit_denominator,
        ),
        calls,
        tokens: totals_row.metrics.token_totals(),
        amounts: total_amounts.into_values().collect(),
        performance: totals_row.performance.performance(),
    };

    let mut series = Vec::with_capacity(bucket_count.max(0) as usize);
    for index in 0..bucket_count {
        let row = buckets.remove(&index);
        let tokens = row
            .as_ref()
            .map(|row| row.metrics.token_totals())
            .unwrap_or_default();
        let amounts = currencies
            .iter()
            .map(|currency| {
                bucket_amounts
                    .get(&index)
                    .and_then(|amounts| amounts.get(currency))
                    .copied()
                    .unwrap_or_else(|| UsageAmounts::zero(*currency))
            })
            .collect();
        series.push(UsageBucket {
            bucket_start: range.bucket_start(index),
            calls: row.map_or(0, |row| row.metrics.calls_total),
            tokens,
            amounts,
        });
    }

    Ok(UsageSummary {
        range,
        generated_at: OffsetDateTime::now_utc(),
        totals,
        series,
        by_model: Vec::new(),
    })
}

pub(super) async fn usage_summary(
    pool: &PgPool,
    query: &UsageSummaryQuery,
) -> UsageResult<UsageSummary> {
    let (bucket_rows, amount_rows) = tokio::try_join!(
        load_bucket_rows(pool, query.range, query.scope),
        load_bucket_amounts(pool, query.range, query.scope),
    )?;
    let mut summary = assemble_summary(query.range, bucket_rows, amount_rows)?;
    if query.include_models {
        let model_rows = load_model_rows(
            pool,
            query.range,
            query.scope,
            UsageBreakdownOrder::Tokens,
            None,
            None,
        )
        .await?;
        let model_ids: Vec<Uuid> = model_rows.iter().map(|row| row.logical_model_id).collect();
        let amount_rows = load_model_amounts(pool, query.range, query.scope, &model_ids).await?;
        let amounts = amounts_by_currency(
            &amount_rows,
            |row| row.logical_model_id,
            |row| row.currency.as_str(),
            |row| &row.amounts,
        )?;
        summary.by_model = model_rows
            .into_iter()
            .map(|row| assemble_model(row, &amounts))
            .collect();
    }
    Ok(summary)
}

pub(super) async fn usage_breakdown(
    pool: &PgPool,
    query: &UsageBreakdownQuery,
) -> UsageResult<UsageBreakdownPage> {
    let page = limit_offset(query.page, query.page_size)?;
    // Both scope filters narrow the calls being ranked. This also makes an
    // explicitly selected user/model drill-down return just that dimension
    // member instead of silently ignoring the caller's filter.
    let scope = query.scope;
    let total = count_dimension(pool, query.range, scope, query.dimension).await?;
    let items = match query.dimension {
        UsageBreakdownDimension::User => {
            let rows =
                load_user_rows(pool, query.range, scope, query.order, query.currency, page).await?;
            let user_ids: Vec<Uuid> = rows.iter().map(|row| row.user_id).collect();
            let amount_rows = load_user_amounts(pool, query.range, scope, &user_ids).await?;
            let amounts = amounts_by_currency(
                &amount_rows,
                |row| row.user_id,
                |row| row.currency.as_str(),
                |row| &row.amounts,
            )?;
            rows.into_iter()
                .map(|row| {
                    let calls = row.metrics.call_counts();
                    UsageBreakdownItem::User(UsageUserUsage {
                        user_id: row.user_id,
                        display_name: row.display_name,
                        email: row.email,
                        status: row.status,
                        success_rate: success_rate(&calls),
                        calls,
                        tokens: row.metrics.token_totals(),
                        amounts: amounts.get(&row.user_id).cloned().unwrap_or_default(),
                    })
                })
                .collect()
        }
        UsageBreakdownDimension::Model => {
            let rows = load_model_rows(
                pool,
                query.range,
                scope,
                query.order,
                query.currency,
                Some(page),
            )
            .await?;
            let model_ids: Vec<Uuid> = rows.iter().map(|row| row.logical_model_id).collect();
            let amount_rows = load_model_amounts(pool, query.range, scope, &model_ids).await?;
            let amounts = amounts_by_currency(
                &amount_rows,
                |row| row.logical_model_id,
                |row| row.currency.as_str(),
                |row| &row.amounts,
            )?;
            rows.into_iter()
                .map(|row| UsageBreakdownItem::Model(assemble_model(row, &amounts)))
                .collect()
        }
    };
    Ok(UsageBreakdownPage {
        dimension: query.dimension,
        items,
        page: query.page,
        page_size: query.page_size,
        total,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::application::llm::UsageGranularity;

    fn timestamp(value: &str) -> OffsetDateTime {
        OffsetDateTime::parse(value, &time::format_description::well_known::Rfc3339)
            .expect("valid test timestamp")
    }

    fn range() -> UsageRange {
        UsageRange::new(
            timestamp("2026-12-01T00:00:00+08:00"),
            timestamp("2026-12-04T00:00:00+08:00"),
            UsageGranularity::Day,
        )
        .expect("aligned range")
    }

    fn metrics(calls: i64, tokens: i64) -> UsageMetricsRow {
        UsageMetricsRow {
            calls_total: calls,
            calls_succeeded: calls,
            calls_failed: 0,
            calls_incomplete: 0,
            calls_unknown: 0,
            calls_pending: 0,
            calls_missing_usage: 0,
            calls_partial_usage: 0,
            calls_with_usage: calls,
            tokens_input: tokens,
            tokens_output: 0,
            tokens_cache_creation_input: 0,
            tokens_cache_read_input: 0,
            tokens_total: tokens,
        }
    }

    fn bucket_row(is_total: bool, bucket_index: Option<i64>) -> UsageBucketRow {
        UsageBucketRow {
            is_total,
            bucket_index,
            metrics: metrics(1, 10),
            cache_hit_numerator: 0,
            cache_hit_denominator: 0,
            performance: UsagePerformanceRow {
                ttft_p50_ms: None,
                ttft_p95_ms: None,
                duration_p50_ms: None,
                duration_p95_ms: None,
            },
        }
    }

    fn amount_row(
        is_total: bool,
        bucket_index: Option<i64>,
        currency: &str,
    ) -> UsageBucketAmountRow {
        UsageBucketAmountRow {
            is_total,
            bucket_index,
            currency: currency.to_owned(),
            amounts: UsageAmountMetricsRow {
                charged_micros: 100,
                charged_by_usage_micros: 60,
                charged_by_reservation_micros: 40,
                reserved_outstanding_micros: 0,
                calls_charged_none: 0,
                calls_unsettled: 0,
            },
        }
    }

    #[test]
    fn empty_ranges_still_return_one_zero_filled_bucket_per_step() {
        assert_eq!(
            assemble_summary(range(), Vec::new(), Vec::new()).err(),
            Some(LlmError::StoreUnavailable)
        );
        assert_eq!(range().bucket_count(), 3);

        let summary = assemble_summary(
            range(),
            vec![bucket_row(true, None)],
            vec![amount_row(true, None, "CNY")],
        )
        .expect("summary");
        assert_eq!(summary.series.len(), 3);
        assert_eq!(summary.series[0].bucket_start, range().bucket_start(0));
        assert_eq!(
            summary.series[2].bucket_start,
            timestamp("2026-12-03T00:00:00+08:00")
        );
        assert!(summary.series.iter().all(|bucket| bucket.calls == 0));
        assert_eq!(summary.totals.amounts.len(), 1);
        assert_eq!(summary.totals.amounts[0].charged_micros, 100);
        assert_eq!(summary.totals.success_rate, Some(1.0));
        assert_eq!(summary.totals.cache_hit_rate, None);
        for bucket in &summary.series {
            assert_eq!(bucket.amounts.len(), 1);
            assert_eq!(bucket.amounts[0].charged_micros, 0);
        }
    }

    #[test]
    fn buckets_keep_the_totals_currency_set_and_reject_impossible_indexes() {
        let summary = assemble_summary(
            range(),
            vec![bucket_row(true, None), bucket_row(false, Some(1))],
            vec![
                amount_row(true, None, "CNY"),
                amount_row(true, None, "USD"),
                amount_row(false, Some(1), "CNY"),
            ],
        )
        .expect("summary");
        assert_eq!(summary.totals.amounts.len(), 2);
        assert_eq!(summary.series[1].calls, 1);
        assert_eq!(summary.series[1].tokens.total, 10);
        assert_eq!(summary.series[1].amounts.len(), 2);
        assert_eq!(summary.series[1].amounts[0].charged_micros, 100);
        assert_eq!(summary.series[1].amounts[1].charged_micros, 0);
        assert_eq!(summary.series[0].amounts[1].charged_micros, 0);

        for (rows, amounts) in [
            (
                vec![bucket_row(true, None), bucket_row(false, Some(3))],
                vec![amount_row(true, None, "CNY")],
            ),
            (
                vec![bucket_row(true, None), bucket_row(false, Some(-1))],
                vec![amount_row(true, None, "CNY")],
            ),
            (
                vec![bucket_row(true, None), bucket_row(true, None)],
                vec![amount_row(true, None, "CNY")],
            ),
            (
                vec![bucket_row(true, None)],
                vec![amount_row(true, None, "CNY"), amount_row(true, None, "CNY")],
            ),
            (
                vec![bucket_row(true, None)],
                vec![amount_row(true, None, "EUR")],
            ),
        ] {
            assert_eq!(
                assemble_summary(range(), rows, amounts).err(),
                Some(LlmError::StoreUnavailable)
            );
        }
    }

    #[test]
    fn pagination_offsets_are_bounded() {
        assert_eq!(limit_offset(1, 20), Ok((20, 0)));
        assert_eq!(limit_offset(3, 20), Ok((20, 40)));
        assert_eq!(
            limit_offset(u64::MAX, 100).err(),
            Some(LlmError::StoreUnavailable)
        );
    }
}

#[cfg(test)]
#[path = "usage_postgres_tests.rs"]
mod postgres_tests;
