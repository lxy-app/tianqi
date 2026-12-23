use std::{pin::Pin, time::Duration};

use async_trait::async_trait;
use futures_core::Stream;
use time::OffsetDateTime;
use uuid::Uuid;

use super::{
    AccountModelView, ApiKeyPolicyView, ApiKeyView, BalanceView, BeginMessage, BegunMessage,
    FinishMessage, GroupMemberPage, GroupMemberQuery, GroupView, InputMessage, LlmError,
    MessageResult, MessageTarget, NewApiKey, QuotaAdjustment, ThinkingConfig, ToolDefinition,
    UsageBreakdownPage, UsageBreakdownQuery, UsageListQuery, UsagePage, UsageSummary,
    UsageSummaryQuery, VerifiedAccessToken,
};
use crate::{
    application::asset::ChannelApiKey,
    domain::{identity::User, snapshot::RouteSelection},
};

#[async_trait]
pub(crate) trait AccessTokenVerifier: Send + Sync {
    async fn verify(&self, token: &str) -> Result<VerifiedAccessToken, LlmError>;
}

#[async_trait]
pub(crate) trait DataPlaneIdentityStore: Send + Sync {
    async fn api_key_user(
        &self,
        token_hash: [u8; 32],
    ) -> Result<Option<super::AuthenticatedApiKey>, LlmError>;

    async fn oidc_user(&self, issuer: &str, subject: &str) -> Result<Option<User>, LlmError>;

    async fn touch_api_key(&self, key_id: Uuid, at: OffsetDateTime) -> Result<(), LlmError>;
}

#[async_trait]
pub(crate) trait ApiKeyStore: Send + Sync {
    async fn list_api_keys(&self, user_id: Uuid) -> Result<Vec<ApiKeyView>, LlmError>;

    async fn available_route_groups(
        &self,
        user_id: Uuid,
    ) -> Result<Vec<super::ApiKeyRouteGroupView>, LlmError>;

    async fn create_api_key(&self, key: NewApiKey) -> Result<ApiKeyView, LlmError>;

    async fn revoke_api_key(
        &self,
        user_id: Uuid,
        key_id: Uuid,
        request_id: String,
    ) -> Result<bool, LlmError>;
}

#[async_trait]
pub(crate) trait MessageStore: Send + Sync {
    async fn begin_message(&self, begin: BeginMessage) -> Result<BegunMessage, LlmError>;

    async fn attach_message_target(&self, target: MessageTarget) -> Result<(), LlmError>;

    async fn finish_message(&self, finish: FinishMessage) -> Result<(), LlmError>;
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum ProviderErrorKind {
    Unauthorized,
    RateLimited,
    Rejected,
    Timeout,
    Unavailable,
    InvalidResponse,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct ProviderError {
    pub(crate) kind: ProviderErrorKind,
    /// False means no upstream request was sent. Everything else is treated as
    /// an unknown outcome and is never automatically replayed.
    pub(crate) before_send: bool,
}

impl ProviderError {
    pub(crate) const fn before_send(kind: ProviderErrorKind) -> Self {
        Self {
            kind,
            before_send: true,
        }
    }

    pub(crate) const fn after_send(kind: ProviderErrorKind) -> Self {
        Self {
            kind,
            before_send: false,
        }
    }
}

pub(crate) struct ResolvedMessageCredential {
    pub(crate) credential_id: Uuid,
    pub(crate) api_key: ChannelApiKey,
}

#[async_trait]
pub(crate) trait MessageCredentialResolver: Send + Sync {
    async fn resolve_message(
        &self,
        target: &RouteSelection,
    ) -> Result<ResolvedMessageCredential, LlmError>;
}

pub(crate) struct AnthropicRequest<'a> {
    pub(crate) target: &'a RouteSelection,
    pub(crate) logical_model: &'a str,
    pub(crate) credential: &'a ChannelApiKey,
    pub(crate) messages: &'a [InputMessage],
    pub(crate) system: Option<&'a str>,
    pub(crate) tools: &'a [ToolDefinition],
    pub(crate) thinking: Option<ThinkingConfig>,
    pub(crate) max_tokens: u32,
    pub(crate) stream: bool,
}

pub(crate) struct AnthropicStreamItem {
    pub(crate) event: super::MessageEvent,
}

pub(crate) type AnthropicStream =
    Pin<Box<dyn Stream<Item = Result<AnthropicStreamItem, ProviderError>> + Send>>;

pub(crate) enum AnthropicResponse {
    Complete(MessageResult),
    Stream(AnthropicStream),
}

#[async_trait]
pub(crate) trait AnthropicProvider: Send + Sync {
    async fn execute(
        &self,
        request: AnthropicRequest<'_>,
    ) -> Result<AnthropicResponse, ProviderError>;
}

#[async_trait]
pub(crate) trait GovernanceStore: Send + Sync {
    async fn account_models(
        &self,
        user_id: Uuid,
        route_group_id: Option<Uuid>,
    ) -> Result<Vec<AccountModelView>, LlmError>;
    async fn api_key_policy(&self, user_id: Uuid) -> Result<ApiKeyPolicyView, LlmError>;
    async fn tenant_api_keys_enabled(&self, tenant_id: Option<Uuid>) -> Result<bool, LlmError>;
    async fn set_tenant_api_keys_enabled(
        &self,
        actor_user_id: Uuid,
        tenant_id: Option<Uuid>,
        enabled: bool,
        request_id: String,
    ) -> Result<(), LlmError>;
    async fn set_user_api_keys_enabled(
        &self,
        actor_user_id: Uuid,
        target_user_id: Uuid,
        enabled: bool,
        request_id: String,
    ) -> Result<(), LlmError>;
    async fn list_groups(&self, tenant_id: Option<Uuid>) -> Result<Vec<GroupView>, LlmError>;
    async fn create_group(
        &self,
        actor_user_id: Uuid,
        tenant_id: Option<Uuid>,
        name: String,
        request_id: String,
    ) -> Result<GroupView, LlmError>;
    async fn update_group(
        &self,
        actor_user_id: Uuid,
        group_id: Uuid,
        name: String,
        request_id: String,
    ) -> Result<GroupView, LlmError>;
    async fn delete_group(
        &self,
        actor_user_id: Uuid,
        group_id: Uuid,
        request_id: String,
    ) -> Result<(), LlmError>;
    async fn group_members(
        &self,
        group_id: Uuid,
        query: GroupMemberQuery,
    ) -> Result<GroupMemberPage, LlmError>;
    async fn replace_group_members(
        &self,
        actor_user_id: Uuid,
        group_id: Uuid,
        user_ids: Vec<Uuid>,
        request_id: String,
    ) -> Result<GroupView, LlmError>;
    async fn replace_group_models(
        &self,
        actor_user_id: Uuid,
        group_id: Uuid,
        model_ids: Vec<Uuid>,
        request_id: String,
    ) -> Result<GroupView, LlmError>;
    async fn quota(&self, user_id: Uuid) -> Result<Vec<BalanceView>, LlmError>;
    async fn adjust_quota(&self, adjustment: QuotaAdjustment)
    -> Result<Vec<BalanceView>, LlmError>;
    /// One user's call page, newest first, narrowed by the optional filters.
    async fn usage(&self, query: UsageListQuery) -> Result<UsagePage, LlmError>;
    /// Aggregated totals and time buckets for the requested scope.
    async fn usage_summary(&self, query: UsageSummaryQuery) -> Result<UsageSummary, LlmError>;
    /// Paginated ranking of one dimension over the requested scope.
    async fn usage_breakdown(
        &self,
        query: UsageBreakdownQuery,
    ) -> Result<UsageBreakdownPage, LlmError>;
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct MessagesTimeouts {
    pub(crate) idle: Duration,
    pub(crate) total: Duration,
}
