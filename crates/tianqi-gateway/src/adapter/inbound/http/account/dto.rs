use serde::{Deserialize, Serialize};
use time::{OffsetDateTime, format_description::well_known::Rfc3339};
use utoipa::{IntoParams, ToSchema};
use uuid::Uuid;

use super::super::control::dto::{BalanceResponse, CurrencyDto, PricingDto, format_timestamp};
use crate::{
    application::llm::{
        AccountModelView, ApiKeyView, BalanceView, CreatedApiKey, LlmError, UsagePage, UsageView,
    },
    domain::quota::TokenUsage,
};

#[derive(Debug, Serialize, ToSchema)]
pub(crate) struct AccountModelResponse {
    name: String,
    display_name: Option<String>,
    max_context_tokens: u32,
    max_request_bytes: u32,
    pricing: PricingDto,
}

impl From<AccountModelView> for AccountModelResponse {
    fn from(model: AccountModelView) -> Self {
        Self {
            name: model.name,
            display_name: model.display_name,
            max_context_tokens: model.max_context_tokens,
            max_request_bytes: model.max_request_bytes,
            pricing: model.pricing.into(),
        }
    }
}

#[derive(Debug, Serialize, ToSchema)]
pub(crate) struct AccountModelListResponse {
    items: Vec<AccountModelResponse>,
}

impl From<Vec<AccountModelView>> for AccountModelListResponse {
    fn from(models: Vec<AccountModelView>) -> Self {
        Self {
            items: models.into_iter().map(Into::into).collect(),
        }
    }
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct CreateApiKeyRequest {
    label: String,
    expires_at: Option<String>,
}

impl CreateApiKeyRequest {
    pub(crate) fn into_parts(self) -> Result<(String, Option<OffsetDateTime>), LlmError> {
        let expires_at = self
            .expires_at
            .as_deref()
            .map(|value| {
                OffsetDateTime::parse(value, &Rfc3339).map_err(|_| LlmError::InvalidRequest)
            })
            .transpose()?;
        Ok((self.label, expires_at))
    }
}

#[derive(Debug, Deserialize, Serialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct ApiKeyResponse {
    id: Uuid,
    label: String,
    prefix: String,
    created_at: String,
    expires_at: Option<String>,
    last_used_at: Option<String>,
    revoked_at: Option<String>,
}

impl From<ApiKeyView> for ApiKeyResponse {
    fn from(key: ApiKeyView) -> Self {
        Self {
            id: key.id,
            label: key.label,
            prefix: key.prefix,
            created_at: format_timestamp(key.created_at),
            expires_at: key.expires_at.map(format_timestamp),
            last_used_at: key.last_used_at.map(format_timestamp),
            revoked_at: key.revoked_at.map(format_timestamp),
        }
    }
}

#[derive(Debug, Deserialize, Serialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct ApiKeyListResponse {
    items: Vec<ApiKeyResponse>,
}

impl From<Vec<ApiKeyView>> for ApiKeyListResponse {
    fn from(keys: Vec<ApiKeyView>) -> Self {
        Self {
            items: keys.into_iter().map(Into::into).collect(),
        }
    }
}

#[derive(Debug, Deserialize, Serialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct CreateApiKeyResponse {
    api_key: ApiKeyResponse,
    secret: String,
}

impl From<CreatedApiKey> for CreateApiKeyResponse {
    fn from(created: CreatedApiKey) -> Self {
        Self {
            api_key: created.metadata.into(),
            secret: created.secret,
        }
    }
}

#[derive(Debug, Serialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct QuotaResponse {
    accounts: Vec<BalanceResponse>,
}

impl TryFrom<Vec<BalanceView>> for QuotaResponse {
    type Error = LlmError;

    fn try_from(balances: Vec<BalanceView>) -> Result<Self, Self::Error> {
        Ok(Self {
            accounts: balances
                .into_iter()
                .map(BalanceResponse::try_from)
                .collect::<Result<Vec<_>, _>>()?,
        })
    }
}

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
#[serde(deny_unknown_fields)]
pub(crate) struct UsageQueryParams {
    #[param(default = 1, minimum = 1)]
    #[serde(default = "default_page")]
    page: u64,
    #[param(default = 20, minimum = 1, maximum = 100)]
    #[serde(default = "default_page_size")]
    page_size: u64,
}

impl UsageQueryParams {
    pub(crate) const fn pagination(self) -> (u64, u64) {
        (self.page, self.page_size)
    }
}

const fn default_page() -> u64 {
    1
}

const fn default_page_size() -> u64 {
    20
}

#[derive(Debug, Deserialize, Serialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct AccountUsageResponse {
    id: Uuid,
    request_id: String,
    auth_method: String,
    logical_model: String,
    status: String,
    error_code: Option<String>,
    max_tokens: i64,
    currency: CurrencyDto,
    pricing: PricingDto,
    reserved_micros: i64,
    charged_micros: Option<i64>,
    charge_basis: Option<String>,
    usage: TokenUsageResponse,
    usage_source: String,
    created_at: String,
    first_byte_at: Option<String>,
    ended_at: Option<String>,
    ttft_ms: Option<u64>,
    duration_ms: Option<u64>,
}

impl From<UsageView> for AccountUsageResponse {
    fn from(usage: UsageView) -> Self {
        Self {
            id: usage.id,
            request_id: usage.request_id,
            auth_method: usage.auth_method.as_str().to_owned(),
            logical_model: usage.logical_model,
            status: usage.status,
            error_code: usage.error_code,
            max_tokens: usage.max_tokens,
            currency: usage.currency.into(),
            pricing: usage.pricing.into(),
            reserved_micros: usage.reserved_micros,
            charged_micros: usage.charged_micros,
            charge_basis: usage.charge_basis,
            usage: usage.usage.into(),
            usage_source: usage.usage_source,
            created_at: format_timestamp(usage.created_at),
            first_byte_at: usage.first_byte_at.map(format_timestamp),
            ended_at: usage.ended_at.map(format_timestamp),
            ttft_ms: usage.ttft_ms,
            duration_ms: usage.duration_ms,
        }
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct TokenUsageResponse {
    input_tokens: Option<i64>,
    output_tokens: Option<i64>,
    cache_creation_input_tokens: Option<i64>,
    cache_read_input_tokens: Option<i64>,
}

impl From<TokenUsage> for TokenUsageResponse {
    fn from(usage: TokenUsage) -> Self {
        Self {
            input_tokens: usage.input,
            output_tokens: usage.output,
            cache_creation_input_tokens: usage.cache_creation_input,
            cache_read_input_tokens: usage.cache_read_input,
        }
    }
}

#[derive(Debug, Deserialize, Serialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct UsagePageResponse {
    items: Vec<AccountUsageResponse>,
    page: u64,
    page_size: u64,
    total: u64,
}

impl From<UsagePage> for UsagePageResponse {
    fn from(page: UsagePage) -> Self {
        Self {
            items: page.items.into_iter().map(Into::into).collect(),
            page: page.page,
            page_size: page.page_size,
            total: page.total,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        application::llm::DataPlaneAuthMethod,
        domain::pricing::{Currency, ModelPricing},
    };

    fn timestamp(value: &str) -> OffsetDateTime {
        OffsetDateTime::parse(value, &Rfc3339).expect("valid test timestamp")
    }

    fn api_key() -> ApiKeyView {
        ApiKeyView {
            id: Uuid::nil(),
            label: "local development".to_owned(),
            prefix: "tq_sk_abcde".to_owned(),
            created_at: timestamp("2026-12-17T12:34:56Z"),
            expires_at: Some(timestamp("2027-01-01T00:00:00Z")),
            last_used_at: None,
            revoked_at: None,
        }
    }

    #[test]
    fn create_request_parses_only_rfc3339_expiry() {
        let request: CreateApiKeyRequest =
            serde_json::from_str(r#"{"label":"work","expires_at":"2027-01-01T00:00:00Z"}"#)
                .expect("valid request");
        let (label, expires_at) = request.into_parts().expect("valid expiry");
        assert_eq!(label, "work");
        assert_eq!(expires_at, Some(timestamp("2027-01-01T00:00:00Z")));

        let request: CreateApiKeyRequest =
            serde_json::from_str(r#"{"label":"work","expires_at":"tomorrow"}"#)
                .expect("timestamp syntax is checked during mapping");
        assert_eq!(
            request.into_parts().expect_err("invalid expiry"),
            LlmError::InvalidRequest
        );
        assert!(
            serde_json::from_str::<CreateApiKeyRequest>(
                r#"{"label":"work","user_id":"00000000-0000-0000-0000-000000000000"}"#
            )
            .is_err()
        );
    }

    #[test]
    fn account_models_expose_only_logical_name_and_limits() {
        let response =
            serde_json::to_value(AccountModelListResponse::from(vec![AccountModelView {
                id: Uuid::new_v4(),
                name: "chat-default".to_owned(),
                display_name: Some("默认对话".to_owned()),
                created_at: timestamp("2026-12-17T12:34:56Z"),
                max_context_tokens: 64_000,
                max_request_bytes: 1_048_576,
                pricing: ModelPricing {
                    currency: Currency::Cny,
                    input: 2_000_000,
                    output: 8_000_000,
                    cache_creation_input: 2_500_000,
                    cache_read_input: 200_000,
                },
            }]))
            .expect("serialize account models");
        let item = &response["items"][0];
        assert_eq!(item.as_object().expect("model object").len(), 5);
        assert_eq!(item["name"], "chat-default");
        assert_eq!(item["display_name"], "默认对话");
        assert_eq!(item["max_context_tokens"], 64_000);
        assert_eq!(item["max_request_bytes"], 1_048_576);
        assert_eq!(item["pricing"]["currency"], "CNY");
        assert_eq!(
            item["pricing"]["input_micros_per_million_tokens"],
            2_000_000
        );
        assert!(item.get("id").is_none());
        assert!(item.get("provider").is_none());
        assert!(item.get("channel").is_none());
        assert!(item.get("route").is_none());
        assert!(item.get("base_url").is_none());
    }

    #[test]
    fn quota_available_uses_checked_subtraction() {
        let quota = QuotaResponse::try_from(vec![BalanceView {
            currency: Currency::Cny,
            balance: 100,
            reserved: 30,
        }])
        .expect("valid quota");
        assert_eq!(quota.accounts[0].currency, CurrencyDto::Cny);
        assert_eq!(quota.accounts[0].balance_micros, 100);
        assert_eq!(quota.accounts[0].reserved_micros, 30);
        assert_eq!(quota.accounts[0].available_micros, 70);

        assert_eq!(
            QuotaResponse::try_from(vec![BalanceView {
                currency: Currency::Cny,
                balance: i64::MIN,
                reserved: 1,
            }])
            .expect_err("overflow is a storage failure"),
            LlmError::StoreUnavailable
        );
    }

    #[test]
    fn api_key_metadata_never_serializes_hash_or_secret() {
        let metadata = serde_json::to_value(ApiKeyListResponse::from(vec![api_key()]))
            .expect("serialize API key list");
        let item = &metadata["items"][0];
        assert_eq!(item["created_at"], "2026-12-17T12:34:56Z");
        assert_eq!(item["expires_at"], "2027-01-01T00:00:00Z");
        assert!(item.get("hash").is_none());
        assert!(item.get("token_hash").is_none());
        assert!(item.get("secret").is_none());

        let created = serde_json::to_value(CreateApiKeyResponse::from(CreatedApiKey {
            metadata: api_key(),
            secret: "tq_sk_test-only-secret".to_owned(),
        }))
        .expect("serialize created API key");
        assert_eq!(created["secret"], "tq_sk_test-only-secret");
        assert!(created["api_key"].get("hash").is_none());
        assert!(created["api_key"].get("token_hash").is_none());
        assert!(created["api_key"].get("secret").is_none());
    }

    #[test]
    fn usage_page_maps_every_application_field() {
        let usage = UsageView {
            id: Uuid::nil(),
            request_id: "request-1".to_owned(),
            auth_method: DataPlaneAuthMethod::ApiKey,
            logical_model: "model-a".to_owned(),
            status: "succeeded".to_owned(),
            error_code: None,
            max_tokens: 25,
            currency: Currency::Cny,
            pricing: ModelPricing {
                currency: Currency::Cny,
                input: 2_000_000,
                output: 8_000_000,
                cache_creation_input: 2_500_000,
                cache_read_input: 200_000,
            },
            reserved_micros: 400,
            charged_micros: Some(200),
            charge_basis: Some("usage".to_owned()),
            usage: TokenUsage {
                input: Some(10),
                output: Some(5),
                cache_creation_input: Some(2),
                cache_read_input: None,
            },
            usage_source: "provider".to_owned(),
            created_at: timestamp("2026-12-17T12:34:56Z"),
            first_byte_at: Some(timestamp("2026-12-17T12:34:57Z")),
            ended_at: Some(timestamp("2026-12-17T12:34:58Z")),
            ttft_ms: Some(1_000),
            duration_ms: Some(2_000),
        };
        let response = serde_json::to_value(UsagePageResponse::from(UsagePage {
            items: vec![usage],
            page: 2,
            page_size: 20,
            total: 21,
        }))
        .expect("serialize usage page");

        assert_eq!(response["page"], 2);
        assert_eq!(response["page_size"], 20);
        assert_eq!(response["total"], 21);
        let item = &response["items"][0];
        assert_eq!(item.as_object().expect("usage object").len(), 19);
        assert_eq!(item["auth_method"], "api_key");
        assert_eq!(item["max_tokens"], 25);
        assert_eq!(item["currency"], "CNY");
        assert_eq!(item["pricing"]["currency"], "CNY");
        assert_eq!(
            item["pricing"]["output_micros_per_million_tokens"],
            8_000_000
        );
        assert_eq!(item["reserved_micros"], 400);
        assert_eq!(item["charged_micros"], 200);
        assert_eq!(item["charge_basis"], "usage");
        assert_eq!(item["usage"]["input_tokens"], 10);
        assert_eq!(item["usage"]["output_tokens"], 5);
        assert_eq!(item["usage"]["cache_creation_input_tokens"], 2);
        assert!(item["usage"]["cache_read_input_tokens"].is_null());
        assert_eq!(item["created_at"], "2026-12-17T12:34:56Z");
        assert_eq!(item["first_byte_at"], "2026-12-17T12:34:57Z");
        assert_eq!(item["ended_at"], "2026-12-17T12:34:58Z");
        assert_eq!(item["ttft_ms"], 1_000);
        assert_eq!(item["duration_ms"], 2_000);
    }
}
