use serde::{Deserialize, Serialize};
use utoipa::{IntoParams, ToSchema};
use uuid::Uuid;

use super::dto::{BalanceResponse, CurrencyDto, PricingDto, UserStatusDto, format_timestamp};
use crate::{
    application::llm::{
        BalanceView, DataPlaneAuthMethod, GroupMemberPage, GroupMemberQuery, GroupMemberView,
        GroupSource, GroupView, UsagePage, UsageView,
    },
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

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, ToSchema)]
#[serde(rename_all = "lowercase")]
pub(crate) enum GroupSourceDto {
    Idp,
    Local,
}

impl From<GroupSource> for GroupSourceDto {
    fn from(source: GroupSource) -> Self {
        match source {
            GroupSource::Idp => Self::Idp,
            GroupSource::Local => Self::Local,
        }
    }
}

#[derive(Debug, Serialize, ToSchema)]
pub(crate) struct GroupResponse {
    pub(crate) id: Uuid,
    pub(crate) name: String,
    pub(crate) source: GroupSourceDto,
    pub(crate) member_count: u64,
    pub(crate) model_ids: Vec<Uuid>,
    pub(crate) created_at: String,
    pub(crate) updated_at: String,
}

impl From<GroupView> for GroupResponse {
    fn from(group: GroupView) -> Self {
        Self {
            id: group.id,
            name: group.name,
            source: group.source.into(),
            member_count: group.member_count,
            model_ids: group.model_ids,
            created_at: format_timestamp(group.created_at),
            updated_at: format_timestamp(group.updated_at),
        }
    }
}

#[derive(Debug, Serialize, ToSchema)]
pub(crate) struct GroupListResponse {
    pub(crate) items: Vec<GroupResponse>,
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct CreateGroupRequest {
    pub(crate) name: String,
    #[serde(default)]
    pub(crate) tenant_id: Option<Uuid>,
}

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub(crate) struct ListGroupsParams {
    #[param(required = false)]
    pub(crate) tenant_id: Option<Uuid>,
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct UpdateGroupRequest {
    pub(crate) name: String,
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct UpdateGroupMembersRequest {
    pub(crate) user_ids: Vec<Uuid>,
}

#[derive(Debug, Serialize, ToSchema)]
pub(crate) struct GroupMemberResponse {
    pub(crate) id: Uuid,
    pub(crate) display_name: String,
    pub(crate) email: Option<String>,
    pub(crate) status: UserStatusDto,
}

impl From<GroupMemberView> for GroupMemberResponse {
    fn from(member: GroupMemberView) -> Self {
        Self {
            id: member.id,
            display_name: member.display_name,
            email: member.email,
            status: member.status.into(),
        }
    }
}

#[derive(Debug, Serialize, ToSchema)]
pub(crate) struct GroupMemberListResponse {
    pub(crate) items: Vec<GroupMemberResponse>,
    pub(crate) page: u64,
    pub(crate) page_size: u64,
    pub(crate) total: u64,
}

impl From<GroupMemberPage> for GroupMemberListResponse {
    fn from(page: GroupMemberPage) -> Self {
        Self {
            items: page.items.into_iter().map(Into::into).collect(),
            page: page.page,
            page_size: page.page_size,
            total: page.total,
        }
    }
}

const fn default_member_page() -> u64 {
    1
}

const fn default_member_page_size() -> u64 {
    20
}

#[derive(Debug, Deserialize, IntoParams, ToSchema)]
#[into_params(parameter_in = Query)]
#[serde(deny_unknown_fields)]
pub(crate) struct GroupMemberQueryParams {
    #[param(default = 1, minimum = 1)]
    #[serde(default = "default_member_page")]
    page: u64,
    #[param(default = 20, minimum = 1, maximum = 100)]
    #[serde(default = "default_member_page_size")]
    page_size: u64,
    #[param(required = false)]
    query: Option<String>,
}

impl From<GroupMemberQueryParams> for GroupMemberQuery {
    fn from(params: GroupMemberQueryParams) -> Self {
        Self {
            page: params.page,
            page_size: params.page_size,
            query: params.query,
        }
    }
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct UpdateGroupModelsRequest {
    pub(crate) model_ids: Vec<Uuid>,
}

#[derive(Debug, Serialize, ToSchema)]
pub(crate) struct AdminQuotaResponse {
    pub(crate) accounts: Vec<BalanceResponse>,
}

impl TryFrom<Vec<BalanceView>> for AdminQuotaResponse {
    type Error = crate::application::llm::LlmError;

    fn try_from(balances: Vec<BalanceView>) -> Result<Self, Self::Error> {
        Ok(Self {
            accounts: balances
                .into_iter()
                .map(BalanceResponse::try_from)
                .collect::<Result<Vec<_>, _>>()?,
        })
    }
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct AdjustQuotaRequest {
    pub(crate) operation_id: Uuid,
    pub(crate) currency: CurrencyDto,
    pub(crate) delta_micros: i64,
}

#[derive(Debug, Serialize, ToSchema)]
pub(crate) struct AdminUsageResponse {
    pub(crate) id: Uuid,
    pub(crate) request_id: String,
    pub(crate) auth_method: String,
    pub(crate) api_key_id: Option<Uuid>,
    pub(crate) logical_model: String,
    pub(crate) route_id: Option<Uuid>,
    pub(crate) channel_id: Option<Uuid>,
    pub(crate) matched_group_id: Option<Uuid>,
    pub(crate) matched_group_name: Option<String>,
    pub(crate) route_selection: Option<String>,
    pub(crate) route_priority: Option<u32>,
    pub(crate) status: String,
    pub(crate) error_code: Option<String>,
    pub(crate) max_tokens: i64,
    pub(crate) currency: CurrencyDto,
    pub(crate) pricing: PricingDto,
    pub(crate) reserved_micros: i64,
    pub(crate) charged_micros: Option<i64>,
    pub(crate) charge_basis: Option<String>,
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
            api_key_id: usage.api_key_id,
            logical_model: usage.logical_model,
            route_id: usage.route_id,
            channel_id: usage.channel_id,
            matched_group_id: usage.matched_group_id,
            matched_group_name: usage.matched_group_name,
            route_selection: usage.route_selection,
            route_priority: usage.route_priority,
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
