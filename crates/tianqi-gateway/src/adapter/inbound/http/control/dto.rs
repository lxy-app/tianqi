use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;
use utoipa::{IntoParams, ToSchema};
use uuid::Uuid;

use crate::application::{
    control::OverviewView,
    identity::{AuditEvent, AuditPage, AuditQuery, IdentityApplicationError, UserPage, UserQuery},
    llm::{BalanceView, LlmError},
};
use crate::domain::{
    identity::{ManagementRole, User, UserStatus},
    pricing::{Currency, ModelPricing},
};

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize, ToSchema)]
pub(crate) enum CurrencyDto {
    #[serde(rename = "CNY")]
    Cny,
    #[serde(rename = "USD")]
    Usd,
}

impl From<CurrencyDto> for Currency {
    fn from(currency: CurrencyDto) -> Self {
        match currency {
            CurrencyDto::Cny => Self::Cny,
            CurrencyDto::Usd => Self::Usd,
        }
    }
}

impl From<Currency> for CurrencyDto {
    fn from(currency: Currency) -> Self {
        match currency {
            Currency::Cny => Self::Cny,
            Currency::Usd => Self::Usd,
        }
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct PricingDto {
    pub(crate) currency: CurrencyDto,
    pub(crate) input_micros_per_million_tokens: i64,
    pub(crate) output_micros_per_million_tokens: i64,
    pub(crate) cache_creation_input_micros_per_million_tokens: i64,
    pub(crate) cache_read_input_micros_per_million_tokens: i64,
}

impl From<PricingDto> for ModelPricing {
    fn from(pricing: PricingDto) -> Self {
        Self {
            currency: pricing.currency.into(),
            input: pricing.input_micros_per_million_tokens,
            output: pricing.output_micros_per_million_tokens,
            cache_creation_input: pricing.cache_creation_input_micros_per_million_tokens,
            cache_read_input: pricing.cache_read_input_micros_per_million_tokens,
        }
    }
}

impl From<ModelPricing> for PricingDto {
    fn from(pricing: ModelPricing) -> Self {
        Self {
            currency: pricing.currency.into(),
            input_micros_per_million_tokens: pricing.input,
            output_micros_per_million_tokens: pricing.output,
            cache_creation_input_micros_per_million_tokens: pricing.cache_creation_input,
            cache_read_input_micros_per_million_tokens: pricing.cache_read_input,
        }
    }
}

#[derive(Clone, Copy, Debug, Serialize, ToSchema)]
pub(crate) struct BalanceResponse {
    pub(crate) currency: CurrencyDto,
    pub(crate) balance_micros: i64,
    pub(crate) reserved_micros: i64,
    pub(crate) available_micros: i64,
}

impl TryFrom<BalanceView> for BalanceResponse {
    type Error = LlmError;

    fn try_from(balance: BalanceView) -> Result<Self, Self::Error> {
        Ok(Self {
            currency: balance.currency.into(),
            balance_micros: balance.balance,
            reserved_micros: balance.reserved,
            available_micros: balance
                .balance
                .checked_sub(balance.reserved)
                .ok_or(LlmError::StoreUnavailable)?,
        })
    }
}

#[derive(Debug, Serialize, ToSchema)]
pub(crate) struct OverviewResponse {
    service: &'static str,
    version: &'static str,
    status: &'static str,
    ready: bool,
}

impl From<OverviewView> for OverviewResponse {
    fn from(view: OverviewView) -> Self {
        Self {
            service: view.service,
            version: view.version,
            status: view.status,
            ready: view.ready,
        }
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub(crate) enum ManagementRoleDto {
    PlatformAdmin,
    Auditor,
    Viewer,
}

impl From<ManagementRole> for ManagementRoleDto {
    fn from(role: ManagementRole) -> Self {
        match role {
            ManagementRole::PlatformAdmin => Self::PlatformAdmin,
            ManagementRole::Auditor => Self::Auditor,
            ManagementRole::Viewer => Self::Viewer,
        }
    }
}

impl From<ManagementRoleDto> for ManagementRole {
    fn from(role: ManagementRoleDto) -> Self {
        match role {
            ManagementRoleDto::PlatformAdmin => Self::PlatformAdmin,
            ManagementRoleDto::Auditor => Self::Auditor,
            ManagementRoleDto::Viewer => Self::Viewer,
        }
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub(crate) enum UserStatusDto {
    Active,
    Disabled,
}

impl From<UserStatus> for UserStatusDto {
    fn from(status: UserStatus) -> Self {
        match status {
            UserStatus::Active => Self::Active,
            UserStatus::Disabled => Self::Disabled,
        }
    }
}

impl From<UserStatusDto> for UserStatus {
    fn from(status: UserStatusDto) -> Self {
        match status {
            UserStatusDto::Active => Self::Active,
            UserStatusDto::Disabled => Self::Disabled,
        }
    }
}

#[derive(Debug, Serialize, ToSchema)]
pub(crate) struct UserResponse {
    id: Uuid,
    subject: String,
    email: Option<String>,
    display_name: String,
    source: String,
    tenant: String,
    status: UserStatusDto,
    roles: Vec<ManagementRoleDto>,
    groups: Vec<String>,
    last_login_at: Option<String>,
    session_count: u64,
}

impl From<User> for UserResponse {
    fn from(user: User) -> Self {
        Self {
            id: user.id,
            subject: user.subject,
            email: user.email,
            display_name: user.display_name,
            source: user.source,
            tenant: user.tenant,
            status: user.status.into(),
            roles: user.roles.into_iter().map(Into::into).collect(),
            groups: user.groups,
            last_login_at: user.last_login_at.map(format_timestamp),
            session_count: user.session_count,
        }
    }
}

#[derive(Debug, Serialize, ToSchema)]
pub(crate) struct UserListResponse {
    items: Vec<UserResponse>,
    page: u64,
    page_size: u64,
    total: u64,
}

impl From<UserPage> for UserListResponse {
    fn from(page: UserPage) -> Self {
        Self {
            items: page.items.into_iter().map(Into::into).collect(),
            page: page.page,
            page_size: page.page_size,
            total: page.total,
        }
    }
}

#[derive(Debug, Serialize, ToSchema)]
pub(crate) struct UserDetailResponse {
    user: UserResponse,
    audit_events: Vec<AuditEventResponse>,
}

impl From<(User, Vec<AuditEvent>)> for UserDetailResponse {
    fn from((user, audit_events): (User, Vec<AuditEvent>)) -> Self {
        Self {
            user: user.into(),
            audit_events: audit_events.into_iter().map(Into::into).collect(),
        }
    }
}

#[derive(Debug, Deserialize, ToSchema)]
pub(crate) struct UpdateStatusRequest {
    status: UserStatusDto,
}

#[derive(Debug, Deserialize, ToSchema)]
pub(crate) struct UpdateRolesRequest {
    roles: Vec<ManagementRoleDto>,
}

#[derive(Debug, Serialize, ToSchema)]
pub(crate) struct UserMutationResponse {
    user: UserResponse,
}

impl From<User> for UserMutationResponse {
    fn from(user: User) -> Self {
        Self { user: user.into() }
    }
}

impl UpdateStatusRequest {
    pub(crate) fn into_domain(self) -> UserStatus {
        self.status.into()
    }
}

impl UpdateRolesRequest {
    pub(crate) fn into_domain(self) -> BTreeSet<ManagementRole> {
        self.roles.into_iter().map(Into::into).collect()
    }
}

#[derive(Debug, Serialize, ToSchema)]
pub(crate) struct AuditEventResponse {
    id: Uuid,
    event_type: String,
    actor_user_id: Option<Uuid>,
    subject_user_id: Option<Uuid>,
    result: String,
    request_id: String,
    occurred_at: String,
    details: BTreeMap<String, serde_json::Value>,
}

impl From<AuditEvent> for AuditEventResponse {
    fn from(event: AuditEvent) -> Self {
        Self {
            id: event.id,
            event_type: event.event_type,
            actor_user_id: event.actor_user_id,
            subject_user_id: event.subject_user_id,
            result: event.result,
            request_id: event.request_id,
            occurred_at: format_timestamp(event.occurred_at),
            details: event.details,
        }
    }
}

#[derive(Debug, Serialize, ToSchema)]
pub(crate) struct AuditListResponse {
    items: Vec<AuditEventResponse>,
    page: u64,
    page_size: u64,
    total: u64,
}

impl From<AuditPage> for AuditListResponse {
    fn from(page: AuditPage) -> Self {
        Self {
            items: page.items.into_iter().map(Into::into).collect(),
            page: page.page,
            page_size: page.page_size,
            total: page.total,
        }
    }
}

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub(crate) struct ListUsersParams {
    #[param(default = 1, minimum = 1)]
    #[serde(default = "default_page")]
    page: u64,
    #[param(default = 20, minimum = 1, maximum = 100)]
    #[serde(default = "default_page_size")]
    page_size: u64,
    #[param(required = false)]
    query: Option<String>,
    #[param(required = false)]
    status: Option<UserStatusDto>,
    #[param(required = false)]
    tenant_id: Option<Uuid>,
}

impl TryFrom<ListUsersParams> for UserQuery {
    type Error = IdentityApplicationError;

    fn try_from(params: ListUsersParams) -> Result<Self, Self::Error> {
        if params.query.as_ref().is_some_and(|query| query.len() > 200) {
            return Err(IdentityApplicationError::InvalidQuery);
        }
        Ok(Self {
            page: params.page,
            page_size: params.page_size,
            query: params
                .query
                .map(|query| query.trim().to_owned())
                .filter(|query| !query.is_empty()),
            status: params.status.map(Into::into),
            tenant_id: params.tenant_id,
        })
    }
}

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub(crate) struct AuditQueryParams {
    #[param(default = 1, minimum = 1)]
    #[serde(default = "default_page")]
    page: u64,
    #[param(default = 20, minimum = 1, maximum = 100)]
    #[serde(default = "default_page_size")]
    page_size: u64,
    #[param(required = false)]
    user_id: Option<Uuid>,
    #[param(required = false)]
    actor_id: Option<Uuid>,
    #[param(required = false)]
    tenant_id: Option<Uuid>,
    #[param(required = false, value_type = String, format = DateTime)]
    from: Option<String>,
    #[param(required = false, value_type = String, format = DateTime)]
    to: Option<String>,
}

impl TryFrom<AuditQueryParams> for AuditQuery {
    type Error = IdentityApplicationError;

    fn try_from(params: AuditQueryParams) -> Result<Self, Self::Error> {
        let from = params.from.as_deref().map(parse_timestamp).transpose()?;
        let to = params.to.as_deref().map(parse_timestamp).transpose()?;
        Ok(Self {
            page: params.page,
            page_size: params.page_size,
            user_id: params.user_id,
            actor_id: params.actor_id,
            tenant_id: params.tenant_id,
            from,
            to,
        })
    }
}

const fn default_page() -> u64 {
    1
}

const fn default_page_size() -> u64 {
    20
}

fn parse_timestamp(value: &str) -> Result<OffsetDateTime, IdentityApplicationError> {
    OffsetDateTime::parse(value, &Rfc3339).map_err(|_| IdentityApplicationError::InvalidQuery)
}

pub(crate) fn format_timestamp(value: OffsetDateTime) -> String {
    value.format(&Rfc3339).unwrap_or_else(|_| value.to_string())
}
