use std::{borrow::Cow, collections::BTreeMap, collections::BTreeSet};

use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use url::Url;

use super::anthropic_messages::{
    MAX_RESPONSE_BYTES, RESPONSE_HEADERS_TIMEOUT, RawSseEvent, STREAM_IDLE_TIMEOUT, SseParser,
    invalid_response, map_reqwest_error, map_status, read_complete_body, stream_timeout,
    validate_response_content_type, validate_tool_call,
};
use crate::{
    application::llm::{
        AnthropicProvider, AnthropicRequest, AnthropicResponse, AnthropicStream,
        AnthropicStreamItem, BlockDelta, BlockStart, ContentBlock, InputMessage, MessageEvent,
        MessageResult, MessageRole, ProviderError, ProviderErrorKind, ResponseBlock,
        ToolDefinition,
    },
    domain::{quota::TokenUsage, snapshot::RouteSelection},
};

const MAX_STREAM_BLOCKS: usize = 1024;
const MAX_TOOL_FIELD_BYTES: usize = 256;

/// OpenAI Chat Completions upstream adapter behind the gateway's internal
/// Anthropic-shaped Messages contract. Protocol translation lives exclusively
/// in this outbound adapter; the HTTP handler never sees raw OpenAI payloads.
pub(crate) struct HttpOpenAiMessagesProvider {
    client: reqwest::Client,
}

impl HttpOpenAiMessagesProvider {
    pub(crate) fn with_client(client: reqwest::Client) -> Self {
        Self { client }
    }

    fn build_request(
        &self,
        request: &AnthropicRequest<'_>,
    ) -> Result<reqwest::Request, ProviderError> {
        let url = chat_completions_url(request.target)?;
        let body = serde_json::to_vec(&ChatRequest::from_request(request)?)
            .map_err(|_| ProviderError::before_send(ProviderErrorKind::Rejected))?;
        self.client
            .post(url)
            .header(reqwest::header::CONTENT_TYPE, "application/json")
            .bearer_auth(request.credential.as_str())
            .body(body)
            .build()
            .map_err(|_| ProviderError::before_send(ProviderErrorKind::Rejected))
    }
}

#[async_trait]
impl AnthropicProvider for HttpOpenAiMessagesProvider {
    async fn execute(
        &self,
        request: AnthropicRequest<'_>,
    ) -> Result<AnthropicResponse, ProviderError> {
        let http_request = self.build_request(&request)?;
        let response =
            tokio::time::timeout(RESPONSE_HEADERS_TIMEOUT, self.client.execute(http_request))
                .await
                .map_err(|_| ProviderError::after_send(ProviderErrorKind::Timeout))?
                .map_err(map_reqwest_error)?;

        if !response.status().is_success() {
            // Never read, log or forward upstream error bodies.
            return Err(map_status(response.status()));
        }

        validate_response_content_type(&response, request.stream)?;

        if request.stream {
            Ok(AnthropicResponse::Stream(openai_sse_stream(response)))
        } else {
            let body = read_complete_body(response).await?;
            parse_complete_message(&body, request.logical_model).map(AnthropicResponse::Complete)
        }
    }
}

fn chat_completions_url(target: &RouteSelection) -> Result<Url, ProviderError> {
    let mut url = target.base_url.url().clone();
    url.path_segments_mut()
        .map_err(|_| ProviderError::before_send(ProviderErrorKind::Rejected))?
        .pop_if_empty()
        .extend(["chat", "completions"]);
    Ok(url)
}

#[derive(Serialize)]
struct ChatRequest<'a> {
    model: &'a str,
    messages: Vec<ChatMessage<'a>>,
    max_tokens: u32,
    stream: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    stream_options: Option<StreamOptions>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    tools: Vec<ChatTool<'a>>,
}

#[derive(Serialize)]
struct StreamOptions {
    include_usage: bool,
}

#[derive(Serialize)]
struct ChatTool<'a> {
    #[serde(rename = "type")]
    kind: &'static str,
    function: ChatToolFunction<'a>,
}

#[derive(Serialize)]
struct ChatToolFunction<'a> {
    name: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    description: Option<&'a str>,
    parameters: &'a Value,
}

#[derive(Serialize)]
struct ChatMessage<'a> {
    role: &'static str,
    content: Option<ChatContent<'a>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    tool_call_id: Option<&'a str>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    tool_calls: Vec<ChatToolCall<'a>>,
}

#[derive(Serialize)]
#[serde(untagged)]
enum ChatContent<'a> {
    Text(Cow<'a, str>),
    Parts(Vec<ChatPart<'a>>),
}

#[derive(Serialize)]
#[serde(tag = "type")]
enum ChatPart<'a> {
    #[serde(rename = "text")]
    Text { text: &'a str },
    #[serde(rename = "image_url")]
    ImageUrl { image_url: ChatImageUrl },
}

#[derive(Serialize)]
struct ChatImageUrl {
    url: String,
}

#[derive(Serialize)]
struct ChatToolCall<'a> {
    id: &'a str,
    #[serde(rename = "type")]
    kind: &'static str,
    function: ChatToolCallFunction<'a>,
}

#[derive(Serialize)]
struct ChatToolCallFunction<'a> {
    name: &'a str,
    arguments: String,
}

impl<'a> ChatRequest<'a> {
    fn from_request(request: &'a AnthropicRequest<'a>) -> Result<Self, ProviderError> {
        if request
            .thinking
            .is_some_and(|thinking| thinking.is_enabled())
        {
            return Err(ProviderError::before_send(ProviderErrorKind::Rejected));
        }
        Ok(Self {
            model: &request.target.upstream_model,
            messages: chat_messages(request)?,
            max_tokens: request.max_tokens,
            stream: request.stream,
            stream_options: request.stream.then_some(StreamOptions {
                include_usage: true,
            }),
            tools: request.tools.iter().map(ChatTool::from).collect(),
        })
    }
}

impl<'a> From<&'a ToolDefinition> for ChatTool<'a> {
    fn from(tool: &'a ToolDefinition) -> Self {
        Self {
            kind: "function",
            function: ChatToolFunction {
                name: &tool.name,
                description: tool.description.as_deref(),
                parameters: &tool.input_schema,
            },
        }
    }
}

fn chat_messages<'a>(
    request: &AnthropicRequest<'a>,
) -> Result<Vec<ChatMessage<'a>>, ProviderError> {
    let mut output = Vec::with_capacity(request.messages.len() + 1);
    if let Some(system) = request.system.filter(|text| !text.is_empty()) {
        output.push(ChatMessage {
            role: "system",
            content: Some(ChatContent::Text(Cow::Borrowed(system))),
            tool_call_id: None,
            tool_calls: Vec::new(),
        });
    }
    for message in request.messages {
        match message.role {
            MessageRole::User => push_user_message(&mut output, message)?,
            MessageRole::Assistant => push_assistant_message(&mut output, message)?,
        }
    }
    Ok(output)
}

fn push_user_message<'a>(
    output: &mut Vec<ChatMessage<'a>>,
    message: &'a InputMessage,
) -> Result<(), ProviderError> {
    if message.content.iter().any(|block| {
        matches!(
            block,
            ContentBlock::Thinking { .. } | ContentBlock::RedactedThinking { .. }
        )
    }) {
        return Err(ProviderError::before_send(ProviderErrorKind::Rejected));
    }
    // OpenAI expects tool results in `tool` messages right after the assistant
    // tool_calls turn. Emit them first, then remaining text/image blocks in
    // their original relative order.
    for block in &message.content {
        if let ContentBlock::ToolResult {
            tool_use_id,
            content,
            is_error: _,
        } = block
        {
            output.push(ChatMessage {
                role: "tool",
                content: Some(ChatContent::Text(Cow::Borrowed(content.as_str()))),
                tool_call_id: Some(tool_use_id.as_str()),
                tool_calls: Vec::new(),
            });
        }
    }

    let parts: Vec<ChatPart<'a>> = message
        .content
        .iter()
        .filter_map(|block| match block {
            ContentBlock::Text { text } => Some(ChatPart::Text {
                text: text.as_str(),
            }),
            ContentBlock::Image { media_type, data } => Some(ChatPart::ImageUrl {
                image_url: ChatImageUrl {
                    url: format!("data:{};base64,{}", media_type.as_str(), data),
                },
            }),
            ContentBlock::Thinking { .. }
            | ContentBlock::RedactedThinking { .. }
            | ContentBlock::ToolUse { .. }
            | ContentBlock::ToolResult { .. } => None,
        })
        .collect();
    if parts.is_empty() {
        return Ok(());
    }
    let content = match parts.as_slice() {
        [ChatPart::Text { text }] => ChatContent::Text(Cow::Borrowed(*text)),
        _ => ChatContent::Parts(parts),
    };
    output.push(ChatMessage {
        role: "user",
        content: Some(content),
        tool_call_id: None,
        tool_calls: Vec::new(),
    });
    Ok(())
}

fn push_assistant_message<'a>(
    output: &mut Vec<ChatMessage<'a>>,
    message: &'a InputMessage,
) -> Result<(), ProviderError> {
    if message.content.iter().any(|block| {
        matches!(
            block,
            ContentBlock::Thinking { .. } | ContentBlock::RedactedThinking { .. }
        )
    }) {
        return Err(ProviderError::before_send(ProviderErrorKind::Rejected));
    }
    let texts: Vec<&'a str> = message
        .content
        .iter()
        .filter_map(|block| match block {
            ContentBlock::Text { text } => Some(text.as_str()),
            _ => None,
        })
        .collect();
    let content = match texts.as_slice() {
        [] => None,
        [single] => Some(ChatContent::Text(Cow::Borrowed(*single))),
        many => Some(ChatContent::Text(Cow::Owned(many.concat()))),
    };
    let tool_calls = message
        .content
        .iter()
        .filter_map(|block| match block {
            ContentBlock::ToolUse { id, name, input } => Some((id, name, input)),
            _ => None,
        })
        .map(|(id, name, input)| {
            let arguments = serde_json::to_string(input)
                .map_err(|_| ProviderError::before_send(ProviderErrorKind::Rejected))?;
            Ok(ChatToolCall {
                id: id.as_str(),
                kind: "function",
                function: ChatToolCallFunction {
                    name: name.as_str(),
                    arguments,
                },
            })
        })
        .collect::<Result<Vec<_>, ProviderError>>()?;
    output.push(ChatMessage {
        role: "assistant",
        content,
        tool_call_id: None,
        tool_calls,
    });
    Ok(())
}

#[derive(Deserialize)]
struct ChatCompletion {
    id: String,
    object: String,
    model: String,
    choices: Vec<ChatChoice>,
    #[serde(default)]
    usage: Option<Value>,
}

#[derive(Deserialize)]
struct ChatChoice {
    #[serde(default)]
    index: u32,
    message: ChatChoiceMessage,
    finish_reason: Option<String>,
}

#[derive(Deserialize)]
struct ChatChoiceMessage {
    role: String,
    #[serde(default)]
    content: Option<String>,
    #[serde(default)]
    tool_calls: Vec<ChatToolCallOut>,
}

#[derive(Deserialize)]
struct ChatToolCallOut {
    id: String,
    #[serde(rename = "type", default)]
    kind: Option<String>,
    function: ChatToolFunctionOut,
}

#[derive(Deserialize)]
struct ChatToolFunctionOut {
    name: String,
    #[serde(default)]
    arguments: String,
}

fn parse_complete_message(
    body: &[u8],
    logical_model: &str,
) -> Result<MessageResult, ProviderError> {
    let completion: ChatCompletion =
        serde_json::from_slice(body).map_err(|_| invalid_response())?;
    if completion.object != "chat.completion"
        || completion.id.is_empty()
        || completion.model.is_empty()
        || completion.choices.len() != 1
        || completion.choices[0].index != 0
    {
        return Err(invalid_response());
    }
    let choice = &completion.choices[0];
    if choice.message.role != "assistant" {
        return Err(invalid_response());
    }
    let reason = choice
        .finish_reason
        .as_deref()
        .ok_or_else(invalid_response)?;
    let stop_reason = map_finish_reason(reason)?;

    let mut content = Vec::with_capacity(choice.message.tool_calls.len() + 1);
    if let Some(text) = choice
        .message
        .content
        .as_deref()
        .filter(|text| !text.is_empty())
    {
        content.push(ResponseBlock::Text {
            text: text.to_owned(),
        });
    }
    for call in &choice.message.tool_calls {
        if call.kind.as_deref().is_some_and(|kind| kind != "function") {
            return Err(invalid_response());
        }
        validate_tool_id_name(&call.id, &call.function.name)?;
        let input = parse_tool_input(&call.function.arguments)?;
        validate_tool_call(&call.id, &call.function.name, &input)?;
        content.push(ResponseBlock::ToolUse {
            id: call.id.clone(),
            name: call.function.name.clone(),
            input,
        });
    }

    let usage = match &completion.usage {
        None | Some(Value::Null) => TokenUsage::default(),
        Some(value) => parse_openai_usage(value)?,
    };
    Ok(MessageResult {
        id: completion.id,
        logical_model: logical_model.to_owned(),
        content,
        stop_reason: Some(stop_reason.to_owned()),
        stop_sequence: None,
        usage,
    })
}

fn parse_tool_input(arguments: &str) -> Result<Value, ProviderError> {
    if arguments.trim().is_empty() {
        return Ok(Value::Object(Map::new()));
    }
    let value: Value = serde_json::from_str(arguments).map_err(|_| invalid_response())?;
    if !value.is_object() {
        return Err(invalid_response());
    }
    Ok(value)
}

fn validate_tool_id_name(id: &str, name: &str) -> Result<(), ProviderError> {
    if id.is_empty()
        || name.is_empty()
        || id.len() > MAX_TOOL_FIELD_BYTES
        || name.len() > MAX_TOOL_FIELD_BYTES
        || id.chars().any(char::is_control)
        || name.chars().any(char::is_control)
    {
        return Err(invalid_response());
    }
    Ok(())
}

fn map_finish_reason(reason: &str) -> Result<&'static str, ProviderError> {
    match reason {
        "stop" | "content_filter" => Ok("end_turn"),
        "length" => Ok("max_tokens"),
        "tool_calls" | "function_call" => Ok("tool_use"),
        _ => Err(invalid_response()),
    }
}

fn parse_openai_usage(value: &Value) -> Result<TokenUsage, ProviderError> {
    let object = value.as_object().ok_or_else(invalid_response)?;
    let prompt = required_nonnegative_u64(object, "prompt_tokens")?;
    let completion = required_nonnegative_u64(object, "completion_tokens")?;
    let cached = match object.get("prompt_tokens_details") {
        None | Some(Value::Null) => optional_nonnegative_u64(object, "prompt_cache_hit_tokens")?,
        Some(details) => {
            let details = details.as_object().ok_or_else(invalid_response)?;
            match details.get("cached_tokens") {
                None | Some(Value::Null) => {
                    optional_nonnegative_u64(object, "prompt_cache_hit_tokens")?
                }
                Some(value) => Some(nonnegative_u64(value)?),
            }
        }
    };
    // OpenAI prompt_tokens already includes cached tokens, whereas Anthropic
    // input_tokens excludes cache_read_input_tokens. Subtract cache hits so
    // cached tokens are never charged twice.
    let input = match cached {
        Some(hit) if hit <= prompt => prompt - hit,
        Some(_) => return Err(invalid_response()),
        None => prompt,
    };
    Ok(TokenUsage {
        input: Some(input),
        output: Some(completion),
        cache_creation_input: None,
        cache_read_input: cached,
    })
}

fn required_nonnegative_u64(object: &Map<String, Value>, key: &str) -> Result<i64, ProviderError> {
    let value = object.get(key).ok_or_else(invalid_response)?;
    nonnegative_u64(value)
}

fn optional_nonnegative_u64(
    object: &Map<String, Value>,
    key: &str,
) -> Result<Option<i64>, ProviderError> {
    match object.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(value) => nonnegative_u64(value).map(Some),
    }
}

fn nonnegative_u64(value: &Value) -> Result<i64, ProviderError> {
    let value = value.as_u64().ok_or_else(invalid_response)?;
    i64::try_from(value).map_err(|_| invalid_response())
}

#[derive(Deserialize)]
struct ChatChunk {
    id: String,
    object: String,
    #[serde(default)]
    choices: Vec<ChatChunkChoice>,
    #[serde(default)]
    usage: Option<Value>,
}

#[derive(Deserialize)]
struct ChatChunkChoice {
    #[serde(default)]
    index: u32,
    #[serde(default)]
    delta: ChatChunkDelta,
    #[serde(default)]
    finish_reason: Option<String>,
}

#[derive(Default, Deserialize)]
struct ChatChunkDelta {
    #[serde(default)]
    role: Option<String>,
    #[serde(default)]
    content: Option<String>,
    #[serde(default)]
    tool_calls: Vec<ToolCallDelta>,
}

#[derive(Deserialize)]
struct ToolCallDelta {
    #[serde(default)]
    index: u32,
    #[serde(default)]
    id: Option<String>,
    #[serde(rename = "type", default)]
    kind: Option<String>,
    #[serde(default)]
    function: Option<ToolCallFunctionDelta>,
}

#[derive(Deserialize)]
struct ToolCallFunctionDelta {
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    arguments: Option<String>,
}

#[derive(Default)]
struct BlockAllocator {
    next_index: u32,
    open: BTreeSet<u32>,
}

impl BlockAllocator {
    fn allocate(&mut self) -> Result<u32, ProviderError> {
        if self.next_index as usize >= MAX_STREAM_BLOCKS {
            return Err(invalid_response());
        }
        let index = self.next_index;
        self.next_index += 1;
        self.open.insert(index);
        Ok(index)
    }
}

#[derive(Default)]
struct StreamTool {
    block_index: Option<u32>,
    id: String,
    name: String,
    arguments: String,
    emitted_args_len: usize,
}

#[derive(Default)]
struct OpenAiStreamProtocol {
    message_id: Option<String>,
    started: bool,
    finished: bool,
    stop_emitted: bool,
    text_block: Option<u32>,
    blocks: BlockAllocator,
    tools: BTreeMap<u32, StreamTool>,
    total_args_bytes: usize,
    stop_reason: Option<String>,
    usage: TokenUsage,
}

impl OpenAiStreamProtocol {
    fn apply(&mut self, raw: RawSseEvent) -> Result<Vec<MessageEvent>, ProviderError> {
        let mut events = Vec::new();
        if self.stop_emitted {
            return Ok(events);
        }
        if raw.event_type == "ping" {
            return Ok(events);
        }
        if raw.event_type == "error" {
            return Err(invalid_response());
        }
        if raw.data.trim_ascii() == b"[DONE]" {
            if !self.finished {
                return Err(invalid_response());
            }
            events.push(MessageEvent::MessageDelta {
                stop_reason: self.stop_reason.clone(),
                stop_sequence: None,
                usage: self.usage,
            });
            events.push(MessageEvent::MessageStop);
            self.stop_emitted = true;
            return Ok(events);
        }

        let chunk: ChatChunk = serde_json::from_slice(&raw.data).map_err(|_| invalid_response())?;
        if chunk.object != "chat.completion.chunk" || chunk.id.is_empty() {
            return Err(invalid_response());
        }
        match &self.message_id {
            Some(id) if id != &chunk.id => return Err(invalid_response()),
            None => self.message_id = Some(chunk.id.clone()),
            Some(_) => {}
        }
        if chunk.choices.len() > 1 {
            return Err(invalid_response());
        }
        self.ensure_started(&chunk.id, &mut events);

        if let Some(choice) = chunk.choices.first() {
            if choice.index != 0
                || choice
                    .delta
                    .role
                    .as_deref()
                    .is_some_and(|role| role != "assistant")
            {
                return Err(invalid_response());
            }
            let text = choice
                .delta
                .content
                .as_deref()
                .filter(|text| !text.is_empty());
            if (text.is_some() || !choice.delta.tool_calls.is_empty()) && self.finished {
                return Err(invalid_response());
            }
            if let Some(text) = text {
                let index = match self.text_block {
                    Some(index) => index,
                    None => {
                        let index = self.blocks.allocate()?;
                        self.text_block = Some(index);
                        events.push(MessageEvent::ContentBlockStart {
                            index,
                            start: BlockStart::Text,
                        });
                        index
                    }
                };
                events.push(MessageEvent::ContentBlockDelta {
                    index,
                    delta: BlockDelta::Text {
                        text: text.to_owned(),
                    },
                });
            }

            for tool_delta in &choice.delta.tool_calls {
                self.apply_tool_delta(tool_delta, &mut events)?;
            }

            if let Some(reason) = choice.finish_reason.as_deref() {
                self.ensure_started(&chunk.id, &mut events);
                self.finish(reason, &mut events)?;
            }
        }

        if let Some(usage) = chunk.usage.as_ref().filter(|usage| !usage.is_null()) {
            self.usage.merge(parse_openai_usage(usage)?);
        }
        Ok(events)
    }

    fn ensure_started(&mut self, id: &str, events: &mut Vec<MessageEvent>) {
        if !self.started {
            self.started = true;
            events.push(MessageEvent::MessageStart {
                id: id.to_owned(),
                // Keep internal usage empty so missing final usage still uses
                // the reservation billing fallback instead of fake zero usage.
                usage: TokenUsage::default(),
            });
        }
    }

    fn apply_tool_delta(
        &mut self,
        delta: &ToolCallDelta,
        events: &mut Vec<MessageEvent>,
    ) -> Result<(), ProviderError> {
        if delta.kind.as_deref().is_some_and(|kind| kind != "function") {
            return Err(invalid_response());
        }
        if !self.tools.contains_key(&delta.index) && self.tools.len() >= MAX_STREAM_BLOCKS {
            return Err(invalid_response());
        }
        let tool = self.tools.entry(delta.index).or_default();
        if let Some(id) = delta.id.as_deref().filter(|id| !id.is_empty()) {
            if !tool.id.is_empty() && tool.id != id {
                return Err(invalid_response());
            }
            if tool.id.is_empty() {
                if id.len() > MAX_TOOL_FIELD_BYTES {
                    return Err(invalid_response());
                }
                tool.id = id.to_owned();
            }
        }
        if tool.block_index.is_none()
            && let Some(name) = delta
                .function
                .as_ref()
                .and_then(|function| function.name.as_deref())
                .filter(|name| !name.is_empty())
        {
            // Accumulate split name fragments, but tolerate providers that
            // repeat the full tool name on every delta before `id` arrives.
            if tool.name != name {
                tool.name.push_str(name);
            }
            if tool.name.len() > MAX_TOOL_FIELD_BYTES {
                return Err(invalid_response());
            }
        }
        if let Some(arguments) = delta
            .function
            .as_ref()
            .and_then(|function| function.arguments.as_deref())
            .filter(|arguments| !arguments.is_empty())
        {
            self.total_args_bytes = self
                .total_args_bytes
                .checked_add(arguments.len())
                .ok_or_else(invalid_response)?;
            if self.total_args_bytes > MAX_RESPONSE_BYTES {
                return Err(invalid_response());
            }
            tool.arguments.push_str(arguments);
        }

        if tool.block_index.is_none() && !tool.id.is_empty() && !tool.name.is_empty() {
            validate_tool_id_name(&tool.id, &tool.name)?;
            let index = self.blocks.allocate()?;
            tool.block_index = Some(index);
            events.push(MessageEvent::ContentBlockStart {
                index,
                start: BlockStart::ToolUse {
                    id: tool.id.clone(),
                    name: tool.name.clone(),
                },
            });
        }
        if let Some(index) = tool.block_index
            && tool.emitted_args_len < tool.arguments.len()
        {
            let partial_json = tool
                .arguments
                .get(tool.emitted_args_len..)
                .ok_or_else(invalid_response)?
                .to_owned();
            tool.emitted_args_len = tool.arguments.len();
            events.push(MessageEvent::ContentBlockDelta {
                index,
                delta: BlockDelta::InputJson { partial_json },
            });
        }
        Ok(())
    }

    fn finish(
        &mut self,
        reason: &str,
        events: &mut Vec<MessageEvent>,
    ) -> Result<(), ProviderError> {
        if self.finished {
            return Err(invalid_response());
        }
        let stop_reason = map_finish_reason(reason)?;

        // Validate the complete tool calls before emitting closing events so a
        // malformed or incomplete tool call never turns into MessageStop.
        for tool in self.tools.values() {
            if tool.block_index.is_none() {
                return Err(invalid_response());
            }
            validate_tool_id_name(&tool.id, &tool.name)?;
            let parsed = parse_tool_input(&tool.arguments)?;
            validate_tool_call(&tool.id, &tool.name, &parsed)?;
        }
        // Anthropic clients concatenate input_json_delta.partial_json strings
        // and JSON-parse them; a zero-argument call needs an explicit "{}".
        for tool in self.tools.values() {
            if tool.emitted_args_len == 0
                && let Some(index) = tool.block_index
            {
                events.push(MessageEvent::ContentBlockDelta {
                    index,
                    delta: BlockDelta::InputJson {
                        partial_json: "{}".to_owned(),
                    },
                });
            }
        }
        for index in std::mem::take(&mut self.blocks.open) {
            events.push(MessageEvent::ContentBlockStop { index });
        }
        self.text_block = None;
        self.finished = true;
        self.stop_reason = Some(stop_reason.to_owned());
        Ok(())
    }
}

fn openai_sse_stream(response: reqwest::Response) -> AnthropicStream {
    let stream = async_stream::try_stream! {
        let mut response = response;
        let mut parser = SseParser::default();
        let mut protocol = OpenAiStreamProtocol::default();

        'upstream: loop {
            let chunk = tokio::time::timeout(STREAM_IDLE_TIMEOUT, response.chunk())
                .await
                .map_err(|_| stream_timeout())?
                .map_err(map_reqwest_error)?;

            let mut raw_events = Vec::new();
            match &chunk {
                Some(bytes) => {
                    let mut offset = 0;
                    while offset < bytes.len() {
                        let remaining = &bytes[offset..];
                        if let Some(relative_end) = remaining.iter().position(|byte| *byte == b'\n') {
                            let end = offset + relative_end;
                            if let Some(raw) = parser.push_segment(&bytes[offset..end], true)? {
                                raw_events.push(raw);
                            }
                            offset = end + 1;
                        } else {
                            parser.push_segment(remaining, false)?;
                            offset = bytes.len();
                        }
                    }
                }
                None => {
                    if let Some(raw) = parser.finish()? {
                        raw_events.push(raw);
                    }
                }
            }

            for raw in raw_events {
                for event in protocol.apply(raw)? {
                    let terminal = matches!(event, MessageEvent::MessageStop);
                    yield AnthropicStreamItem { event };
                    if terminal {
                        break 'upstream;
                    }
                }
            }

            if chunk.is_none() {
                Err(invalid_response())?;
                break 'upstream;
            }
        }
    };
    Box::pin(stream)
}

#[cfg(test)]
mod tests {
    use std::{
        net::SocketAddr,
        sync::{Arc, Mutex},
    };

    use axum::{
        Json, Router,
        body::{Body, Bytes},
        http::{HeaderMap, StatusCode, header::CONTENT_TYPE},
        response::{IntoResponse, Response},
        routing::post,
    };
    use futures_util::StreamExt as _;
    use serde_json::{Value, json};
    use tokio::task::JoinHandle;
    use uuid::Uuid;

    use super::{super::anthropic_messages::build_shared_client, *};
    use crate::{
        application::{asset::ChannelApiKey, llm::ImageMediaType},
        domain::asset::{ProviderBaseUrl, ProviderProtocol},
    };

    struct MockServer {
        address: SocketAddr,
        task: JoinHandle<()>,
    }

    impl MockServer {
        async fn start(app: Router) -> Self {
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
                .await
                .expect("bind local OpenAI mock");
            let address = listener.local_addr().expect("local mock address");
            let task = tokio::spawn(async move {
                axum::serve(listener, app)
                    .await
                    .expect("serve local OpenAI mock");
            });
            Self { address, task }
        }

        fn target(&self, path: &str, protocol: ProviderProtocol) -> RouteSelection {
            target(&format!("http://{}{path}", self.address), protocol)
        }
    }

    impl Drop for MockServer {
        fn drop(&mut self) {
            self.task.abort();
        }
    }

    fn target(base_url: &str, protocol: ProviderProtocol) -> RouteSelection {
        RouteSelection {
            route_id: Uuid::new_v4(),
            model_id: Uuid::new_v4(),
            provider_id: Uuid::new_v4(),
            channel_id: Uuid::new_v4(),
            channel_name: "openai-test-channel".to_owned(),
            channel_model_id: Uuid::new_v4(),
            protocol,
            base_url: ProviderBaseUrl::parse(base_url).expect("valid test base URL"),
            upstream_model: "upstream-openai-model".to_owned(),
            max_output_tokens: 8192,
            max_context_tokens: 128_000,
            matched_group_id: None,
            route_priority: None,
            selection: crate::domain::snapshot::RouteSelectionKind::Default,
        }
    }

    fn sample_messages() -> Vec<InputMessage> {
        vec![InputMessage {
            role: MessageRole::User,
            content: vec![ContentBlock::Text {
                text: "Hello".to_owned(),
            }],
        }]
    }

    fn sample_tools() -> Vec<ToolDefinition> {
        vec![ToolDefinition {
            name: "bash".to_owned(),
            description: Some("run shell".to_owned()),
            input_schema: json!({"type":"object","properties":{"cmd":{"type":"string"}}}),
        }]
    }

    fn request_for<'a>(
        target: &'a RouteSelection,
        credential: &'a ChannelApiKey,
        messages: &'a [InputMessage],
        tools: &'a [ToolDefinition],
        system: Option<&'a str>,
        stream: bool,
    ) -> AnthropicRequest<'a> {
        AnthropicRequest {
            target,
            logical_model: "logical-chat",
            credential,
            messages,
            system,
            tools,
            thinking: None,
            max_tokens: 123,
            stream,
        }
    }

    fn complete_payload() -> Value {
        json!({
            "id": "chatcmpl-complete-1",
            "object": "chat.completion",
            "created": 1_700_000_000u64,
            "model": "upstream-secret-model-name",
            "choices": [{
                "index": 0,
                "message": {
                    "role": "assistant",
                    "content": "Hello from upstream",
                    "tool_calls": [{
                        "id": "call_1",
                        "type": "function",
                        "function": {"name": "bash", "arguments": "{\"cmd\":\"ls\"}"}
                    }]
                },
                "finish_reason": "tool_calls"
            }],
            "usage": {
                "prompt_tokens": 100,
                "completion_tokens": 20,
                "total_tokens": 120,
                "prompt_tokens_details": {"cached_tokens": 30}
            }
        })
    }

    fn raw_value(value: Value) -> RawSseEvent {
        RawSseEvent {
            event_type: String::new(),
            data: serde_json::to_vec(&value).expect("serialize raw event"),
        }
    }

    fn chunk_value(delta: Value, finish_reason: Value) -> Value {
        json!({
            "id": "chatcmpl-stream-1",
            "object": "chat.completion.chunk",
            "created": 1_700_000_000u64,
            "model": "upstream-hidden-model",
            "choices": [{"index": 0, "delta": delta, "finish_reason": finish_reason}]
        })
    }

    fn done_event() -> RawSseEvent {
        RawSseEvent {
            event_type: String::new(),
            data: b"[DONE]".to_vec(),
        }
    }

    fn assert_invalid(response: Result<AnthropicResponse, ProviderError>) -> ProviderError {
        match response {
            Err(error) => {
                assert_eq!(error.kind, ProviderErrorKind::InvalidResponse);
                assert!(!error.before_send);
                error
            }
            Ok(_) => panic!("expected InvalidResponse error"),
        }
    }

    async fn collect_events(
        response: AnthropicResponse,
    ) -> Vec<Result<MessageEvent, ProviderError>> {
        let AnthropicResponse::Stream(stream) = response else {
            panic!("expected stream response");
        };
        stream
            .map(|item| item.map(|item| item.event))
            .collect()
            .await
    }

    fn sse_response(chunks: Vec<Vec<u8>>) -> Response {
        let stream = futures_util::stream::iter(
            chunks
                .into_iter()
                .map(|chunk| Ok::<Bytes, std::io::Error>(Bytes::from(chunk))),
        );
        Response::builder()
            .status(StatusCode::OK)
            .header(CONTENT_TYPE, "text/event-stream; charset=utf-8")
            .body(Body::from_stream(stream))
            .expect("build SSE response")
    }

    #[test]
    fn chat_completions_url_matrix_appends_operation_once() {
        for (base, expected_path) in [
            ("https://api.deepseek.com/v1", "/v1/chat/completions"),
            ("https://api.deepseek.com/v1/", "/v1/chat/completions"),
            ("https://api.deepseek.com", "/chat/completions"),
            ("https://api.deepseek.com/", "/chat/completions"),
            (
                "https://gateway.example/proxy/openai",
                "/proxy/openai/chat/completions",
            ),
            (
                "https://gateway.example/proxy/openai/",
                "/proxy/openai/chat/completions",
            ),
        ] {
            let url = chat_completions_url(&target(base, ProviderProtocol::OpenAiCompatible))
                .expect("build chat completions URL");
            assert_eq!(url.path(), expected_path, "base: {base}");
            assert_eq!(url.query(), None);
        }
    }

    #[test]
    fn request_body_maps_roles_tools_images_and_omits_unsupported_fields() {
        let messages = vec![
            InputMessage {
                role: MessageRole::User,
                content: vec![
                    ContentBlock::Text {
                        text: "describe".to_owned(),
                    },
                    ContentBlock::Image {
                        media_type: ImageMediaType::Png,
                        data: "AA==".to_owned(),
                    },
                ],
            },
            InputMessage {
                role: MessageRole::Assistant,
                content: vec![
                    ContentBlock::Text {
                        text: "calling".to_owned(),
                    },
                    ContentBlock::ToolUse {
                        id: "call-1".to_owned(),
                        name: "bash".to_owned(),
                        input: json!({"cmd": "ls"}),
                    },
                ],
            },
            InputMessage {
                role: MessageRole::User,
                content: vec![
                    ContentBlock::Text {
                        text: "result notes".to_owned(),
                    },
                    ContentBlock::ToolResult {
                        tool_use_id: "call-1".to_owned(),
                        content: "file.txt".to_owned(),
                        is_error: true,
                    },
                    ContentBlock::Image {
                        media_type: ImageMediaType::Webp,
                        data: "BB==".to_owned(),
                    },
                ],
            },
        ];
        let tools = sample_tools();
        let target = target(
            "https://api.deepseek.com/v1",
            ProviderProtocol::OpenAiCompatible,
        );
        let credential = ChannelApiKey::new("sk-upstream".to_owned());
        let request = request_for(
            &target,
            &credential,
            &messages,
            &tools,
            Some("be brief"),
            true,
        );
        let body =
            serde_json::to_value(ChatRequest::from_request(&request).expect("build chat request"))
                .expect("serialize request JSON");

        assert_eq!(body["model"], "upstream-openai-model");
        assert_eq!(body["max_tokens"], 123);
        assert_eq!(body["stream"], true);
        assert_eq!(body["stream_options"], json!({"include_usage": true}));
        assert_eq!(
            body["tools"],
            json!([{
                "type": "function",
                "function": {
                    "name": "bash",
                    "description": "run shell",
                    "parameters": {"type":"object","properties":{"cmd":{"type":"string"}}}
                }
            }])
        );
        assert_eq!(
            body["messages"][0],
            json!({"role":"system","content":"be brief"})
        );
        assert_eq!(
            body["messages"][1],
            json!({
                "role": "user",
                "content": [
                    {"type": "text", "text": "describe"},
                    {"type": "image_url", "image_url": {"url": "data:image/png;base64,AA=="}}
                ]
            })
        );
        assert_eq!(body["messages"][2]["role"], "assistant");
        assert_eq!(body["messages"][2]["content"], "calling");
        assert_eq!(
            body["messages"][2]["tool_calls"],
            json!([{
                "id": "call-1",
                "type": "function",
                "function": {"name": "bash", "arguments": "{\"cmd\":\"ls\"}"}
            }])
        );
        // Tool result becomes a role=tool message before trailing user content,
        // and never serializes is_error as an OpenAI field.
        assert_eq!(
            body["messages"][3],
            json!({"role": "tool", "tool_call_id": "call-1", "content": "file.txt"})
        );
        assert_eq!(body["messages"][3].get("is_error"), None);
        assert_eq!(
            body["messages"][4],
            json!({
                "role": "user",
                "content": [
                    {"type": "text", "text": "result notes"},
                    {"type": "image_url", "image_url": {"url": "data:image/webp;base64,BB=="}}
                ]
            })
        );
        assert_eq!(body["messages"].as_array().map(Vec::len), Some(5));
        for forbidden in [
            "thinking",
            "cache_control",
            "tool_choice",
            "temperature",
            "metadata",
        ] {
            assert!(body.get(forbidden).is_none(), "unexpected key {forbidden}");
        }
    }

    #[test]
    fn enabled_thinking_and_signed_history_fail_before_openai_serialization() {
        let target = target(
            "https://api.deepseek.com/v1",
            ProviderProtocol::OpenAiCompatible,
        );
        let credential = ChannelApiKey::new("sk".to_owned());
        let messages = sample_messages();
        let tools = Vec::new();
        let mut request = request_for(&target, &credential, &messages, &tools, None, true);
        request.thinking = Some(crate::application::llm::ThinkingConfig::Enabled {
            budget_tokens: 1024,
            display: crate::application::llm::ThinkingDisplay::Summarized,
        });
        let error = ChatRequest::from_request(&request)
            .err()
            .expect("thinking must be rejected");
        assert!(error.before_send);
        assert_eq!(error.kind, ProviderErrorKind::Rejected);

        for role in [MessageRole::User, MessageRole::Assistant] {
            let messages = vec![InputMessage {
                role,
                content: vec![ContentBlock::Thinking {
                    thinking: "reasoning".to_owned(),
                    signature: "signed".to_owned(),
                }],
            }];
            let request = request_for(&target, &credential, &messages, &tools, None, true);
            let error = ChatRequest::from_request(&request)
                .err()
                .expect("thinking history must not be silently discarded");
            assert!(error.before_send);
            assert_eq!(error.kind, ProviderErrorKind::Rejected);
        }
    }

    #[test]
    fn simple_text_and_non_stream_shapes_stay_compact() {
        let messages = sample_messages();
        let tools = Vec::new();
        let target = target(
            "https://api.deepseek.com/v1",
            ProviderProtocol::OpenAiCompatible,
        );
        let credential = ChannelApiKey::new("sk".to_owned());
        let request = request_for(&target, &credential, &messages, &tools, None, false);
        let body =
            serde_json::to_value(ChatRequest::from_request(&request).expect("build chat request"))
                .expect("serialize");
        assert_eq!(
            body["messages"],
            json!([{"role": "user", "content": "Hello"}])
        );
        assert_eq!(body["stream"], false);
        assert!(body.get("stream_options").is_none());
        assert!(body.get("tools").is_none());

        let assistant_only_tool = vec![InputMessage {
            role: MessageRole::Assistant,
            content: vec![ContentBlock::ToolUse {
                id: "t1".to_owned(),
                name: "now".to_owned(),
                input: json!({}),
            }],
        }];
        let request = request_for(
            &target,
            &credential,
            &assistant_only_tool,
            &tools,
            None,
            false,
        );
        let body = serde_json::to_value(
            ChatRequest::from_request(&request).expect("assistant tool request"),
        )
        .expect("serialize");
        assert_eq!(body["messages"][0]["content"], Value::Null);
        assert_eq!(
            body["messages"][0]["tool_calls"][0]["function"]["arguments"],
            "{}"
        );
    }

    #[test]
    fn complete_response_maps_stop_reason_and_usage_without_double_counting_cache() {
        let body = serde_json::to_vec(&complete_payload()).expect("body");
        let result = parse_complete_message(&body, "logical-chat").expect("parse complete");
        assert_eq!(result.id, "chatcmpl-complete-1");
        assert_eq!(result.logical_model, "logical-chat");
        assert_eq!(
            result.content,
            vec![
                ResponseBlock::Text {
                    text: "Hello from upstream".to_owned(),
                },
                ResponseBlock::ToolUse {
                    id: "call_1".to_owned(),
                    name: "bash".to_owned(),
                    input: json!({"cmd": "ls"}),
                },
            ]
        );
        assert_eq!(result.stop_reason.as_deref(), Some("tool_use"));
        assert_eq!(result.stop_sequence, None);
        assert_eq!(
            result.usage,
            TokenUsage {
                input: Some(70),
                output: Some(20),
                cache_creation_input: None,
                cache_read_input: Some(30),
            }
        );

        for (reason, expected) in [
            ("stop", "end_turn"),
            ("length", "max_tokens"),
            ("tool_calls", "tool_use"),
            ("function_call", "tool_use"),
            ("content_filter", "end_turn"),
        ] {
            let mut value = complete_payload();
            value["choices"][0]["finish_reason"] = json!(reason);
            value["choices"][0]["message"]["content"] = json!("ok");
            value["choices"][0]["message"]
                .as_object_mut()
                .expect("message object")
                .remove("tool_calls");
            value["usage"] = json!({
                "prompt_tokens": 100,
                "completion_tokens": 4,
                "prompt_cache_hit_tokens": 40
            });
            let parsed =
                parse_complete_message(&serde_json::to_vec(&value).expect("json"), "logical-chat")
                    .expect("parse variant");
            assert_eq!(parsed.stop_reason.as_deref(), Some(expected));
            assert_eq!(parsed.usage.input, Some(60));
            assert_eq!(parsed.usage.cache_read_input, Some(40));
            assert_eq!(parsed.usage.cache_creation_input, None);
        }

        // Missing usage stays all-None so reservation billing fallback applies.
        let mut no_usage = complete_payload();
        no_usage["usage"] = Value::Null;
        let parsed = parse_complete_message(
            &serde_json::to_vec(&no_usage).expect("json"),
            "logical-chat",
        )
        .expect("parse null usage");
        assert_eq!(parsed.usage, TokenUsage::default());

        // Empty arguments string normalizes to an empty JSON object.
        let mut empty_args = complete_payload();
        empty_args["choices"][0]["message"]["tool_calls"][0]["function"]["arguments"] = json!("");
        let parsed = parse_complete_message(
            &serde_json::to_vec(&empty_args).expect("json"),
            "logical-chat",
        )
        .expect("parse empty arguments");
        assert_eq!(
            parsed.content[1],
            ResponseBlock::ToolUse {
                id: "call_1".to_owned(),
                name: "bash".to_owned(),
                input: json!({}),
            }
        );
    }

    #[test]
    fn complete_response_rejects_malformed_or_unfinished_payloads() {
        let mut cases = Vec::new();

        let mut value = complete_payload();
        value["choices"][0]["finish_reason"] = Value::Null;
        cases.push(value);

        let mut value = complete_payload();
        value["choices"][0]["finish_reason"] = json!("surprising_reason");
        cases.push(value);

        let mut value = complete_payload();
        value["object"] = json!("chat.completion.chunk");
        cases.push(value);

        let mut value = complete_payload();
        value["choices"] = json!([]);
        cases.push(value);

        let mut value = complete_payload();
        value["choices"][0]["index"] = json!(1);
        cases.push(value);

        let mut value = complete_payload();
        value["choices"][0]["message"]["role"] = json!("user");
        cases.push(value);

        let mut value = complete_payload();
        value["choices"][0]["message"]["content"] = json!([{"type": "text", "text": "x"}]);
        cases.push(value);

        for bad_args in ["not json", "[1,2]", "\"text\"", "123"] {
            let mut value = complete_payload();
            value["choices"][0]["message"]["tool_calls"][0]["function"]["arguments"] =
                json!(bad_args);
            cases.push(value);
        }

        let mut value = complete_payload();
        value["choices"][0]["message"]["tool_calls"][0]["type"] = json!("custom");
        cases.push(value);

        let mut value = complete_payload();
        value["usage"]["prompt_tokens_details"]["cached_tokens"] = json!(101);
        cases.push(value);

        let mut value = complete_payload();
        value["usage"]["prompt_tokens"] = json!(-1);
        cases.push(value);

        let mut value = complete_payload();
        value["usage"]["prompt_tokens"] = json!(1.5);
        cases.push(value);

        let mut value = complete_payload();
        value["usage"]
            .as_object_mut()
            .expect("usage object")
            .remove("completion_tokens");
        cases.push(value);

        for value in cases {
            let bytes = serde_json::to_vec(&value).expect("json");
            let error = parse_complete_message(&bytes, "logical-chat")
                .expect_err("case must fail with InvalidResponse");
            assert_eq!(error.kind, ProviderErrorKind::InvalidResponse);
        }
    }

    #[test]
    fn stream_text_sequence_keeps_internal_usage_clean_and_flushes_tail_usage() {
        let mut protocol = OpenAiStreamProtocol::default();
        let start_events = protocol
            .apply(raw_value(chunk_value(
                json!({"role": "assistant", "content": ""}),
                Value::Null,
            )))
            .expect("start chunk");
        assert_eq!(start_events.len(), 1);
        match &start_events[0] {
            MessageEvent::MessageStart { id, usage } => {
                assert_eq!(id, "chatcmpl-stream-1");
                assert_eq!(*usage, TokenUsage::default());
            }
            other => panic!("expected MessageStart, got {other:?}"),
        }

        let first_delta = protocol
            .apply(raw_value(chunk_value(
                json!({"content": "你好"}),
                Value::Null,
            )))
            .expect("delta 1");
        assert_eq!(first_delta.len(), 2);
        assert!(matches!(
            first_delta[0],
            MessageEvent::ContentBlockStart {
                index: 0,
                start: BlockStart::Text
            }
        ));
        assert!(matches!(
            &first_delta[1],
            MessageEvent::ContentBlockDelta {
                index: 0,
                delta: BlockDelta::Text { text }
            } if text == "你好"
        ));

        // reasoning_content is never forwarded as downstream content.
        let reasoning = protocol
            .apply(raw_value(chunk_value(
                json!({"reasoning_content": "hidden chain"}),
                Value::Null,
            )))
            .expect("reasoning chunk");
        assert!(reasoning.is_empty());

        let finish = protocol
            .apply(raw_value({
                let mut value = chunk_value(json!({}), json!("stop"));
                value["usage"] = json!({"prompt_tokens": 12, "completion_tokens": 5});
                value
            }))
            .expect("finish chunk");
        assert_eq!(finish.len(), 1);
        assert!(matches!(
            finish[0],
            MessageEvent::ContentBlockStop { index: 0 }
        ));

        let tail_usage = protocol
            .apply(raw_value(json!({
                "id": "chatcmpl-stream-1",
                "object": "chat.completion.chunk",
                "model": "upstream-hidden-model",
                "choices": [],
                "usage": {
                    "prompt_tokens": 12,
                    "completion_tokens": 5,
                    "prompt_tokens_details": {"cached_tokens": 2}
                }
            })))
            .expect("usage tail chunk");
        assert!(tail_usage.is_empty());

        let terminal = protocol.apply(done_event()).expect("done event");
        assert_eq!(terminal.len(), 2);
        match &terminal[0] {
            MessageEvent::MessageDelta {
                stop_reason,
                stop_sequence,
                usage,
            } => {
                assert_eq!(stop_reason.as_deref(), Some("end_turn"));
                assert_eq!(stop_sequence.as_deref(), None);
                assert_eq!(usage.input, Some(10));
                assert_eq!(usage.output, Some(5));
                assert_eq!(usage.cache_read_input, Some(2));
                assert_eq!(usage.cache_creation_input, None);
            }
            other => panic!("expected MessageDelta, got {other:?}"),
        }
        assert!(matches!(terminal[1], MessageEvent::MessageStop));
    }

    #[test]
    fn stream_tools_buffer_until_identity_known_and_emit_valid_partial_json() {
        let mut protocol = OpenAiStreamProtocol::default();
        // No id yet: must not emit ContentBlockStart with an empty id.
        let early = protocol
            .apply(raw_value(chunk_value(
                json!({"tool_calls": [{
                    "index": 0,
                    "type": "function",
                    "function": {"name": "ba", "arguments": "{\"a\":"}
                }]}),
                Value::Null,
            )))
            .expect("early tool delta");
        assert_eq!(early.len(), 1);
        assert!(matches!(early[0], MessageEvent::MessageStart { .. }));

        // Repeated identical name before identity completes must not duplicate.
        let mut repeat_protocol = OpenAiStreamProtocol::default();
        let repeated_name = repeat_protocol
            .apply(raw_value(chunk_value(
                json!({"tool_calls": [
                    {"index": 0, "type": "function", "function": {"name": "ping"}},
                    {"index": 0, "type": "function", "function": {"name": "ping"}},
                    {"index": 0, "id": "ping-id"}
                ]}),
                Value::Null,
            )))
            .expect("repeat name");
        assert_eq!(repeated_name.len(), 2);
        assert!(matches!(
            &repeated_name[1],
            MessageEvent::ContentBlockStart {
                start: BlockStart::ToolUse { name, .. },
                ..
            } if name == "ping"
        ));

        let completed_identity = protocol
            .apply(raw_value(chunk_value(
                json!({"tool_calls": [{
                    "index": 0,
                    "id": "call-0",
                    "function": {"name": "sh", "arguments": "1}"}
                }, {
                    "index": 1,
                    "id": "call-1",
                    "type": "function",
                    "function": {"name": "now"}
                }]}),
                Value::Null,
            )))
            .expect("identity complete");
        assert_eq!(completed_identity.len(), 3);
        assert!(matches!(
            &completed_identity[0],
            MessageEvent::ContentBlockStart {
                index: 0,
                start: BlockStart::ToolUse { id, name }
            } if id == "call-0" && name == "bash"
        ));
        match &completed_identity[1] {
            MessageEvent::ContentBlockDelta {
                index: 0,
                delta: BlockDelta::InputJson { partial_json },
            } => assert_eq!(partial_json, "{\"a\":1}"),
            other => panic!("expected buffered input_json delta, got {other:?}"),
        }
        assert!(matches!(
            &completed_identity[2],
            MessageEvent::ContentBlockStart {
                index: 1,
                start: BlockStart::ToolUse { id, name }
            } if id == "call-1" && name == "now"
        ));

        let finish = protocol
            .apply(raw_value({
                let mut value = chunk_value(json!({}), json!("tool_calls"));
                value["usage"] = json!({"prompt_tokens": 20, "completion_tokens": 8});
                value
            }))
            .expect("tool finish");
        // Block 1 had no arguments -> explicit "{}" delta before closing blocks.
        assert!(finish.iter().any(|event| matches!(
            event,
            MessageEvent::ContentBlockDelta {
                index: 1,
                delta: BlockDelta::InputJson { partial_json }
            } if partial_json == "{}"
        )));
        assert!(
            finish
                .iter()
                .any(|event| matches!(event, MessageEvent::ContentBlockStop { index: 0 }))
        );
        assert!(
            finish
                .iter()
                .any(|event| matches!(event, MessageEvent::ContentBlockStop { index: 1 }))
        );
        assert!(
            !finish
                .iter()
                .any(|e| matches!(e, MessageEvent::MessageStop))
        );

        let terminal = protocol.apply(done_event()).expect("done");
        assert_eq!(terminal.len(), 2);
        assert!(matches!(
            &terminal[0],
            MessageEvent::MessageDelta { stop_reason, usage, .. }
                if stop_reason.as_deref() == Some("tool_use") && usage.output == Some(8)
        ));
        assert!(matches!(terminal[1], MessageEvent::MessageStop));
    }

    #[test]
    fn stream_rejects_protocol_violations_and_incomplete_tool_arguments() {
        // [DONE] without finish_reason.
        let mut protocol = OpenAiStreamProtocol::default();
        assert!(protocol.apply(done_event()).is_err());

        // Truncated tool JSON at finish must fail rather than emit MessageStop.
        let mut protocol = OpenAiStreamProtocol::default();
        protocol
            .apply(raw_value(chunk_value(
                json!({"tool_calls": [{
                    "index": 0, "id": "c1", "function": {"name": "f", "arguments": "{\"a\":"}
                }]}),
                Value::Null,
            )))
            .expect("partial tool start");
        assert!(
            protocol
                .apply(raw_value(chunk_value(json!({}), json!("tool_calls"))))
                .is_err()
        );

        // Missing name at finish must fail.
        let mut protocol = OpenAiStreamProtocol::default();
        protocol
            .apply(raw_value(chunk_value(
                json!({"tool_calls": [{"index": 0, "id": "c1"}]}),
                Value::Null,
            )))
            .expect("id without name");
        assert!(
            protocol
                .apply(raw_value(chunk_value(json!({}), json!("tool_calls"))))
                .is_err()
        );

        // Conflicting id, non-function type, content after finish, duplicate finish.
        let mut protocol = OpenAiStreamProtocol::default();
        protocol
            .apply(raw_value(chunk_value(
                json!({"tool_calls": [{"index": 0, "id": "c1", "function": {"name": "f"}}]}),
                Value::Null,
            )))
            .expect("tool");
        assert!(
            protocol
                .apply(raw_value(chunk_value(
                    json!({"tool_calls": [{"index": 0, "id": "other"}]}),
                    Value::Null,
                )))
                .is_err()
        );

        let mut protocol = OpenAiStreamProtocol::default();
        assert!(
            protocol
                .apply(raw_value(chunk_value(
                    json!({"tool_calls": [{"index": 0, "type": "custom", "function": {"name": "f"}}]}),
                    Value::Null,
                )))
                .is_err()
        );

        let mut protocol = OpenAiStreamProtocol::default();
        protocol
            .apply(raw_value(chunk_value(
                json!({"content": "ok"}),
                Value::Null,
            )))
            .expect("text");
        protocol
            .apply(raw_value(chunk_value(json!({}), json!("stop"))))
            .expect("finish");
        assert!(
            protocol
                .apply(raw_value(chunk_value(
                    json!({"content": "more"}),
                    Value::Null
                )))
                .is_err()
        );
        assert!(
            protocol
                .apply(raw_value(chunk_value(json!({}), json!("stop"))))
                .is_err()
        );

        // Different stream id, multiple choices, non-assistant role, named error event.
        let mut protocol = OpenAiStreamProtocol::default();
        protocol
            .apply(raw_value(chunk_value(json!({"content": "a"}), Value::Null)))
            .expect("first");
        let mut wrong_id = chunk_value(json!({"content": "b"}), Value::Null);
        wrong_id["id"] = json!("different-id");
        assert!(protocol.apply(raw_value(wrong_id)).is_err());
        assert!(
            protocol
                .apply(RawSseEvent {
                    event_type: "error".to_owned(),
                    data: b"{\"error\":\"overloaded\"}".to_vec(),
                })
                .is_err()
        );

        // Empty completion with finish_reason but no prior deltas still succeeds cleanly.
        let mut protocol = OpenAiStreamProtocol::default();
        let events = protocol
            .apply(raw_value(chunk_value(json!({}), json!("length"))))
            .expect("empty finish");
        assert_eq!(events.len(), 1);
        assert!(matches!(events[0], MessageEvent::MessageStart { .. }));
        let terminal = protocol.apply(done_event()).expect("empty done");
        assert!(matches!(terminal[0], MessageEvent::MessageDelta { .. }));
        assert!(matches!(terminal[1], MessageEvent::MessageStop));

        // Total tool arguments buffer is strictly bounded.
        let mut protocol = OpenAiStreamProtocol::default();
        let huge = "x".repeat(MAX_RESPONSE_BYTES);
        protocol
            .apply(raw_value(chunk_value(
                json!({"tool_calls": [{"index": 0, "function": {"arguments": huge}}]}),
                Value::Null,
            )))
            .expect("exact budget fits");
        assert!(
            protocol
                .apply(raw_value(chunk_value(
                    json!({"tool_calls": [{"index": 0, "function": {"arguments": "y"}}]}),
                    Value::Null,
                )))
                .is_err()
        );

        // Block count cap prevents unbounded per-tool bookkeeping.
        let mut protocol = OpenAiStreamProtocol::default();
        for index in 0..MAX_STREAM_BLOCKS {
            let value = json!({"tool_calls": [{"index": index, "id": format!("id-{index}"), "function": {"name": "f"}}]});
            protocol
                .apply(raw_value(chunk_value(value, Value::Null)))
                .expect("within block cap");
        }
        let overflow = json!({"tool_calls": [{"index": MAX_STREAM_BLOCKS, "id": "overflow", "function": {"name": "f"}}]});
        assert!(
            protocol
                .apply(raw_value(chunk_value(overflow, Value::Null)))
                .is_err()
        );
    }

    #[tokio::test]
    async fn http_request_sends_bearer_and_fixed_body_without_downstream_headers() {
        let observed = Arc::new(Mutex::new(None));
        let handler_observed = observed.clone();
        let app = Router::new().route(
            "/proxy/openai/v1/chat/completions",
            post(move |headers: HeaderMap, body: Bytes| {
                let handler_observed = handler_observed.clone();
                async move {
                    let parsed: Value = serde_json::from_slice(&body).expect("JSON body");
                    *handler_observed.lock().expect("observed") = Some((headers, parsed));
                    Json(complete_payload()).into_response()
                }
            }),
        );
        let server = MockServer::start(app).await;
        let provider =
            HttpOpenAiMessagesProvider::with_client(build_shared_client().expect("shared client"));
        let target = server.target("/proxy/openai/v1", ProviderProtocol::OpenAiCompatible);
        let credential = ChannelApiKey::new("sk-openai-upstream".to_owned());
        let messages = sample_messages();
        let tools = sample_tools();
        let response = provider
            .execute(request_for(
                &target,
                &credential,
                &messages,
                &tools,
                Some("system prompt"),
                false,
            ))
            .await
            .expect("non-stream invocation");
        let AnthropicResponse::Complete(result) = response else {
            panic!("expected complete response");
        };
        assert_eq!(result.logical_model, "logical-chat");
        assert_eq!(result.usage.input, Some(70));

        let (headers, body) = observed
            .lock()
            .expect("observed")
            .clone()
            .expect("captured request");
        assert_eq!(
            headers
                .get("authorization")
                .and_then(|value| value.to_str().ok()),
            Some("Bearer sk-openai-upstream")
        );
        assert!(headers.get("x-api-key").is_none());
        assert!(headers.get("anthropic-version").is_none());
        assert_eq!(body["model"], "upstream-openai-model");
    }

    #[tokio::test]
    async fn http_stream_handles_byte_split_multibyte_crlf_and_done_without_trailing_blank_line() {
        let sse = format!(
            ": keep-alive\r\n\r\n\
             data: {}\r\n\r\n\
             data: {}\n\n\
             event: chat.completion.chunk\ndata: {}\r\n\r\n\
             data: {}\r\n\r\n\
             data: [DONE]",
            chunk_value(json!({"role": "assistant", "content": ""}), Value::Null),
            chunk_value(json!({"content": "你"}), Value::Null),
            chunk_value(json!({"content": "好"}), Value::Null),
            {
                let mut value = chunk_value(json!({}), json!("stop"));
                value["usage"] = json!({"prompt_tokens": 9, "completion_tokens": 3});
                value
            }
        );
        // Split inside the multi-byte UTF-8 character and across JSON lines.
        let pos = sse.find('你').expect("find multibyte char") + 1;
        let raw = sse.as_bytes();
        let chunks = vec![
            raw[..pos].to_vec(),
            raw[pos..pos + 2].to_vec(),
            raw[pos + 2..].to_vec(),
        ];
        let app = Router::new().route(
            "/v1/chat/completions",
            post(move || {
                let chunks = chunks.clone();
                async move { sse_response(chunks) }
            }),
        );
        let server = MockServer::start(app).await;
        let provider =
            HttpOpenAiMessagesProvider::with_client(build_shared_client().expect("shared client"));
        let target = server.target("/v1", ProviderProtocol::OpenAiCompatible);
        let credential = ChannelApiKey::new("sk".to_owned());
        let messages = sample_messages();
        let tools = Vec::new();
        let response = provider
            .execute(request_for(
                &target,
                &credential,
                &messages,
                &tools,
                None,
                true,
            ))
            .await
            .expect("stream invocation");
        let events: Vec<MessageEvent> = collect_events(response)
            .await
            .into_iter()
            .collect::<Result<Vec<_>, _>>()
            .expect("all stream events succeed");
        assert!(matches!(events[0], MessageEvent::MessageStart { .. }));
        assert!(matches!(events.last(), Some(MessageEvent::MessageStop)));
        let text: String = events
            .iter()
            .filter_map(|event| match event {
                MessageEvent::ContentBlockDelta {
                    delta: BlockDelta::Text { text },
                    ..
                } => Some(text.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(text, "你好");
        assert_eq!(
            events
                .iter()
                .filter(|e| matches!(e, MessageEvent::MessageDelta { .. }))
                .count(),
            1
        );
    }

    #[tokio::test]
    async fn http_stream_without_done_reports_error_and_never_message_stop() {
        let incomplete = format!(
            "data: {}\n\ndata: {}\n\n",
            chunk_value(json!({"content": "partial"}), Value::Null),
            chunk_value(json!({}), json!("length"))
        );
        let app = Router::new().route(
            "/v1/chat/completions",
            post(move || {
                let body = incomplete.clone();
                async move { sse_response(vec![body.into_bytes()]) }
            }),
        );
        let server = MockServer::start(app).await;
        let provider =
            HttpOpenAiMessagesProvider::with_client(build_shared_client().expect("shared client"));
        let target = server.target("/v1", ProviderProtocol::OpenAiCompatible);
        let credential = ChannelApiKey::new("sk".to_owned());
        let messages = sample_messages();
        let tools = Vec::new();
        let response = provider
            .execute(request_for(
                &target,
                &credential,
                &messages,
                &tools,
                None,
                true,
            ))
            .await
            .expect("stream started");
        let items = collect_events(response).await;
        assert!(
            items
                .iter()
                .all(|item| !matches!(item, Ok(MessageEvent::MessageStop)))
        );
        let last = items.last().expect("non-empty stream result");
        assert!(matches!(
            last,
            Err(error) if error.kind == ProviderErrorKind::InvalidResponse
        ));
    }

    #[tokio::test]
    async fn http_status_and_content_type_errors_map_without_exposing_upstream_body() {
        for (status, expected_kind) in [
            (StatusCode::UNAUTHORIZED, ProviderErrorKind::Unauthorized),
            (StatusCode::FORBIDDEN, ProviderErrorKind::Unauthorized),
            (
                StatusCode::TOO_MANY_REQUESTS,
                ProviderErrorKind::RateLimited,
            ),
            (StatusCode::BAD_REQUEST, ProviderErrorKind::Rejected),
            (StatusCode::NOT_FOUND, ProviderErrorKind::Rejected),
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                ProviderErrorKind::Unavailable,
            ),
            (
                StatusCode::SERVICE_UNAVAILABLE,
                ProviderErrorKind::Unavailable,
            ),
        ] {
            let app = Router::new().route(
                "/v1/chat/completions",
                post(move || async move {
                    (
                        status,
                        [(CONTENT_TYPE, "application/json")],
                        r#"{"error":{"message":"do-not-leak-this-secret"}}"#,
                    )
                        .into_response()
                }),
            );
            let server = MockServer::start(app).await;
            let provider = HttpOpenAiMessagesProvider::with_client(
                build_shared_client().expect("shared client"),
            );
            let target = server.target("/v1", ProviderProtocol::OpenAiCompatible);
            let credential = ChannelApiKey::new("sk".to_owned());
            let messages = sample_messages();
            let tools = Vec::new();
            let error = provider
                .execute(request_for(
                    &target,
                    &credential,
                    &messages,
                    &tools,
                    None,
                    false,
                ))
                .await
                .err()
                .expect("status must fail");
            assert_eq!(error.kind, expected_kind, "status {status}");
            assert!(!error.before_send);
        }

        // Wrong content type fails before body parsing.
        let app = Router::new().route(
            "/v1/chat/completions",
            post(|| async {
                (
                    [(CONTENT_TYPE, "text/plain")],
                    serde_json::to_string(&complete_payload()).expect("json string"),
                )
                    .into_response()
            }),
        );
        let server = MockServer::start(app).await;
        let provider =
            HttpOpenAiMessagesProvider::with_client(build_shared_client().expect("shared client"));
        let target = server.target("/v1", ProviderProtocol::OpenAiCompatible);
        let credential = ChannelApiKey::new("sk".to_owned());
        let messages = sample_messages();
        let tools = Vec::new();
        let result = provider
            .execute(request_for(
                &target,
                &credential,
                &messages,
                &tools,
                None,
                false,
            ))
            .await;
        assert_invalid(result);
    }
}
