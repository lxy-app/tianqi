use std::collections::BTreeSet;

use base64::{engine::general_purpose::STANDARD, read::DecoderReader};
use serde_json::Value;
use time::OffsetDateTime;
use uuid::Uuid;

use crate::domain::{
    identity::{User, UserStatus},
    pricing::{Currency, ModelPricing},
    quota::TokenUsage,
    snapshot::RouteSelectionKind,
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum DataPlaneAuthMethod {
    Oidc,
    ApiKey,
}

impl DataPlaneAuthMethod {
    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            Self::Oidc => "oidc",
            Self::ApiKey => "api_key",
        }
    }
}

#[derive(Clone, Debug)]
pub(crate) struct DataPlanePrincipal {
    pub(crate) user: User,
    pub(crate) method: DataPlaneAuthMethod,
    pub(crate) api_key_id: Option<Uuid>,
    pub(crate) api_key_route_group_id: Option<Uuid>,
}

#[derive(Clone, Debug)]
pub(crate) struct AuthenticatedApiKey {
    pub(crate) id: Uuid,
    pub(crate) route_group_id: Option<Uuid>,
    pub(crate) user: User,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct VerifiedAccessToken {
    pub(crate) issuer: String,
    pub(crate) subject: String,
}

#[derive(Clone, Debug)]
pub(crate) struct ApiKeyView {
    pub(crate) id: Uuid,
    pub(crate) label: String,
    pub(crate) prefix: String,
    pub(crate) created_at: OffsetDateTime,
    pub(crate) expires_at: Option<OffsetDateTime>,
    pub(crate) last_used_at: Option<OffsetDateTime>,
    pub(crate) revoked_at: Option<OffsetDateTime>,
    pub(crate) route_group: Option<ApiKeyRouteGroupView>,
    pub(crate) route_group_status: Option<ApiKeyRouteGroupStatus>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct ApiKeyRouteGroupView {
    pub(crate) id: Uuid,
    pub(crate) name: String,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum ApiKeyRouteGroupStatus {
    Active,
    MembershipRevoked,
    NoModelGrants,
}

#[derive(Clone, Debug)]
pub(crate) struct CreatedApiKey {
    pub(crate) metadata: ApiKeyView,
    pub(crate) secret: String,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum GroupSource {
    Idp,
    Local,
}

impl GroupSource {
    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            Self::Idp => "idp",
            Self::Local => "local",
        }
    }

    pub(crate) fn from_str(value: &str) -> Option<Self> {
        match value {
            "idp" => Some(Self::Idp),
            "local" => Some(Self::Local),
            _ => None,
        }
    }
}

#[derive(Clone, Debug)]
pub(crate) struct GroupView {
    pub(crate) id: Uuid,
    pub(crate) name: String,
    pub(crate) source: GroupSource,
    pub(crate) member_count: u64,
    pub(crate) model_ids: Vec<Uuid>,
    pub(crate) created_at: OffsetDateTime,
    pub(crate) updated_at: OffsetDateTime,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct GroupMemberView {
    pub(crate) id: Uuid,
    pub(crate) display_name: String,
    pub(crate) email: Option<String>,
    pub(crate) status: UserStatus,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct GroupMemberQuery {
    pub(crate) page: u64,
    pub(crate) page_size: u64,
    pub(crate) query: Option<String>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct GroupMemberPage {
    pub(crate) items: Vec<GroupMemberView>,
    pub(crate) page: u64,
    pub(crate) page_size: u64,
    pub(crate) total: u64,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct AccountModelView {
    pub(crate) id: Uuid,
    pub(crate) name: String,
    pub(crate) display_name: Option<String>,
    pub(crate) created_at: OffsetDateTime,
    pub(crate) max_context_tokens: u32,
    pub(crate) max_request_bytes: u32,
    pub(crate) pricing: ModelPricing,
}

pub(crate) const DEFAULT_MODEL_LIST_LIMIT: u32 = 20;
pub(crate) const MAX_MODEL_LIST_LIMIT: u32 = 1000;

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct AccountModelQuery {
    pub(crate) limit: u32,
    pub(crate) before_id: Option<String>,
    pub(crate) after_id: Option<String>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct AccountModelPage {
    pub(crate) items: Vec<AccountModelView>,
    pub(crate) has_more: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct ApiKeyPolicyView {
    pub(crate) tenant_enabled: bool,
    pub(crate) user_enabled: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct BalanceView {
    pub(crate) currency: Currency,
    pub(crate) balance: i64,
    pub(crate) reserved: i64,
}

#[derive(Clone, Debug)]
pub(crate) struct UsageView {
    pub(crate) id: Uuid,
    pub(crate) request_id: String,
    pub(crate) auth_method: DataPlaneAuthMethod,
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
    pub(crate) currency: Currency,
    pub(crate) pricing: ModelPricing,
    pub(crate) reserved_micros: i64,
    pub(crate) charged_micros: Option<i64>,
    pub(crate) charge_basis: Option<String>,
    pub(crate) usage: TokenUsage,
    pub(crate) usage_source: String,
    pub(crate) created_at: OffsetDateTime,
    pub(crate) first_byte_at: Option<OffsetDateTime>,
    pub(crate) ended_at: Option<OffsetDateTime>,
    pub(crate) ttft_ms: Option<u64>,
    pub(crate) duration_ms: Option<u64>,
}

#[derive(Clone, Debug)]
pub(crate) struct UsagePage {
    pub(crate) items: Vec<UsageView>,
    pub(crate) page: u64,
    pub(crate) page_size: u64,
    pub(crate) total: u64,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum MessageRole {
    User,
    Assistant,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct InputMessage {
    pub(crate) role: MessageRole,
    pub(crate) content: Vec<ContentBlock>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) enum ContentBlock {
    Text {
        text: String,
    },
    Thinking {
        thinking: String,
        signature: String,
    },
    RedactedThinking {
        data: String,
    },
    Image {
        media_type: ImageMediaType,
        data: String,
    },
    ToolUse {
        id: String,
        name: String,
        input: Value,
    },
    ToolResult {
        tool_use_id: String,
        content: String,
        is_error: bool,
    },
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum ImageMediaType {
    Jpeg,
    Png,
    Gif,
    Webp,
}

impl ImageMediaType {
    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            Self::Jpeg => "image/jpeg",
            Self::Png => "image/png",
            Self::Gif => "image/gif",
            Self::Webp => "image/webp",
        }
    }
}

pub(crate) fn is_valid_base64_image(data: &str) -> bool {
    if data.is_empty() {
        return false;
    }
    let mut decoder = DecoderReader::new(data.as_bytes(), &STANDARD);
    std::io::copy(&mut decoder, &mut std::io::sink()).is_ok()
}

#[cfg(test)]
mod image_tests {
    use super::*;

    #[test]
    fn base64_image_validation_is_canonical_and_bounded() {
        for valid in ["AA==", "AAA=", "AAAA"] {
            assert!(is_valid_base64_image(valid), "valid: {valid}");
        }
        for invalid in ["", "AA", "AA==\n", "AA-_", "AB==", "not base64", "===="] {
            assert!(!is_valid_base64_image(invalid), "invalid: {invalid:?}");
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct ToolDefinition {
    pub(crate) name: String,
    pub(crate) description: Option<String>,
    pub(crate) input_schema: Value,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum ThinkingConfig {
    Disabled,
    Enabled {
        budget_tokens: u32,
        display: ThinkingDisplay,
    },
}

impl ThinkingConfig {
    pub(crate) const fn is_enabled(self) -> bool {
        matches!(self, Self::Enabled { .. })
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) enum ThinkingDisplay {
    #[default]
    Summarized,
    Omitted,
}

impl ThinkingDisplay {
    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            Self::Summarized => "summarized",
            Self::Omitted => "omitted",
        }
    }
}

#[derive(Clone, Debug)]
pub(crate) struct MessageCommand {
    pub(crate) logical_model: String,
    pub(crate) messages: Vec<InputMessage>,
    pub(crate) system: Option<String>,
    pub(crate) tools: Vec<ToolDefinition>,
    pub(crate) thinking: Option<ThinkingConfig>,
    pub(crate) max_tokens: u32,
    pub(crate) stream: bool,
    pub(crate) request_bytes: usize,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) enum ResponseBlock {
    Text {
        text: String,
    },
    Thinking {
        thinking: String,
        signature: String,
    },
    RedactedThinking {
        data: String,
    },
    ToolUse {
        id: String,
        name: String,
        input: Value,
    },
}

#[derive(Clone, Debug)]
pub(crate) struct MessageResult {
    pub(crate) id: String,
    pub(crate) logical_model: String,
    pub(crate) content: Vec<ResponseBlock>,
    pub(crate) stop_reason: Option<String>,
    pub(crate) stop_sequence: Option<String>,
    pub(crate) usage: TokenUsage,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) enum BlockStart {
    Text,
    Thinking { thinking: String, signature: String },
    RedactedThinking { data: String },
    ToolUse { id: String, name: String },
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) enum BlockDelta {
    Text { text: String },
    Thinking { thinking: String },
    Signature { signature: String },
    InputJson { partial_json: String },
}

#[derive(Clone, Debug)]
pub(crate) enum MessageEvent {
    MessageStart {
        id: String,
        usage: TokenUsage,
    },
    ContentBlockStart {
        index: u32,
        start: BlockStart,
    },
    ContentBlockDelta {
        index: u32,
        delta: BlockDelta,
    },
    ContentBlockStop {
        index: u32,
    },
    MessageDelta {
        stop_reason: Option<String>,
        stop_sequence: Option<String>,
        usage: TokenUsage,
    },
    MessageStop,
    Ping,
}

#[derive(Clone, Debug)]
pub(crate) struct BeginMessage {
    pub(crate) request_id: String,
    pub(crate) user_id: Uuid,
    pub(crate) auth_method: DataPlaneAuthMethod,
    pub(crate) api_key_id: Option<Uuid>,
    pub(crate) api_key_route_group_id: Option<Uuid>,
    pub(crate) model_id: Uuid,
    pub(crate) logical_model: String,
    pub(crate) max_tokens: i64,
    pub(crate) pricing: ModelPricing,
    pub(crate) reserved_micros: i64,
    pub(crate) created_at: OffsetDateTime,
}

#[derive(Clone, Debug)]
pub(crate) struct BegunMessage {
    pub(crate) call_id: Uuid,
    pub(crate) authorized_group_ids: BTreeSet<Uuid>,
}

#[derive(Clone, Debug)]
pub(crate) struct MessageTarget {
    pub(crate) call_id: Uuid,
    pub(crate) route_id: Uuid,
    pub(crate) snapshot_revision: u64,
    pub(crate) channel_id: Uuid,
    pub(crate) channel_model_id: Uuid,
    pub(crate) credential_id: Uuid,
    pub(crate) upstream_started_at: OffsetDateTime,
    pub(crate) matched_group_id: Option<Uuid>,
    pub(crate) route_selection: RouteSelectionKind,
    pub(crate) route_priority: Option<u32>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum MessageTerminalStatus {
    Succeeded,
    Failed,
    Incomplete,
    Unknown,
}

impl MessageTerminalStatus {
    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            Self::Succeeded => "succeeded",
            Self::Failed => "failed",
            Self::Incomplete => "incomplete",
            Self::Unknown => "unknown",
        }
    }
}

#[derive(Clone, Debug)]
pub(crate) struct FinishMessage {
    pub(crate) call_id: Uuid,
    pub(crate) status: MessageTerminalStatus,
    pub(crate) error_code: Option<&'static str>,
    pub(crate) usage: TokenUsage,
    pub(crate) first_byte_at: Option<OffsetDateTime>,
    pub(crate) ended_at: OffsetDateTime,
    pub(crate) ttft_ms: Option<u64>,
    pub(crate) duration_ms: Option<u64>,
}

impl FinishMessage {
    /// Missing usage is charged at the reserved maximum only when the call
    /// completed, or was interrupted after output had been delivered to the
    /// caller. Failed calls and calls that delivered nothing are released.
    pub(crate) fn charge_reserved_when_usage_missing(&self) -> bool {
        matches!(self.status, MessageTerminalStatus::Succeeded)
            || (matches!(self.status, MessageTerminalStatus::Incomplete)
                && self.first_byte_at.is_some())
    }
}

#[derive(Clone, Debug)]
pub(crate) struct NewApiKey {
    pub(crate) user_id: Uuid,
    pub(crate) label: String,
    pub(crate) prefix: String,
    pub(crate) token_hash: [u8; 32],
    pub(crate) created_at: OffsetDateTime,
    pub(crate) expires_at: Option<OffsetDateTime>,
    pub(crate) request_id: String,
    pub(crate) route_group_id: Option<Uuid>,
}

#[derive(Clone, Debug)]
pub(crate) struct QuotaAdjustment {
    pub(crate) actor_user_id: Uuid,
    pub(crate) target_user_id: Uuid,
    pub(crate) operation_id: Uuid,
    pub(crate) currency: Currency,
    pub(crate) delta_micros: i64,
    pub(crate) request_id: String,
    pub(crate) created_at: OffsetDateTime,
}
