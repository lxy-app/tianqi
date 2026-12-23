//! Shared HTTP contract for usage lists, summaries and breakdowns.
//!
//! The console and the management console answer the same questions with the
//! same metric names, so the DTOs live in one place. Management-only query
//! parameters are separate types.

use serde::{Deserialize, Serialize};
use time::{OffsetDateTime, format_description::well_known::Rfc3339};
use utoipa::{IntoParams, ToSchema};
use uuid::Uuid;

use super::dto::CurrencyDto;
use crate::{
    application::llm::{
        LlmError, USAGE_TIMEZONE, UsageAmounts, UsageBreakdownDimension, UsageBreakdownItem,
        UsageBreakdownOrder, UsageBreakdownPage, UsageBreakdownQuery, UsageBucket, UsageCallCounts,
        UsageGranularity, UsageListFilter, UsageModelUsage, UsagePerformance, UsageRange,
        UsageScope, UsageStatus, UsageSummary, UsageTokenTotals, UsageTotals, UsageUserUsage,
        usage_utc_offset,
    },
    domain::pricing::{ChargeBasis, Currency},
};

const fn default_page() -> u64 {
    1
}

const fn default_page_size() -> u64 {
    20
}

fn parse_timestamp(value: &str) -> Result<OffsetDateTime, LlmError> {
    OffsetDateTime::parse(value, &Rfc3339).map_err(|_| LlmError::InvalidRequest)
}

fn format_in_usage_timezone(value: OffsetDateTime) -> String {
    value
        .to_offset(usage_utc_offset())
        .format(&Rfc3339)
        .unwrap_or_else(|_| value.to_string())
}

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
#[serde(deny_unknown_fields)]
pub(crate) struct UsageListQueryParams {
    #[param(default = 1, minimum = 1)]
    #[serde(default = "default_page")]
    page: u64,
    #[param(default = 20, minimum = 1, maximum = 100)]
    #[serde(default = "default_page_size")]
    page_size: u64,
    #[param(required = false, value_type = String, format = DateTime)]
    from: Option<String>,
    #[param(required = false, value_type = String, format = DateTime)]
    to: Option<String>,
    #[param(required = false)]
    logical_model: Option<String>,
    #[param(required = false)]
    status: Option<String>,
    #[param(required = false)]
    charge_basis: Option<String>,
}

impl UsageListQueryParams {
    pub(crate) const fn pagination(&self) -> (u64, u64) {
        (self.page, self.page_size)
    }

    pub(crate) fn filter(&self) -> Result<UsageListFilter, LlmError> {
        let filter = UsageListFilter {
            from: self.from.as_deref().map(parse_timestamp).transpose()?,
            to: self.to.as_deref().map(parse_timestamp).transpose()?,
            logical_model: self.logical_model.clone(),
            status: self
                .status
                .as_deref()
                .map(|status| UsageStatus::from_str(status).ok_or(LlmError::InvalidRequest))
                .transpose()?,
            charge_basis: self
                .charge_basis
                .as_deref()
                .map(|basis| ChargeBasis::from_str(basis).ok_or(LlmError::InvalidRequest))
                .transpose()?,
        };
        filter.validate()?;
        Ok(filter)
    }
}

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
#[serde(deny_unknown_fields)]
pub(crate) struct UsageSummaryParams {
    #[param(value_type = String, format = DateTime)]
    from: String,
    #[param(value_type = String, format = DateTime)]
    to: String,
    #[param(required = false)]
    granularity: Option<String>,
}

impl UsageSummaryParams {
    pub(crate) fn range(&self) -> Result<UsageRange, LlmError> {
        usage_range(&self.from, &self.to, self.granularity.as_deref())
    }
}

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
#[serde(deny_unknown_fields)]
pub(crate) struct AdminUsageSummaryParams {
    #[param(value_type = String, format = DateTime)]
    from: String,
    #[param(value_type = String, format = DateTime)]
    to: String,
    #[param(required = false)]
    granularity: Option<String>,
    #[param(required = false)]
    user_id: Option<Uuid>,
    #[param(required = false)]
    logical_model_id: Option<Uuid>,
    #[param(required = false)]
    tenant_id: Option<Uuid>,
}

impl AdminUsageSummaryParams {
    pub(crate) fn range(&self) -> Result<UsageRange, LlmError> {
        usage_range(&self.from, &self.to, self.granularity.as_deref())
    }

    pub(crate) const fn scope(&self) -> UsageScope {
        UsageScope {
            user_id: self.user_id,
            logical_model_id: self.logical_model_id,
            tenant_id: self.tenant_id,
        }
    }
}

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
#[serde(deny_unknown_fields)]
pub(crate) struct UsageBreakdownQueryParams {
    #[param(value_type = String, format = DateTime)]
    from: String,
    #[param(value_type = String, format = DateTime)]
    to: String,
    #[param(required = false)]
    granularity: Option<String>,
    /// `user` or `model`.
    dimension: String,
    /// `tokens_total` (default), `calls` or `charged`.
    #[param(required = false)]
    order_by: Option<String>,
    /// Required when `order_by=charged`.
    #[param(required = false)]
    currency: Option<CurrencyDto>,
    #[param(required = false)]
    user_id: Option<Uuid>,
    #[param(required = false)]
    logical_model_id: Option<Uuid>,
    #[param(required = false)]
    tenant_id: Option<Uuid>,
    #[param(default = 1, minimum = 1)]
    #[serde(default = "default_page")]
    page: u64,
    #[param(default = 20, minimum = 1, maximum = 100)]
    #[serde(default = "default_page_size")]
    page_size: u64,
}

impl UsageBreakdownQueryParams {
    pub(crate) fn into_query(self) -> Result<UsageBreakdownQuery, LlmError> {
        let dimension =
            UsageBreakdownDimension::from_str(&self.dimension).ok_or(LlmError::InvalidRequest)?;
        let order = self
            .order_by
            .as_deref()
            .map(|order| UsageBreakdownOrder::from_str(order).ok_or(LlmError::InvalidRequest))
            .transpose()?
            .unwrap_or(UsageBreakdownOrder::Tokens);
        Ok(UsageBreakdownQuery {
            range: usage_range(&self.from, &self.to, self.granularity.as_deref())?,
            scope: UsageScope {
                user_id: self.user_id,
                logical_model_id: self.logical_model_id,
                tenant_id: self.tenant_id,
            },
            dimension,
            order,
            currency: self.currency.map(Currency::from),
            page: self.page,
            page_size: self.page_size,
        })
    }
}

fn usage_range(from: &str, to: &str, granularity: Option<&str>) -> Result<UsageRange, LlmError> {
    let granularity = granularity
        .map(|value| UsageGranularity::from_str(value).ok_or(LlmError::InvalidRequest))
        .transpose()?
        .unwrap_or(UsageGranularity::Day);
    UsageRange::new(parse_timestamp(from)?, parse_timestamp(to)?, granularity)
}

#[derive(Debug, Serialize, ToSchema)]
pub(crate) struct UsageRangeResponse {
    from: String,
    to: String,
    granularity: String,
    timezone: &'static str,
}

impl From<UsageRange> for UsageRangeResponse {
    fn from(range: UsageRange) -> Self {
        Self {
            from: format_in_usage_timezone(range.from()),
            to: format_in_usage_timezone(range.to()),
            granularity: range.granularity().as_str().to_owned(),
            timezone: USAGE_TIMEZONE,
        }
    }
}

#[derive(Debug, Serialize, ToSchema)]
pub(crate) struct UsageCallCountsResponse {
    total: i64,
    succeeded: i64,
    failed: i64,
    incomplete: i64,
    unknown: i64,
    pending: i64,
    missing_usage: i64,
    partial_usage: i64,
}

impl From<UsageCallCounts> for UsageCallCountsResponse {
    fn from(calls: UsageCallCounts) -> Self {
        Self {
            total: calls.total,
            succeeded: calls.succeeded,
            failed: calls.failed,
            incomplete: calls.incomplete,
            unknown: calls.unknown,
            pending: calls.pending,
            missing_usage: calls.missing_usage,
            partial_usage: calls.partial_usage,
        }
    }
}

#[derive(Debug, Serialize, ToSchema)]
pub(crate) struct UsageTokenTotalsResponse {
    input: i64,
    output: i64,
    cache_creation_input: i64,
    cache_read_input: i64,
    total: i64,
    calls_with_usage: i64,
}

impl From<UsageTokenTotals> for UsageTokenTotalsResponse {
    fn from(tokens: UsageTokenTotals) -> Self {
        Self {
            input: tokens.input,
            output: tokens.output,
            cache_creation_input: tokens.cache_creation_input,
            cache_read_input: tokens.cache_read_input,
            total: tokens.total,
            calls_with_usage: tokens.calls_with_usage,
        }
    }
}

#[derive(Debug, Serialize, ToSchema)]
pub(crate) struct UsageAmountsResponse {
    currency: CurrencyDto,
    charged_micros: i64,
    charged_by_usage_micros: i64,
    charged_by_reservation_micros: i64,
    reserved_outstanding_micros: i64,
    calls_charged_none: i64,
    calls_unsettled: i64,
}

impl From<UsageAmounts> for UsageAmountsResponse {
    fn from(amounts: UsageAmounts) -> Self {
        Self {
            currency: amounts.currency.into(),
            charged_micros: amounts.charged_micros,
            charged_by_usage_micros: amounts.charged_by_usage_micros,
            charged_by_reservation_micros: amounts.charged_by_reservation_micros,
            reserved_outstanding_micros: amounts.reserved_outstanding_micros,
            calls_charged_none: amounts.calls_charged_none,
            calls_unsettled: amounts.calls_unsettled,
        }
    }
}

#[derive(Debug, Serialize, ToSchema)]
pub(crate) struct UsagePerformanceResponse {
    ttft_p50_ms: Option<f64>,
    ttft_p95_ms: Option<f64>,
    duration_p50_ms: Option<f64>,
    duration_p95_ms: Option<f64>,
}

impl From<UsagePerformance> for UsagePerformanceResponse {
    fn from(performance: UsagePerformance) -> Self {
        Self {
            ttft_p50_ms: performance.ttft_p50_ms,
            ttft_p95_ms: performance.ttft_p95_ms,
            duration_p50_ms: performance.duration_p50_ms,
            duration_p95_ms: performance.duration_p95_ms,
        }
    }
}

#[derive(Debug, Serialize, ToSchema)]
pub(crate) struct UsageTotalsResponse {
    calls: UsageCallCountsResponse,
    tokens: UsageTokenTotalsResponse,
    amounts: Vec<UsageAmountsResponse>,
    performance: UsagePerformanceResponse,
    success_rate: Option<f64>,
    cache_hit_rate: Option<f64>,
}

impl From<UsageTotals> for UsageTotalsResponse {
    fn from(totals: UsageTotals) -> Self {
        Self {
            calls: totals.calls.into(),
            tokens: totals.tokens.into(),
            amounts: totals.amounts.into_iter().map(Into::into).collect(),
            performance: totals.performance.into(),
            success_rate: totals.success_rate,
            cache_hit_rate: totals.cache_hit_rate,
        }
    }
}

#[derive(Debug, Serialize, ToSchema)]
pub(crate) struct UsageBucketResponse {
    bucket_start: String,
    calls: i64,
    tokens: UsageTokenTotalsResponse,
    amounts: Vec<UsageAmountsResponse>,
}

impl From<UsageBucket> for UsageBucketResponse {
    fn from(bucket: UsageBucket) -> Self {
        Self {
            bucket_start: format_in_usage_timezone(bucket.bucket_start),
            calls: bucket.calls,
            tokens: bucket.tokens.into(),
            amounts: bucket.amounts.into_iter().map(Into::into).collect(),
        }
    }
}

#[derive(Debug, Serialize, ToSchema)]
pub(crate) struct UsageModelUsageResponse {
    logical_model_id: Uuid,
    logical_model: String,
    model_name: Option<String>,
    model_display_name: Option<String>,
    calls: i64,
    tokens: UsageTokenTotalsResponse,
    amounts: Vec<UsageAmountsResponse>,
    performance: UsagePerformanceResponse,
    cache_hit_rate: Option<f64>,
}

/// The account perspective does not expose the internal asset UUID. A user
/// only needs the logical model name to filter their own call list.
#[derive(Debug, Serialize, ToSchema)]
pub(crate) struct AccountUsageModelUsageResponse {
    logical_model: String,
    model_display_name: Option<String>,
    calls: i64,
    tokens: UsageTokenTotalsResponse,
    amounts: Vec<UsageAmountsResponse>,
    performance: UsagePerformanceResponse,
    cache_hit_rate: Option<f64>,
}

impl From<UsageModelUsage> for AccountUsageModelUsageResponse {
    fn from(model: UsageModelUsage) -> Self {
        Self {
            logical_model: model.logical_model,
            model_display_name: model.model_display_name,
            calls: model.calls,
            tokens: model.tokens.into(),
            amounts: model.amounts.into_iter().map(Into::into).collect(),
            performance: model.performance.into(),
            cache_hit_rate: model.cache_hit_rate,
        }
    }
}

impl From<UsageModelUsage> for UsageModelUsageResponse {
    fn from(model: UsageModelUsage) -> Self {
        Self {
            logical_model_id: model.logical_model_id,
            logical_model: model.logical_model,
            model_name: model.model_name,
            model_display_name: model.model_display_name,
            calls: model.calls,
            tokens: model.tokens.into(),
            amounts: model.amounts.into_iter().map(Into::into).collect(),
            performance: model.performance.into(),
            cache_hit_rate: model.cache_hit_rate,
        }
    }
}

#[derive(Debug, Serialize, ToSchema)]
pub(crate) struct UsageUserUsageResponse {
    user_id: Uuid,
    display_name: String,
    email: Option<String>,
    status: String,
    calls: UsageCallCountsResponse,
    tokens: UsageTokenTotalsResponse,
    amounts: Vec<UsageAmountsResponse>,
    success_rate: Option<f64>,
}

impl From<UsageUserUsage> for UsageUserUsageResponse {
    fn from(user: UsageUserUsage) -> Self {
        Self {
            user_id: user.user_id,
            display_name: user.display_name,
            email: user.email,
            status: user.status,
            calls: user.calls.into(),
            tokens: user.tokens.into(),
            amounts: user.amounts.into_iter().map(Into::into).collect(),
            success_rate: user.success_rate,
        }
    }
}

/// Totals and buckets shared by both perspectives.
#[derive(Debug, Serialize, ToSchema)]
pub(crate) struct UsageSummaryResponse {
    range: UsageRangeResponse,
    generated_at: String,
    totals: UsageTotalsResponse,
    series: Vec<UsageBucketResponse>,
}

impl From<UsageSummary> for UsageSummaryResponse {
    fn from(summary: UsageSummary) -> Self {
        Self {
            range: summary.range.into(),
            generated_at: format_in_usage_timezone(summary.generated_at),
            totals: summary.totals.into(),
            series: summary.series.into_iter().map(Into::into).collect(),
        }
    }
}

/// The current user's summary additionally carries the per-model breakdown.
#[derive(Debug, Serialize, ToSchema)]
pub(crate) struct AccountUsageSummaryResponse {
    range: UsageRangeResponse,
    generated_at: String,
    totals: UsageTotalsResponse,
    series: Vec<UsageBucketResponse>,
    by_model: Vec<AccountUsageModelUsageResponse>,
}

impl From<UsageSummary> for AccountUsageSummaryResponse {
    fn from(summary: UsageSummary) -> Self {
        Self {
            range: summary.range.into(),
            generated_at: format_in_usage_timezone(summary.generated_at),
            totals: summary.totals.into(),
            series: summary.series.into_iter().map(Into::into).collect(),
            by_model: summary.by_model.into_iter().map(Into::into).collect(),
        }
    }
}

#[derive(Debug, Serialize, ToSchema)]
#[serde(untagged)]
pub(crate) enum UsageBreakdownItemResponse {
    User(UsageUserUsageResponse),
    Model(UsageModelUsageResponse),
}

impl From<UsageBreakdownItem> for UsageBreakdownItemResponse {
    fn from(item: UsageBreakdownItem) -> Self {
        match item {
            UsageBreakdownItem::User(user) => Self::User(user.into()),
            UsageBreakdownItem::Model(model) => Self::Model(model.into()),
        }
    }
}

#[derive(Debug, Serialize, ToSchema)]
pub(crate) struct UsageBreakdownResponse {
    dimension: String,
    items: Vec<UsageBreakdownItemResponse>,
    page: u64,
    page_size: u64,
    total: u64,
}

impl From<UsageBreakdownPage> for UsageBreakdownResponse {
    fn from(page: UsageBreakdownPage) -> Self {
        Self {
            dimension: page.dimension.as_str().to_owned(),
            items: page.items.into_iter().map(Into::into).collect(),
            page: page.page,
            page_size: page.page_size,
            total: page.total,
        }
    }
}

#[cfg(test)]
mod tests {
    use axum::extract::Query;
    use axum::http::Uri;

    use super::*;

    fn params(query: &str) -> Result<UsageListQueryParams, ()> {
        let uri: Uri = format!("/?{query}").parse().expect("valid URI");
        Query::<UsageListQueryParams>::try_from_uri(&uri)
            .map(|Query(params)| params)
            .map_err(|_| ())
    }

    fn parse_filter(query: &str) -> Result<UsageListFilter, LlmError> {
        params(query)
            .map_err(|()| LlmError::InvalidRequest)?
            .filter()
    }

    fn breakdown_params(dimension: &str, order_by: Option<&str>) -> UsageBreakdownQueryParams {
        UsageBreakdownQueryParams {
            from: "2026-12-01T00:00:00+08:00".to_owned(),
            to: "2026-12-08T00:00:00+08:00".to_owned(),
            granularity: None,
            dimension: dimension.to_owned(),
            order_by: order_by.map(str::to_owned),
            currency: None,
            user_id: None,
            logical_model_id: None,
            tenant_id: None,
            page: 1,
            page_size: 20,
        }
    }

    #[test]
    fn list_filters_parse_known_values_and_reject_unknown_ones() {
        let parsed = params(
            "page=2&page_size=50&from=2026-12-01T00:00:00%2B08:00&to=2026-12-02T00:00:00%2B08:00\
             &logical_model=chat-default&status=succeeded&charge_basis=reservation",
        )
        .expect("query parameters");
        assert_eq!(parsed.pagination(), (2, 50));
        let filter = parsed.filter().expect("valid filter");
        assert_eq!(filter.logical_model.as_deref(), Some("chat-default"));
        assert_eq!(filter.status, Some(UsageStatus::Succeeded));
        assert_eq!(filter.charge_basis, Some(ChargeBasis::Reservation));
        assert!(filter.from.is_some() && filter.to.is_some());

        assert!(parse_filter("").is_ok());
        for query in [
            "status=done",
            "charge_basis=estimate",
            "from=2026-12-01T00:00:00%2B08:00",
            "from=yesterday&to=2026-12-02T00:00:00%2B08:00",
            "from=2026-12-02T00:00:00%2B08:00&to=2026-12-01T00:00:00%2B08:00",
            "logical_model=",
        ] {
            assert_eq!(
                parse_filter(query).err(),
                Some(LlmError::InvalidRequest),
                "query: {query}"
            );
        }
        // Unknown parameters are rejected instead of being silently ignored.
        assert!(params("tz=UTC").is_err());
    }

    #[test]
    fn summary_ranges_require_aligned_boundaries_and_a_known_granularity() {
        let range = UsageSummaryParams {
            from: "2026-12-01T00:00:00+08:00".to_owned(),
            to: "2026-12-08T00:00:00+08:00".to_owned(),
            granularity: None,
        }
        .range()
        .expect("aligned range");
        assert_eq!(range.bucket_count(), 7);
        assert_eq!(range.granularity(), UsageGranularity::Day);

        for (from, to, granularity) in [
            (
                "2026-12-01T00:00:00+08:00",
                "2026-12-08T12:00:00+08:00",
                None,
            ),
            ("2026-12-01", "2026-12-08", None),
            (
                "2026-12-01T00:00:00+08:00",
                "2026-12-08T00:00:00+08:00",
                Some("minute"),
            ),
        ] {
            assert_eq!(
                UsageSummaryParams {
                    from: from.to_owned(),
                    to: to.to_owned(),
                    granularity: granularity.map(str::to_owned),
                }
                .range()
                .err(),
                Some(LlmError::InvalidRequest)
            );
        }
    }

    #[test]
    fn breakdown_queries_default_to_token_order_and_reject_unknown_dimensions() {
        let query = breakdown_params("user", None)
            .into_query()
            .expect("valid breakdown");
        assert_eq!(query.dimension, UsageBreakdownDimension::User);
        assert_eq!(query.order, UsageBreakdownOrder::Tokens);
        assert_eq!(query.range.bucket_count(), 7);

        let mut hourly = breakdown_params("model", None);
        hourly.from = "2026-12-01T01:00:00+08:00".to_owned();
        hourly.to = "2026-12-01T03:00:00+08:00".to_owned();
        hourly.granularity = Some("hour".to_owned());
        let hourly = hourly.into_query().expect("hourly breakdown");
        assert_eq!(hourly.range.granularity(), UsageGranularity::Hour);
        assert_eq!(hourly.range.bucket_count(), 2);

        assert_eq!(
            breakdown_params("channel", None).into_query().err(),
            Some(LlmError::InvalidRequest)
        );
        assert_eq!(
            breakdown_params("model", Some("latency"))
                .into_query()
                .err(),
            Some(LlmError::InvalidRequest)
        );
    }

    #[test]
    fn responses_render_boundaries_in_utc8() {
        let range = UsageRange::new(
            parse_timestamp("2026-12-01T00:00:00+08:00").expect("from"),
            parse_timestamp("2026-12-02T00:00:00+08:00").expect("to"),
            UsageGranularity::Day,
        )
        .expect("range");
        let response = UsageRangeResponse::from(range);
        assert_eq!(response.from, "2026-12-01T00:00:00+08:00");
        assert_eq!(response.to, "2026-12-02T00:00:00+08:00");
        assert_eq!(response.timezone, "Asia/Shanghai");
        assert_eq!(
            format_in_usage_timezone(parse_timestamp("2026-11-30T16:00:00Z").expect("instant")),
            "2026-12-01T00:00:00+08:00"
        );
    }

    #[test]
    fn account_model_breakdown_does_not_expose_internal_asset_identity() {
        let response =
            serde_json::to_value(AccountUsageModelUsageResponse::from(UsageModelUsage {
                logical_model_id: Uuid::from_u128(0x991),
                logical_model: "chat-default".to_owned(),
                model_name: Some("chat-default".to_owned()),
                model_display_name: Some("默认对话".to_owned()),
                calls: 2,
                tokens: UsageTokenTotals::default(),
                amounts: Vec::new(),
                performance: UsagePerformance::default(),
                cache_hit_rate: None,
            }))
            .expect("serialize account model usage");
        assert_eq!(response["logical_model"], "chat-default");
        assert_eq!(response["model_display_name"], "默认对话");
        assert!(response.get("logical_model_id").is_none());
        assert!(response.get("model_name").is_none());
    }
}
