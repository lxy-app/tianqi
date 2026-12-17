use serde::{Deserialize, Serialize};
use utoipa::{IntoParams, ToSchema};
use uuid::Uuid;

use super::dto::format_timestamp;
use crate::{
    application::llm::{DataPlaneAuthMethod, GroupView, QuotaView, UsagePage, UsageView},
    domain::quota::TokenUsage,
};

#[derive(Debug, Deserialize, Serialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct ApiKeyPolicyRequest {
    pub(crate) enabled: bool,
}

#[derive(Debug, Serialize, ToSchema)]
pub(crate) struct ApiKeyPolicyResponse {
    pub(crate) enabled: bool,
}

#[derive(Debug, Serialize, ToSchema)]
pub(crate) struct GroupResponse {
    pub(crate) id: Uuid,
    pub(crate) name: String,
    pub(crate) model_ids: Vec<Uuid>,
}

impl From<GroupView> for GroupResponse {
    fn from(group: GroupView) -> Self {
        Self {
            id: group.id,
            name: group.name,
            model_ids: group.model_ids,
        }
    }
}

#[derive(Debug, Serialize, ToSchema)]
pub(crate) struct GroupListResponse {
    pub(crate) items: Vec<GroupResponse>,
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct UpdateGroupModelsRequest {
    pub(crate) model_ids: Vec<Uuid>,
}

#[derive(Debug, Serialize, ToSchema)]
pub(crate) struct AdminQuotaResponse {
    pub(crate) balance_tokens: i64,
    pub(crate) reserved_tokens: i64,
    pub(crate) available_tokens: i64,
}

impl TryFrom<QuotaView> for AdminQuotaResponse {
    type Error = crate::application::llm::LlmError;

    fn try_from(quota: QuotaView) -> Result<Self, Self::Error> {
        Ok(Self {
            balance_tokens: quota.balance,
            reserved_tokens: quota.reserved,
            available_tokens: quota
                .balance
                .checked_sub(quota.reserved)
                .ok_or(crate::application::llm::LlmError::StoreUnavailable)?,
        })
    }
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct AdjustQuotaRequest {
    pub(crate) operation_id: Uuid,
    pub(crate) delta_tokens: i64,
}

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub(crate) struct UsageQueryParams {
    #[param(default = 1, minimum = 1)]
    #[serde(default = "default_page")]
    pub(crate) page: u64,
    #[param(default = 20, minimum = 1, maximum = 100)]
    #[serde(default = "default_page_size")]
    pub(crate) page_size: u64,
}

const fn default_page() -> u64 {
    1
}

const fn default_page_size() -> u64 {
    20
}

#[derive(Debug, Serialize, ToSchema)]
pub(crate) struct AdminUsageResponse {
    pub(crate) id: Uuid,
    pub(crate) request_id: String,
    pub(crate) auth_method: String,
    pub(crate) logical_model: String,
    pub(crate) status: String,
    pub(crate) error_code: Option<String>,
    pub(crate) reserved_tokens: i64,
    pub(crate) usage: AdminTokenUsageResponse,
    pub(crate) usage_source: String,
    pub(crate) created_at: String,
    pub(crate) first_byte_at: Option<String>,
    pub(crate) ended_at: Option<String>,
    pub(crate) ttft_ms: Option<u64>,
    pub(crate) duration_ms: Option<u64>,
}

#[derive(Debug, Serialize, ToSchema)]
pub(crate) struct AdminTokenUsageResponse {
    pub(crate) input_tokens: Option<i64>,
    pub(crate) output_tokens: Option<i64>,
    pub(crate) cache_creation_input_tokens: Option<i64>,
    pub(crate) cache_read_input_tokens: Option<i64>,
}

impl From<TokenUsage> for AdminTokenUsageResponse {
    fn from(usage: TokenUsage) -> Self {
        Self {
            input_tokens: usage.input,
            output_tokens: usage.output,
            cache_creation_input_tokens: usage.cache_creation_input,
            cache_read_input_tokens: usage.cache_read_input,
        }
    }
}

impl From<UsageView> for AdminUsageResponse {
    fn from(usage: UsageView) -> Self {
        Self {
            id: usage.id,
            request_id: usage.request_id,
            auth_method: match usage.auth_method {
                DataPlaneAuthMethod::Oidc => "oidc".to_owned(),
                DataPlaneAuthMethod::ApiKey => "api_key".to_owned(),
            },
            logical_model: usage.logical_model,
            status: usage.status,
            error_code: usage.error_code,
            reserved_tokens: usage.reserved_tokens,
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

#[derive(Debug, Serialize, ToSchema)]
pub(crate) struct AdminUsagePageResponse {
    pub(crate) items: Vec<AdminUsageResponse>,
    pub(crate) page: u64,
    pub(crate) page_size: u64,
    pub(crate) total: u64,
}

impl From<UsagePage> for AdminUsagePageResponse {
    fn from(page: UsagePage) -> Self {
        Self {
            items: page.items.into_iter().map(Into::into).collect(),
            page: page.page,
            page_size: page.page_size,
            total: page.total,
        }
    }
}
