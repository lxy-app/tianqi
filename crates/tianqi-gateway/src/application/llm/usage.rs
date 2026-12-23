//! Usage query inputs, validation rules and read models for call accounting.
//!
//! Every metric is derived from `message_calls`. The rules below are the
//! contract behind the numbers shown in the console and the admin console:
//!
//! - Missing usage stays missing. A `NULL` token bucket is never treated as
//!   zero and never estimated.
//! - `pending` and `unknown` calls are not terminal, so they stay out of the
//!   success-rate denominator while their reserved amount is reported
//!   separately.
//! - CNY and USD amounts are never combined.
//! - Amounts charged by reservation are reported separately from amounts
//!   charged by confirmed usage.

use time::{Duration, OffsetDateTime, UtcOffset};
use uuid::Uuid;

use super::LlmError;
use crate::domain::pricing::{ChargeBasis, Currency};

/// Statistics are always bucketed in UTC+8 so one account sees the same
/// natural days on every device. The stored timestamps stay in UTC.
pub(crate) const USAGE_TIMEZONE: &str = "Asia/Shanghai";

const USAGE_OFFSET: UtcOffset = match UtcOffset::from_hms(8, 0, 0) {
    Ok(offset) => offset,
    Err(_) => panic!("UTC+8 is a valid offset"),
};

/// The fixed offset behind [`USAGE_TIMEZONE`], for rendering boundaries.
pub(crate) const fn usage_utc_offset() -> UtcOffset {
    USAGE_OFFSET
}

const MAX_LOGICAL_MODEL_FILTER_LENGTH: usize = 200;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum UsageGranularity {
    Day,
    Hour,
}

impl UsageGranularity {
    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            Self::Day => "day",
            Self::Hour => "hour",
        }
    }

    pub(crate) fn from_str(value: &str) -> Option<Self> {
        match value {
            "day" => Some(Self::Day),
            "hour" => Some(Self::Hour),
            _ => None,
        }
    }

    pub(crate) const fn step_seconds(self) -> i64 {
        match self {
            Self::Day => 86_400,
            Self::Hour => 3_600,
        }
    }

    const fn max_buckets(self) -> i64 {
        match self {
            Self::Day => 90,
            Self::Hour => 7 * 24,
        }
    }
}

/// A half-open `[from, to)` range whose boundaries are aligned to the
/// granularity in UTC+8, so every bucket covers exactly one natural day or one
/// whole hour.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct UsageRange {
    from: OffsetDateTime,
    to: OffsetDateTime,
    granularity: UsageGranularity,
}

impl UsageRange {
    pub(crate) fn new(
        from: OffsetDateTime,
        to: OffsetDateTime,
        granularity: UsageGranularity,
    ) -> Result<Self, LlmError> {
        let step = granularity.step_seconds();
        let span = (to - from).whole_seconds();
        if span <= 0
            || span % step != 0
            || span / step > granularity.max_buckets()
            || !is_aligned(from, granularity)
            || !is_aligned(to, granularity)
        {
            return Err(LlmError::InvalidRequest);
        }
        Ok(Self {
            from,
            to,
            granularity,
        })
    }

    pub(crate) const fn from(&self) -> OffsetDateTime {
        self.from
    }

    pub(crate) const fn to(&self) -> OffsetDateTime {
        self.to
    }

    pub(crate) const fn granularity(&self) -> UsageGranularity {
        self.granularity
    }

    pub(crate) const fn step_seconds(&self) -> i64 {
        self.granularity.step_seconds()
    }

    pub(crate) fn bucket_count(&self) -> i64 {
        (self.to - self.from).whole_seconds() / self.granularity.step_seconds()
    }

    pub(crate) fn bucket_start(&self, index: i64) -> OffsetDateTime {
        self.from + Duration::seconds(index * self.granularity.step_seconds())
    }
}

fn is_aligned(value: OffsetDateTime, granularity: UsageGranularity) -> bool {
    let time = value.to_offset(USAGE_OFFSET).time();
    let whole_minute = time.minute() == 0 && time.second() == 0 && time.nanosecond() == 0;
    match granularity {
        UsageGranularity::Hour => whole_minute,
        UsageGranularity::Day => whole_minute && time.hour() == 0,
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum UsageStatus {
    Pending,
    Unknown,
    Succeeded,
    Failed,
    Incomplete,
}

impl UsageStatus {
    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Unknown => "unknown",
            Self::Succeeded => "succeeded",
            Self::Failed => "failed",
            Self::Incomplete => "incomplete",
        }
    }

    pub(crate) fn from_str(value: &str) -> Option<Self> {
        match value {
            "pending" => Some(Self::Pending),
            "unknown" => Some(Self::Unknown),
            "succeeded" => Some(Self::Succeeded),
            "failed" => Some(Self::Failed),
            "incomplete" => Some(Self::Incomplete),
            _ => None,
        }
    }
}

/// Optional filters for the call list. A time range needs both boundaries.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub(crate) struct UsageListFilter {
    pub(crate) from: Option<OffsetDateTime>,
    pub(crate) to: Option<OffsetDateTime>,
    pub(crate) logical_model: Option<String>,
    pub(crate) status: Option<UsageStatus>,
    pub(crate) charge_basis: Option<ChargeBasis>,
}

impl UsageListFilter {
    pub(crate) fn validate(&self) -> Result<(), LlmError> {
        match (self.from, self.to) {
            (None, None) | (Some(_), Some(_)) => {}
            _ => return Err(LlmError::InvalidRequest),
        }
        if let (Some(from), Some(to)) = (self.from, self.to)
            && from >= to
        {
            return Err(LlmError::InvalidRequest);
        }
        if self
            .logical_model
            .as_ref()
            .is_some_and(|model| model.is_empty() || model.len() > MAX_LOGICAL_MODEL_FILTER_LENGTH)
        {
            return Err(LlmError::InvalidRequest);
        }
        Ok(())
    }
}

#[derive(Clone, Debug)]
pub(crate) struct UsageListQuery {
    pub(crate) user_id: Uuid,
    pub(crate) filter: UsageListFilter,
    pub(crate) page: u64,
    pub(crate) page_size: u64,
}

/// Which calls a summary or breakdown covers. The user's own summary always
/// pins `user_id`; management queries may narrow by user and by model.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) struct UsageScope {
    pub(crate) user_id: Option<Uuid>,
    pub(crate) logical_model_id: Option<Uuid>,
    pub(crate) tenant_id: Option<Uuid>,
}

impl UsageScope {
    pub(crate) fn validate(self) -> Result<(), LlmError> {
        if self.user_id.is_some_and(|id| id.is_nil())
            || self.logical_model_id.is_some_and(|id| id.is_nil())
            || self.tenant_id.is_some_and(|id| id.is_nil())
        {
            return Err(LlmError::InvalidRequest);
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct UsageSummaryQuery {
    pub(crate) range: UsageRange,
    pub(crate) scope: UsageScope,
    pub(crate) include_models: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum UsageBreakdownDimension {
    User,
    Model,
}

impl UsageBreakdownDimension {
    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            Self::User => "user",
            Self::Model => "model",
        }
    }

    pub(crate) fn from_str(value: &str) -> Option<Self> {
        match value {
            "user" => Some(Self::User),
            "model" => Some(Self::Model),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum UsageBreakdownOrder {
    Tokens,
    Calls,
    Charged,
}

impl UsageBreakdownOrder {
    pub(crate) fn from_str(value: &str) -> Option<Self> {
        match value {
            "tokens_total" => Some(Self::Tokens),
            "calls" => Some(Self::Calls),
            "charged" => Some(Self::Charged),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct UsageBreakdownQuery {
    pub(crate) range: UsageRange,
    pub(crate) scope: UsageScope,
    pub(crate) dimension: UsageBreakdownDimension,
    pub(crate) order: UsageBreakdownOrder,
    /// Required when ordering by charged amount, because currencies are never
    /// combined into one ranking.
    pub(crate) currency: Option<Currency>,
    pub(crate) page: u64,
    pub(crate) page_size: u64,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) struct UsageCallCounts {
    pub(crate) total: i64,
    pub(crate) succeeded: i64,
    pub(crate) failed: i64,
    pub(crate) incomplete: i64,
    pub(crate) unknown: i64,
    pub(crate) pending: i64,
    pub(crate) missing_usage: i64,
    pub(crate) partial_usage: i64,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) struct UsageTokenTotals {
    pub(crate) input: i64,
    pub(crate) output: i64,
    pub(crate) cache_creation_input: i64,
    pub(crate) cache_read_input: i64,
    pub(crate) total: i64,
    pub(crate) calls_with_usage: i64,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct UsageAmounts {
    pub(crate) currency: Currency,
    pub(crate) charged_micros: i64,
    pub(crate) charged_by_usage_micros: i64,
    pub(crate) charged_by_reservation_micros: i64,
    pub(crate) reserved_outstanding_micros: i64,
    pub(crate) calls_charged_none: i64,
    pub(crate) calls_unsettled: i64,
}

impl UsageAmounts {
    pub(crate) const fn zero(currency: Currency) -> Self {
        Self {
            currency,
            charged_micros: 0,
            charged_by_usage_micros: 0,
            charged_by_reservation_micros: 0,
            reserved_outstanding_micros: 0,
            calls_charged_none: 0,
            calls_unsettled: 0,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct UsagePerformance {
    pub(crate) ttft_p50_ms: Option<f64>,
    pub(crate) ttft_p95_ms: Option<f64>,
    pub(crate) duration_p50_ms: Option<f64>,
    pub(crate) duration_p95_ms: Option<f64>,
}

#[derive(Clone, Debug)]
pub(crate) struct UsageTotals {
    pub(crate) calls: UsageCallCounts,
    pub(crate) tokens: UsageTokenTotals,
    pub(crate) amounts: Vec<UsageAmounts>,
    pub(crate) performance: UsagePerformance,
    pub(crate) success_rate: Option<f64>,
    pub(crate) cache_hit_rate: Option<f64>,
}

#[derive(Clone, Debug)]
pub(crate) struct UsageBucket {
    pub(crate) bucket_start: OffsetDateTime,
    pub(crate) calls: i64,
    pub(crate) tokens: UsageTokenTotals,
    pub(crate) amounts: Vec<UsageAmounts>,
}

#[derive(Clone, Debug)]
pub(crate) struct UsageModelUsage {
    pub(crate) logical_model_id: Uuid,
    /// Logical model ID frozen on the most recent call in the range.
    pub(crate) logical_model: String,
    /// Current model ID; differs from `logical_model` after a rename.
    pub(crate) model_name: Option<String>,
    pub(crate) model_display_name: Option<String>,
    pub(crate) calls: i64,
    pub(crate) tokens: UsageTokenTotals,
    pub(crate) amounts: Vec<UsageAmounts>,
    pub(crate) performance: UsagePerformance,
    pub(crate) cache_hit_rate: Option<f64>,
}

#[derive(Clone, Debug)]
pub(crate) struct UsageUserUsage {
    pub(crate) user_id: Uuid,
    pub(crate) display_name: String,
    pub(crate) email: Option<String>,
    pub(crate) status: String,
    pub(crate) calls: UsageCallCounts,
    pub(crate) tokens: UsageTokenTotals,
    pub(crate) amounts: Vec<UsageAmounts>,
    pub(crate) success_rate: Option<f64>,
}

#[derive(Clone, Debug)]
pub(crate) struct UsageSummary {
    pub(crate) range: UsageRange,
    pub(crate) generated_at: OffsetDateTime,
    pub(crate) totals: UsageTotals,
    pub(crate) series: Vec<UsageBucket>,
    pub(crate) by_model: Vec<UsageModelUsage>,
}

#[derive(Clone, Debug)]
pub(crate) enum UsageBreakdownItem {
    User(UsageUserUsage),
    Model(UsageModelUsage),
}

#[derive(Clone, Debug)]
pub(crate) struct UsageBreakdownPage {
    pub(crate) dimension: UsageBreakdownDimension,
    pub(crate) items: Vec<UsageBreakdownItem>,
    pub(crate) page: u64,
    pub(crate) page_size: u64,
    pub(crate) total: u64,
}

/// Cache hit rate over calls whose input, cache-write and cache-read buckets
/// are all confirmed. An empty denominator has no rate.
pub(crate) fn cache_hit_rate(numerator: i64, denominator: i64) -> Option<f64> {
    (denominator > 0).then(|| numerator as f64 / denominator as f64)
}

/// Success rate over terminal calls. Unsettled calls are reported separately
/// instead of being counted as failures.
pub(crate) fn success_rate(calls: &UsageCallCounts) -> Option<f64> {
    let terminal = calls.succeeded + calls.failed + calls.incomplete;
    (terminal > 0).then(|| calls.succeeded as f64 / terminal as f64)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn timestamp(value: &str) -> OffsetDateTime {
        OffsetDateTime::parse(value, &time::format_description::well_known::Rfc3339)
            .expect("valid test timestamp")
    }

    #[test]
    fn day_ranges_must_be_aligned_to_utc8_days_and_bounded() {
        let from = timestamp("2026-12-01T00:00:00+08:00");
        let to = timestamp("2026-12-08T00:00:00+08:00");
        let range = UsageRange::new(from, to, UsageGranularity::Day).expect("aligned range");
        assert_eq!(range.bucket_count(), 7);
        assert_eq!(
            range.bucket_start(3),
            timestamp("2026-12-04T00:00:00+08:00")
        );
        assert_eq!(range.step_seconds(), 86_400);

        // The same instant written in UTC is still an aligned UTC+8 day start.
        assert!(
            UsageRange::new(
                timestamp("2026-11-30T16:00:00Z"),
                timestamp("2026-12-01T16:00:00Z"),
                UsageGranularity::Day
            )
            .is_ok()
        );

        for (from, to) in [
            (from, from),
            (to, from),
            (
                timestamp("2026-12-01T00:00:00+08:00"),
                timestamp("2026-12-08T12:00:00+08:00"),
            ),
            (
                timestamp("2026-12-01T00:00:00Z"),
                timestamp("2026-12-08T00:00:00Z"),
            ),
        ] {
            assert_eq!(
                UsageRange::new(from, to, UsageGranularity::Day),
                Err(LlmError::InvalidRequest)
            );
        }

        let too_long = UsageRange::new(
            from,
            timestamp("2026-12-01T00:00:00+08:00") + Duration::days(91),
            UsageGranularity::Day,
        );
        assert_eq!(too_long, Err(LlmError::InvalidRequest));
        assert!(
            UsageRange::new(
                from,
                timestamp("2026-12-01T00:00:00+08:00") + Duration::days(90),
                UsageGranularity::Day
            )
            .is_ok()
        );
    }

    #[test]
    fn hour_ranges_are_bounded_to_one_week() {
        let from = timestamp("2026-12-01T00:00:00+08:00");
        let range = UsageRange::new(from, from + Duration::hours(168), UsageGranularity::Hour)
            .expect("one week of hours");
        assert_eq!(range.bucket_count(), 168);
        assert_eq!(range.bucket_start(5), from + Duration::hours(5));
        assert_eq!(
            UsageRange::new(from, from + Duration::hours(169), UsageGranularity::Hour),
            Err(LlmError::InvalidRequest)
        );
        assert_eq!(
            UsageRange::new(from, from + Duration::minutes(90), UsageGranularity::Hour),
            Err(LlmError::InvalidRequest)
        );
    }

    #[test]
    fn list_filters_require_a_complete_ordered_time_range() {
        let from = timestamp("2026-12-01T00:00:00+08:00");
        let to = timestamp("2026-12-02T00:00:00+08:00");
        assert!(
            UsageListFilter {
                from: Some(from),
                to: Some(to),
                logical_model: Some("chat-default".to_owned()),
                status: Some(UsageStatus::Succeeded),
                charge_basis: Some(ChargeBasis::Reservation),
            }
            .validate()
            .is_ok()
        );
        assert!(UsageListFilter::default().validate().is_ok());
        for filter in [
            UsageListFilter {
                from: Some(from),
                ..UsageListFilter::default()
            },
            UsageListFilter {
                to: Some(to),
                ..UsageListFilter::default()
            },
            UsageListFilter {
                from: Some(to),
                to: Some(from),
                ..UsageListFilter::default()
            },
            UsageListFilter {
                logical_model: Some(String::new()),
                ..UsageListFilter::default()
            },
            UsageListFilter {
                logical_model: Some("m".repeat(201)),
                ..UsageListFilter::default()
            },
        ] {
            assert_eq!(filter.validate(), Err(LlmError::InvalidRequest));
        }
    }

    #[test]
    fn closed_sets_parse_only_known_values() {
        assert_eq!(
            UsageStatus::from_str("incomplete"),
            Some(UsageStatus::Incomplete)
        );
        assert_eq!(UsageStatus::from_str("done"), None);
        assert_eq!(
            UsageGranularity::from_str("hour"),
            Some(UsageGranularity::Hour)
        );
        assert_eq!(UsageGranularity::from_str("minute"), None);
        assert_eq!(
            UsageBreakdownDimension::from_str("model"),
            Some(UsageBreakdownDimension::Model)
        );
        assert_eq!(
            UsageBreakdownOrder::from_str("charged"),
            Some(UsageBreakdownOrder::Charged)
        );
        assert_eq!(UsageBreakdownOrder::from_str("latency"), None);
        assert_eq!(
            ChargeBasis::from_str("reservation"),
            Some(ChargeBasis::Reservation)
        );
        assert_eq!(ChargeBasis::from_str("estimate"), None);
    }

    #[test]
    fn scopes_reject_nil_identifiers() {
        assert!(
            UsageScope {
                user_id: Some(Uuid::from_u128(1)),
                logical_model_id: Some(Uuid::from_u128(2)),
                tenant_id: None,
            }
            .validate()
            .is_ok()
        );
        assert_eq!(
            UsageScope {
                user_id: Some(Uuid::nil()),
                logical_model_id: None,
                tenant_id: None,
            }
            .validate(),
            Err(LlmError::InvalidRequest)
        );
    }

    #[test]
    fn derived_rates_have_no_value_without_a_denominator() {
        assert_eq!(cache_hit_rate(0, 0), None);
        assert_eq!(cache_hit_rate(1, 4), Some(0.25));
        let calls = UsageCallCounts {
            total: 3,
            succeeded: 1,
            failed: 1,
            incomplete: 0,
            unknown: 1,
            pending: 0,
            missing_usage: 0,
            partial_usage: 0,
        };
        assert_eq!(success_rate(&calls), Some(0.5));
        assert_eq!(success_rate(&UsageCallCounts::default()), None);
    }
}
