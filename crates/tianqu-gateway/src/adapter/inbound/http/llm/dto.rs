use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use crate::{
    application::llm::{MessageCommand, MessageResult, MessageRole, TextMessage},
    domain::quota::TokenUsage,
};

#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct MessagesRequest {
    pub(crate) model: String,
    pub(crate) messages: Vec<MessageInput>,
    pub(crate) system: Option<TextInput>,
    pub(crate) max_tokens: u32,
    #[serde(default)]
    pub(crate) stream: bool,
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct MessageInput {
    pub(crate) role: MessageRoleDto,
    pub(crate) content: TextInput,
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
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub(crate) enum TextBlockType {
    Text,
}

impl MessagesRequest {
    pub(crate) fn try_into_command(self, request_bytes: usize) -> Result<MessageCommand, ()> {
        if self.model.is_empty() || self.messages.is_empty() || self.messages.len() > 100 {
            return Err(());
        }
        let messages = self
            .messages
            .into_iter()
            .map(|message| {
                Ok(TextMessage {
                    role: match message.role {
                        MessageRoleDto::User => MessageRole::User,
                        MessageRoleDto::Assistant => MessageRole::Assistant,
                    },
                    text: flatten_text(message.content)?,
                })
            })
            .collect::<Result<Vec<_>, ()>>()?;
        let system = self.system.map(flatten_text).transpose()?;
        Ok(MessageCommand {
            logical_model: self.model,
            messages,
            system,
            max_tokens: self.max_tokens,
            stream: self.stream,
            request_bytes,
        })
    }
}

fn flatten_text(input: TextInput) -> Result<String, ()> {
    let text = match input {
        TextInput::Text(text) => text,
        TextInput::Blocks(blocks) if !blocks.is_empty() => blocks
            .into_iter()
            .map(|block| match block.kind {
                TextBlockType::Text => block.text,
            })
            .collect::<String>(),
        TextInput::Blocks(_) => return Err(()),
    };
    if text.is_empty() { Err(()) } else { Ok(text) }
}

#[cfg(test)]
mod request_tests {
    use super::*;

    #[test]
    fn text_request_accepts_string_and_block_content_but_rejects_unknown_fields() {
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
        assert_eq!(command.messages[0].text, "hello world");
        assert_eq!(command.system.as_deref(), Some("concise"));
        assert!(command.stream);
        assert!(
            serde_json::from_value::<MessagesRequest>(serde_json::json!({
                "model":"chat-default",
                "messages":[{"role":"user","content":"hello"}],
                "max_tokens":64,
                "tools":[]
            }))
            .is_err()
        );
    }
}

#[derive(Debug, Serialize, ToSchema)]
pub(crate) struct MessageResponse {
    pub(crate) id: String,
    #[serde(rename = "type")]
    pub(crate) kind: &'static str,
    pub(crate) role: &'static str,
    pub(crate) model: String,
    pub(crate) content: Vec<TextBlockResponse>,
    pub(crate) stop_reason: Option<String>,
    pub(crate) stop_sequence: Option<String>,
    pub(crate) usage: UsageResponse,
}

#[derive(Debug, Serialize, ToSchema)]
pub(crate) struct TextBlockResponse {
    #[serde(rename = "type")]
    pub(crate) kind: TextBlockType,
    pub(crate) text: String,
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
            content: vec![TextBlockResponse {
                kind: TextBlockType::Text,
                text: result.text,
            }],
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
