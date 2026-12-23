use serde::{Deserialize, Serialize};
use utoipa::{IntoParams, ToSchema};

use super::super::control::dto::format_timestamp;
use crate::{
    application::llm::{
        AccountModelPage, AccountModelQuery, AccountModelView, ContentBlock,
        DEFAULT_MODEL_LIST_LIMIT, ImageMediaType, InputMessage, MessageCommand, MessageResult,
        MessageRole, ResponseBlock, ThinkingConfig, ThinkingDisplay, ToolDefinition,
        is_valid_base64_image,
    },
    domain::quota::TokenUsage,
};

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
#[serde(deny_unknown_fields)]
pub(crate) struct ModelListQueryParams {
    #[param(default = 20, minimum = 1, maximum = 1000)]
    #[serde(default = "default_model_list_limit")]
    limit: u32,
    before_id: Option<String>,
    after_id: Option<String>,
}

impl From<ModelListQueryParams> for AccountModelQuery {
    fn from(query: ModelListQueryParams) -> Self {
        Self {
            limit: query.limit,
            before_id: query.before_id,
            after_id: query.after_id,
        }
    }
}

const fn default_model_list_limit() -> u32 {
    DEFAULT_MODEL_LIST_LIMIT
}

#[derive(Debug, Serialize, ToSchema)]
pub(crate) struct AnthropicModelResponse {
    #[serde(rename = "type")]
    kind: &'static str,
    id: String,
    display_name: String,
    created_at: String,
    context_window: u32,
}

impl From<AccountModelView> for AnthropicModelResponse {
    fn from(model: AccountModelView) -> Self {
        let id = model.name;
        Self {
            kind: "model",
            display_name: model.display_name.unwrap_or_else(|| id.clone()),
            id,
            created_at: format_timestamp(model.created_at),
            context_window: model.max_context_tokens,
        }
    }
}

#[derive(Debug, Serialize, ToSchema)]
pub(crate) struct AnthropicModelListResponse {
    data: Vec<AnthropicModelResponse>,
    has_more: bool,
    first_id: Option<String>,
    last_id: Option<String>,
}

impl From<AccountModelPage> for AnthropicModelListResponse {
    fn from(page: AccountModelPage) -> Self {
        let first_id = page.items.first().map(|model| model.name.clone());
        let last_id = page.items.last().map(|model| model.name.clone());
        Self {
            data: page.items.into_iter().map(Into::into).collect(),
            has_more: page.has_more,
            first_id,
            last_id,
        }
    }
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct MessagesRequest {
    pub(crate) model: String,
    pub(crate) messages: Vec<MessageInput>,
    pub(crate) system: Option<TextInput>,
    pub(crate) max_tokens: u32,
    #[serde(default)]
    pub(crate) stream: bool,
    #[serde(default)]
    pub(crate) tools: Vec<ToolInput>,
    #[serde(default)]
    pub(crate) thinking: Option<ThinkingInput>,
    /// DSH sends this beta with Extended Thinking. Only
    /// `interleaved-thinking-2025-05-14` is accepted; it is not forwarded.
    #[allow(dead_code)]
    #[serde(default)]
    pub(crate) betas: Vec<AnthropicBetaInput>,
}

#[derive(Debug, Deserialize, ToSchema)]
pub(crate) enum AnthropicBetaInput {
    #[serde(rename = "interleaved-thinking-2025-05-14")]
    InterleavedThinking,
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub(crate) enum ThinkingInput {
    Disabled,
    Enabled {
        budget_tokens: u32,
        #[serde(default)]
        display: ThinkingDisplayInput,
    },
}

#[derive(Clone, Copy, Debug, Default, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub(crate) enum ThinkingDisplayInput {
    #[default]
    Summarized,
    Omitted,
}

impl From<ThinkingInput> for ThinkingConfig {
    fn from(thinking: ThinkingInput) -> Self {
        match thinking {
            ThinkingInput::Disabled => Self::Disabled,
            ThinkingInput::Enabled {
                budget_tokens,
                display,
            } => Self::Enabled {
                budget_tokens,
                display: match display {
                    ThinkingDisplayInput::Summarized => ThinkingDisplay::Summarized,
                    ThinkingDisplayInput::Omitted => ThinkingDisplay::Omitted,
                },
            },
        }
    }
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct MessageInput {
    pub(crate) role: MessageRoleDto,
    pub(crate) content: MessageContentInput,
}

#[derive(Clone, Copy, Debug, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub(crate) enum MessageRoleDto {
    User,
    Assistant,
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(untagged)]
pub(crate) enum TextInput {
    Text(String),
    Blocks(Vec<TextBlockInput>),
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct TextBlockInput {
    #[serde(rename = "type")]
    pub(crate) kind: TextBlockType,
    pub(crate) text: String,
    /// Accepted for Anthropic prompt-cache compatibility; the gateway does not
    /// forward cache markers to upstream.
    #[allow(dead_code)]
    #[serde(default)]
    pub(crate) cache_control: Option<serde_json::Value>,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub(crate) enum TextBlockType {
    Text,
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(untagged)]
pub(crate) enum MessageContentInput {
    Text(String),
    Blocks(Vec<MessageBlockInput>),
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(tag = "type", deny_unknown_fields)]
pub(crate) enum MessageBlockInput {
    #[serde(rename = "text")]
    Text {
        text: String,
        #[allow(dead_code)]
        #[serde(default)]
        cache_control: Option<serde_json::Value>,
    },
    #[serde(rename = "image")]
    Image {
        source: ImageSourceInput,
        #[allow(dead_code)]
        #[serde(default)]
        cache_control: Option<serde_json::Value>,
    },
    #[serde(rename = "tool_use")]
    ToolUse {
        id: String,
        name: String,
        input: serde_json::Value,
        #[allow(dead_code)]
        #[serde(default)]
        cache_control: Option<serde_json::Value>,
    },
    #[serde(rename = "thinking")]
    Thinking { thinking: String, signature: String },
    #[serde(rename = "redacted_thinking")]
    RedactedThinking { data: String },
    #[serde(rename = "tool_result")]
    ToolResult {
        tool_use_id: String,
        content: ToolResultContentInput,
        #[serde(default)]
        is_error: Option<bool>,
        #[allow(dead_code)]
        #[serde(default)]
        cache_control: Option<serde_json::Value>,
    },
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct ImageSourceInput {
    #[serde(rename = "type")]
    pub(crate) kind: ImageSourceType,
    pub(crate) media_type: ImageMediaTypeInput,
    pub(crate) data: String,
}

#[derive(Clone, Copy, Debug, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub(crate) enum ImageSourceType {
    Base64,
}

#[derive(Clone, Copy, Debug, Deserialize, ToSchema)]
pub(crate) enum ImageMediaTypeInput {
    #[serde(rename = "image/jpeg")]
    Jpeg,
    #[serde(rename = "image/png")]
    Png,
    #[serde(rename = "image/gif")]
    Gif,
    #[serde(rename = "image/webp")]
    Webp,
}

impl From<ImageMediaTypeInput> for ImageMediaType {
    fn from(media_type: ImageMediaTypeInput) -> Self {
        match media_type {
            ImageMediaTypeInput::Jpeg => Self::Jpeg,
            ImageMediaTypeInput::Png => Self::Png,
            ImageMediaTypeInput::Gif => Self::Gif,
            ImageMediaTypeInput::Webp => Self::Webp,
        }
    }
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(untagged)]
pub(crate) enum ToolResultContentInput {
    Text(String),
    Blocks(Vec<TextBlockInput>),
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct ToolInput {
    pub(crate) name: String,
    #[serde(default)]
    pub(crate) description: Option<String>,
    pub(crate) input_schema: serde_json::Value,
    #[allow(dead_code)]
    #[serde(default)]
    pub(crate) cache_control: Option<serde_json::Value>,
    /// Accepted because DSH sends it with tool definitions; the gateway does
    /// not yet enable fine-grained tool-input streaming.
    #[allow(dead_code)]
    #[serde(default)]
    pub(crate) eager_input_streaming: Option<bool>,
    #[allow(dead_code)]
    #[serde(default)]
    pub(crate) strict: Option<bool>,
}

impl MessagesRequest {
    pub(crate) fn try_into_command(self, request_bytes: usize) -> Result<MessageCommand, ()> {
        if self.model.is_empty() || self.messages.is_empty() || self.messages.len() > 100 {
            return Err(());
        }
        let mut messages = Vec::with_capacity(self.messages.len());
        for message in self.messages {
            let role = match message.role {
                MessageRoleDto::User => MessageRole::User,
                MessageRoleDto::Assistant => MessageRole::Assistant,
            };
            let content = match message.content {
                MessageContentInput::Text(text) => {
                    if text.is_empty() {
                        return Err(());
                    }
                    vec![ContentBlock::Text { text }]
                }
                MessageContentInput::Blocks(blocks) if !blocks.is_empty() => blocks
                    .into_iter()
                    .map(convert_message_block)
                    .collect::<Result<Vec<_>, ()>>()?,
                MessageContentInput::Blocks(_) => return Err(()),
            };
            if content.is_empty()
                || (role == MessageRole::Assistant
                    && content.iter().any(|block| {
                        matches!(
                            block,
                            ContentBlock::Image { .. } | ContentBlock::ToolResult { .. }
                        )
                    }))
                || (role == MessageRole::User
                    && content.iter().any(|block| {
                        matches!(
                            block,
                            ContentBlock::Thinking { .. }
                                | ContentBlock::RedactedThinking { .. }
                                | ContentBlock::ToolUse { .. }
                        )
                    }))
            {
                return Err(());
            }
            messages.push(InputMessage { role, content });
        }
        let system = self.system.map(flatten_text).transpose()?;
        let mut names = std::collections::BTreeSet::new();
        let tools = self
            .tools
            .into_iter()
            .map(|tool| {
                let tool = tool.into_definition()?;
                names.insert(tool.name.clone()).then_some(tool).ok_or(())
            })
            .collect::<Result<Vec<_>, ()>>()?;
        Ok(MessageCommand {
            logical_model: self.model,
            messages,
            system,
            tools,
            thinking: self.thinking.map(Into::into),
            max_tokens: self.max_tokens,
            stream: self.stream,
            request_bytes,
        })
    }
}

fn convert_message_block(block: MessageBlockInput) -> Result<ContentBlock, ()> {
    match block {
        MessageBlockInput::Text {
            text,
            cache_control: _,
        } => {
            if text.is_empty() {
                Err(())
            } else {
                Ok(ContentBlock::Text { text })
            }
        }
        MessageBlockInput::Image {
            source,
            cache_control: _,
        } => {
            let ImageSourceType::Base64 = source.kind;
            if !is_valid_base64_image(&source.data) {
                return Err(());
            }
            Ok(ContentBlock::Image {
                media_type: source.media_type.into(),
                data: source.data,
            })
        }
        MessageBlockInput::ToolUse {
            id,
            name,
            input,
            cache_control: _,
        } => {
            if id.is_empty() || name.is_empty() || !input.is_object() {
                Err(())
            } else {
                Ok(ContentBlock::ToolUse { id, name, input })
            }
        }
        MessageBlockInput::Thinking {
            thinking,
            signature,
        } => {
            if signature.is_empty() {
                Err(())
            } else {
                Ok(ContentBlock::Thinking {
                    thinking,
                    signature,
                })
            }
        }
        MessageBlockInput::RedactedThinking { data } => {
            if data.is_empty() {
                Err(())
            } else {
                Ok(ContentBlock::RedactedThinking { data })
            }
        }
        MessageBlockInput::ToolResult {
            tool_use_id,
            content,
            is_error,
            cache_control: _,
        } => {
            if tool_use_id.is_empty() {
                return Err(());
            }
            Ok(ContentBlock::ToolResult {
                tool_use_id,
                content: flatten_tool_result_content(content)?,
                is_error: is_error.unwrap_or(false),
            })
        }
    }
}

impl ToolInput {
    fn into_definition(self) -> Result<ToolDefinition, ()> {
        let ToolInput {
            name,
            description,
            input_schema,
            cache_control: _,
            eager_input_streaming: _,
            strict: _,
        } = self;
        if name.is_empty()
            || name.chars().count() > 128
            || name.chars().any(char::is_control)
            || !input_schema.is_object()
        {
            return Err(());
        }
        Ok(ToolDefinition {
            name,
            description,
            input_schema,
        })
    }
}

fn flatten_text(input: TextInput) -> Result<String, ()> {
    let text = match input {
        TextInput::Text(text) => text,
        TextInput::Blocks(blocks) if !blocks.is_empty() => blocks
            .into_iter()
            .map(|block| {
                let TextBlockInput {
                    kind,
                    text,
                    cache_control: _,
                } = block;
                match kind {
                    TextBlockType::Text => text,
                }
            })
            .collect::<String>(),
        TextInput::Blocks(_) => return Err(()),
    };
    if text.is_empty() { Err(()) } else { Ok(text) }
}

fn flatten_tool_result_content(input: ToolResultContentInput) -> Result<String, ()> {
    match input {
        ToolResultContentInput::Text(text) => Ok(text),
        ToolResultContentInput::Blocks(blocks) if !blocks.is_empty() => {
            let mut content = String::new();
            for (index, block) in blocks.into_iter().enumerate() {
                let TextBlockInput {
                    kind,
                    text,
                    cache_control: _,
                } = block;
                let TextBlockType::Text = kind;
                if index > 0 {
                    content.push('\n');
                }
                content.push_str(&text);
            }
            Ok(content)
        }
        ToolResultContentInput::Blocks(_) => Err(()),
    }
}

#[cfg(test)]
mod request_tests {
    use super::*;

    #[test]
    fn text_request_accepts_string_and_block_content() {
        let request: MessagesRequest = serde_json::from_value(serde_json::json!({
            "model":"chat-default",
            "messages":[
                {"role":"user","content":[{"type":"text","text":"hello "},{"type":"text","text":"world"}]},
                {"role":"assistant","content":"previous"}
            ],
            "system":"concise",
            "max_tokens":64,
            "stream":true
        }))
        .expect("supported text request");
        let command = request.try_into_command(1024).expect("command");
        assert_eq!(
            command.messages[0].content,
            vec![
                ContentBlock::Text {
                    text: "hello ".to_owned()
                },
                ContentBlock::Text {
                    text: "world".to_owned()
                }
            ]
        );
        assert_eq!(command.system.as_deref(), Some("concise"));
        assert!(command.stream);
        assert!(
            serde_json::from_value::<MessagesRequest>(serde_json::json!({
                "model":"chat-default",
                "messages":[{"role":"user","content":"hello"}],
                "max_tokens":64,
                "unexpected":true
            }))
            .is_err()
        );
    }

    #[test]
    fn tool_request_accepts_dsh_blocks_and_compatibility_fields() {
        let request: MessagesRequest = serde_json::from_value(serde_json::json!({
            "model":"chat-default",
            "messages":[
                {"role":"user","content":[
                    {"type":"text","text":"hello","cache_control":{"type":"ephemeral"}}
                ]},
                {"role":"assistant","content":[
                    {"type":"tool_use","id":"call-1","name":"bash",
                     "input":{"command":"pwd"}}
                ]},
                {"role":"user","content":[
                    {"type":"tool_result","tool_use_id":"call-1",
                     "content":"/tmp","is_error":false,
                     "cache_control":{"type":"ephemeral"}}
                ]}
            ],
            "system":[{"type":"text","text":"be concise","cache_control":{"type":"ephemeral"}}],
            "max_tokens":64,
            "stream":true,
            "tools":[{
                "name":"bash",
                "description":"run a command",
                "input_schema":{"type":"object","properties":{"command":{"type":"string"}}},
                "eager_input_streaming":true,
                "cache_control":{"type":"ephemeral"}
            }]
        }))
        .expect("tool request");
        let command = request.try_into_command(2048).expect("command");
        assert_eq!(command.system.as_deref(), Some("be concise"));
        assert_eq!(command.tools.len(), 1);
        assert_eq!(command.tools[0].name, "bash");
        assert_eq!(
            command.messages[1].content,
            vec![ContentBlock::ToolUse {
                id: "call-1".to_owned(),
                name: "bash".to_owned(),
                input: serde_json::json!({"command":"pwd"}),
            }]
        );
        assert_eq!(
            command.messages[2].content,
            vec![ContentBlock::ToolResult {
                tool_use_id: "call-1".to_owned(),
                content: "/tmp".to_owned(),
                is_error: false,
            }]
        );
    }

    #[test]
    fn dsh_high_thinking_and_signed_history_are_preserved() {
        let request: MessagesRequest = serde_json::from_value(serde_json::json!({
            "model":"chat-default",
            "messages":[
                {"role":"user","content":"hello"},
                {"role":"assistant","content":[
                    {"type":"thinking","thinking":"considering","signature":"signed"},
                    {"type":"redacted_thinking","data":"opaque"},
                    {"type":"text","text":"answer"}
                ]},
                {"role":"user","content":"continue"}
            ],
            "max_tokens":4096,
            "stream":true,
            "thinking":{"type":"enabled","budget_tokens":3072,"display":"summarized"},
            "betas":["interleaved-thinking-2025-05-14"]
        }))
        .expect("DSH high-thinking request");
        let command = request.try_into_command(2048).expect("command");
        assert_eq!(
            command.thinking,
            Some(ThinkingConfig::Enabled {
                budget_tokens: 3072,
                display: ThinkingDisplay::Summarized,
            })
        );
        assert_eq!(
            command.messages[1].content[..2],
            [
                ContentBlock::Thinking {
                    thinking: "considering".to_owned(),
                    signature: "signed".to_owned(),
                },
                ContentBlock::RedactedThinking {
                    data: "opaque".to_owned(),
                },
            ]
        );

        let disabled: MessagesRequest = serde_json::from_value(serde_json::json!({
            "model":"chat-default",
            "messages":[{"role":"user","content":"hello"}],
            "max_tokens":2048,
            "thinking":{"type":"disabled"}
        }))
        .expect("disabled thinking");
        assert_eq!(
            disabled.try_into_command(256).expect("command").thinking,
            Some(ThinkingConfig::Disabled)
        );
    }

    #[test]
    fn image_request_accepts_supported_base64_media_types() {
        for (media_type, expected) in [
            ("image/jpeg", ImageMediaType::Jpeg),
            ("image/png", ImageMediaType::Png),
            ("image/gif", ImageMediaType::Gif),
            ("image/webp", ImageMediaType::Webp),
        ] {
            let request: MessagesRequest = serde_json::from_value(serde_json::json!({
                "model":"chat-default",
                "messages":[{"role":"user","content":[
                    {"type":"image","source":{
                        "type":"base64","media_type":media_type,"data":"AA=="
                    },"cache_control":{"type":"ephemeral"}},
                    {"type":"text","text":"describe this image"}
                ]}],
                "max_tokens":64
            }))
            .expect("supported image request");
            let command = request.try_into_command(2048).expect("command");
            assert_eq!(
                command.messages[0].content,
                vec![
                    ContentBlock::Image {
                        media_type: expected,
                        data: "AA==".to_owned(),
                    },
                    ContentBlock::Text {
                        text: "describe this image".to_owned(),
                    },
                ]
            );
        }
    }

    #[test]
    fn requests_reject_unsupported_blocks_and_unknown_fields() {
        for value in [
            serde_json::json!({
                "model":"chat-default",
                "messages":[{"role":"user","content":[
                    {"type":"image","source":{"type":"url","url":"https://example.com/image.png"}}
                ]}],
                "max_tokens":64
            }),
            serde_json::json!({
                "model":"chat-default",
                "messages":[{"role":"user","content":[
                    {"type":"image","source":{"type":"base64","media_type":"image/svg+xml","data":"AA=="}}
                ]}],
                "max_tokens":64
            }),
            serde_json::json!({
                "model":"chat-default",
                "messages":[{"role":"user","content":[
                    {"type":"image","source":{"type":"base64","media_type":"image/png","data":"not base64"}}
                ]}],
                "max_tokens":64
            }),
            serde_json::json!({
                "model":"chat-default",
                "messages":[{"role":"assistant","content":[
                    {"type":"image","source":{"type":"base64","media_type":"image/png","data":"AA=="}}
                ]}],
                "max_tokens":64
            }),
            serde_json::json!({
                "model":"chat-default",
                "messages":[{"role":"user","content":[
                    {"type":"tool_result","tool_use_id":"call-1","content":[
                        {"type":"image","source":{"type":"base64","media_type":"image/png","data":"AA=="}}
                    ]}
                ]}],
                "max_tokens":64
            }),
            serde_json::json!({
                "model":"chat-default",
                "messages":[{"role":"user","content":[
                    {"type":"text","text":"hello","unexpected":true}
                ]}],
                "max_tokens":64
            }),
            serde_json::json!({
                "model":"chat-default",
                "messages":[{"role":"assistant","content":[
                    {"type":"tool_result","tool_use_id":"call-1","content":"result"}
                ]}],
                "max_tokens":64
            }),
            serde_json::json!({
                "model":"chat-default",
                "messages":[{"role":"user","content":"hello"}],
                "max_tokens":64,
                "tool_choice":{"type":"auto"}
            }),
            serde_json::json!({
                "model":"chat-default",
                "messages":[{"role":"user","content":[
                    {"type":"thinking","thinking":"not valid here","signature":"signed"}
                ]}],
                "max_tokens":64
            }),
            serde_json::json!({
                "model":"chat-default",
                "messages":[{"role":"assistant","content":[
                    {"type":"thinking","thinking":"missing signature","signature":""}
                ]}],
                "max_tokens":64
            }),
            serde_json::json!({
                "model":"chat-default",
                "messages":[{"role":"user","content":"hello"}],
                "max_tokens":64,
                "thinking":{"type":"adaptive"}
            }),
            serde_json::json!({
                "model":"chat-default",
                "messages":[{"role":"user","content":"hello"}],
                "max_tokens":64,
                "betas":["unsupported-beta"]
            }),
            serde_json::json!({
                "model":"chat-default",
                "messages":[{"role":"user","content":"hello"}],
                "max_tokens":64,
                "tools":[{"name":"bash","input_schema":{"type":"object"},"unknown":true}]
            }),
        ] {
            let rejected = match serde_json::from_value::<MessagesRequest>(value) {
                Ok(request) => request.try_into_command(2048).is_err(),
                Err(_) => true,
            };
            assert!(rejected);
        }
    }
}

#[derive(Debug, Serialize, ToSchema)]
pub(crate) struct MessageResponse {
    pub(crate) id: String,
    #[serde(rename = "type")]
    pub(crate) kind: &'static str,
    pub(crate) role: &'static str,
    pub(crate) model: String,
    pub(crate) content: Vec<MessageBlockResponse>,
    pub(crate) stop_reason: Option<String>,
    pub(crate) stop_sequence: Option<String>,
    pub(crate) usage: UsageResponse,
}

#[derive(Debug, Serialize, ToSchema)]
#[serde(tag = "type")]
pub(crate) enum MessageBlockResponse {
    #[serde(rename = "text")]
    Text { text: String },
    #[serde(rename = "thinking")]
    Thinking { thinking: String, signature: String },
    #[serde(rename = "redacted_thinking")]
    RedactedThinking { data: String },
    #[serde(rename = "tool_use")]
    ToolUse {
        id: String,
        name: String,
        input: serde_json::Value,
    },
}

#[derive(Clone, Copy, Debug, Serialize, ToSchema)]
pub(crate) struct UsageResponse {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) input_tokens: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) output_tokens: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) cache_creation_input_tokens: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) cache_read_input_tokens: Option<i64>,
}

impl From<TokenUsage> for UsageResponse {
    fn from(usage: TokenUsage) -> Self {
        Self {
            input_tokens: usage.input,
            output_tokens: usage.output,
            cache_creation_input_tokens: usage.cache_creation_input,
            cache_read_input_tokens: usage.cache_read_input,
        }
    }
}

impl From<MessageResult> for MessageResponse {
    fn from(result: MessageResult) -> Self {
        Self {
            id: result.id,
            kind: "message",
            role: "assistant",
            model: result.logical_model,
            content: result
                .content
                .into_iter()
                .map(|block| match block {
                    ResponseBlock::Text { text } => MessageBlockResponse::Text { text },
                    ResponseBlock::Thinking {
                        thinking,
                        signature,
                    } => MessageBlockResponse::Thinking {
                        thinking,
                        signature,
                    },
                    ResponseBlock::RedactedThinking { data } => {
                        MessageBlockResponse::RedactedThinking { data }
                    }
                    ResponseBlock::ToolUse { id, name, input } => {
                        MessageBlockResponse::ToolUse { id, name, input }
                    }
                })
                .collect(),
            stop_reason: result.stop_reason,
            stop_sequence: result.stop_sequence,
            usage: result.usage.into(),
        }
    }
}

#[derive(Debug, Serialize, ToSchema)]
pub(crate) struct AnthropicErrorResponse {
    #[serde(rename = "type")]
    pub(crate) kind: &'static str,
    pub(crate) error: AnthropicErrorBody,
}

#[derive(Debug, Serialize, ToSchema)]
pub(crate) struct AnthropicErrorBody {
    #[serde(rename = "type")]
    pub(crate) kind: &'static str,
    pub(crate) message: &'static str,
}
