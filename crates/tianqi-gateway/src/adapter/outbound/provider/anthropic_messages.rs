use std::{collections::BTreeMap, time::Duration};

use async_trait::async_trait;
use reqwest::{StatusCode, header::CONTENT_TYPE};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use url::Url;

use super::model_discovery::ValidatedDnsResolver;
use crate::{
    application::llm::{
        AnthropicProvider, AnthropicRequest, AnthropicResponse, AnthropicStream,
        AnthropicStreamItem, BlockDelta, BlockStart, ContentBlock, InputMessage, MessageEvent,
        MessageResult, MessageRole, ProviderError, ProviderErrorKind, ResponseBlock,
        ThinkingConfig, ToolDefinition,
    },
    domain::{quota::TokenUsage, snapshot::RouteSelection},
};

const CONNECT_TIMEOUT: Duration = Duration::from_secs(3);
pub(super) const RESPONSE_HEADERS_TIMEOUT: Duration = Duration::from_secs(30);
pub(super) const STREAM_IDLE_TIMEOUT: Duration = Duration::from_secs(60);
pub(super) const MAX_RESPONSE_BYTES: usize = 2 * 1024 * 1024;
const MAX_SSE_EVENT_BYTES: usize = 1024 * 1024;
const MAX_SSE_LINE_BYTES: usize = 64 * 1024;
const ANTHROPIC_VERSION: &str = "2023-06-01";

/// Shared client policy for model providers: no proxy, no unreviewed redirects,
/// validated DNS at connect time and a bounded connect timeout. There is
/// deliberately no whole-request timeout so healthy streams can last.
pub(super) fn build_shared_client() -> Result<reqwest::Client, ProviderError> {
    reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .no_proxy()
        .connect_timeout(CONNECT_TIMEOUT)
        .dns_resolver2(ValidatedDnsResolver)
        .build()
        .map_err(|_| ProviderError::before_send(ProviderErrorKind::Unavailable))
}

/// One client is constructed by the composition root and shared by invocations.
/// There is deliberately no whole-request timeout on the client: response-header
/// and per-chunk deadlines are applied separately so a healthy stream can last.
pub(crate) struct HttpAnthropicProvider {
    client: reqwest::Client,
}

impl HttpAnthropicProvider {
    #[cfg(test)]
    pub(crate) fn new() -> Result<Self, ProviderError> {
        Ok(Self {
            client: build_shared_client()?,
        })
    }

    pub(crate) fn with_client(client: reqwest::Client) -> Self {
        Self { client }
    }

    fn build_request(
        &self,
        request: &AnthropicRequest<'_>,
    ) -> Result<reqwest::Request, ProviderError> {
        let url = messages_url(request.target)?;
        let body = serde_json::to_vec(&UpstreamRequest::from(request))
            .map_err(|_| ProviderError::before_send(ProviderErrorKind::Rejected))?;
        self.client
            .post(url)
            .header(CONTENT_TYPE, "application/json")
            .header("x-api-key", request.credential.as_str())
            .header("anthropic-version", ANTHROPIC_VERSION)
            .body(body)
            .build()
            .map_err(|_| ProviderError::before_send(ProviderErrorKind::Rejected))
    }
}

#[async_trait]
impl AnthropicProvider for HttpAnthropicProvider {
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
            // Do not consume or retain an upstream error body. In particular, it
            // must not become a log message or a downstream provider error.
            return Err(map_status(response.status()));
        }

        validate_response_content_type(&response, request.stream)?;

        if request.stream {
            Ok(AnthropicResponse::Stream(sse_stream(response)))
        } else {
            let body = read_complete_body(response).await?;
            parse_complete_message(&body, request.logical_model).map(AnthropicResponse::Complete)
        }
    }
}

pub(super) fn validate_response_content_type(
    response: &reqwest::Response,
    stream: bool,
) -> Result<(), ProviderError> {
    let expected = if stream {
        "text/event-stream"
    } else {
        "application/json"
    };
    let matches = response
        .headers()
        .get(CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.split(';').next())
        .is_some_and(|value| value.trim().eq_ignore_ascii_case(expected));
    if matches {
        Ok(())
    } else {
        Err(invalid_response())
    }
}

#[derive(Serialize)]
struct UpstreamRequest<'a> {
    model: &'a str,
    messages: Vec<UpstreamMessage<'a>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    system: Option<&'a str>,
    max_tokens: u32,
    stream: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    thinking: Option<UpstreamThinking>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    tools: Vec<UpstreamTool<'a>>,
}

#[derive(Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum UpstreamThinking {
    Disabled,
    Enabled {
        budget_tokens: u32,
        display: &'static str,
    },
}

#[derive(Serialize)]
struct UpstreamMessage<'a> {
    role: &'static str,
    content: Vec<UpstreamBlock<'a>>,
}

#[derive(Serialize)]
struct UpstreamTool<'a> {
    name: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    description: Option<&'a str>,
    input_schema: &'a Value,
}

#[derive(Serialize)]
#[serde(tag = "type")]
enum UpstreamBlock<'a> {
    #[serde(rename = "text")]
    Text { text: &'a str },
    #[serde(rename = "thinking")]
    Thinking {
        thinking: &'a str,
        signature: &'a str,
    },
    #[serde(rename = "redacted_thinking")]
    RedactedThinking { data: &'a str },
    #[serde(rename = "image")]
    Image { source: UpstreamImageSource<'a> },
    #[serde(rename = "tool_use")]
    ToolUse {
        id: &'a str,
        name: &'a str,
        input: &'a Value,
    },
    #[serde(rename = "tool_result")]
    ToolResult {
        tool_use_id: &'a str,
        content: &'a str,
        is_error: bool,
    },
}

#[derive(Serialize)]
struct UpstreamImageSource<'a> {
    #[serde(rename = "type")]
    kind: &'static str,
    media_type: &'static str,
    data: &'a str,
}

impl<'a> From<&AnthropicRequest<'a>> for UpstreamRequest<'a> {
    fn from(request: &AnthropicRequest<'a>) -> Self {
        Self {
            model: &request.target.upstream_model,
            messages: request.messages.iter().map(UpstreamMessage::from).collect(),
            system: request.system,
            max_tokens: request.max_tokens,
            stream: request.stream,
            // An omitted preference lets the provider use its model default;
            // explicit disabled and enabled retain their distinct meanings.
            thinking: match request.thinking {
                None => None,
                Some(ThinkingConfig::Disabled) => Some(UpstreamThinking::Disabled),
                Some(ThinkingConfig::Enabled {
                    budget_tokens,
                    display,
                }) => Some(UpstreamThinking::Enabled {
                    budget_tokens,
                    display: display.as_str(),
                }),
            },
            tools: request.tools.iter().map(UpstreamTool::from).collect(),
        }
    }
}

impl<'a> From<&'a ToolDefinition> for UpstreamTool<'a> {
    fn from(tool: &'a ToolDefinition) -> Self {
        Self {
            name: &tool.name,
            description: tool.description.as_deref(),
            input_schema: &tool.input_schema,
        }
    }
}

impl<'a> From<&'a InputMessage> for UpstreamMessage<'a> {
    fn from(message: &'a InputMessage) -> Self {
        Self {
            role: match message.role {
                MessageRole::User => "user",
                MessageRole::Assistant => "assistant",
            },
            content: message.content.iter().map(UpstreamBlock::from).collect(),
        }
    }
}

impl<'a> From<&'a ContentBlock> for UpstreamBlock<'a> {
    fn from(block: &'a ContentBlock) -> Self {
        match block {
            ContentBlock::Text { text } => Self::Text { text },
            ContentBlock::Thinking {
                thinking,
                signature,
            } => Self::Thinking {
                thinking,
                signature,
            },
            ContentBlock::RedactedThinking { data } => Self::RedactedThinking { data },
            ContentBlock::Image { media_type, data } => Self::Image {
                source: UpstreamImageSource {
                    kind: "base64",
                    media_type: media_type.as_str(),
                    data,
                },
            },
            ContentBlock::ToolUse { id, name, input } => Self::ToolUse { id, name, input },
            ContentBlock::ToolResult {
                tool_use_id,
                content,
                is_error,
            } => Self::ToolResult {
                tool_use_id,
                content,
                is_error: *is_error,
            },
        }
    }
}

fn messages_url(target: &RouteSelection) -> Result<Url, ProviderError> {
    let base = target.base_url.url();
    let path_is_v1 = base.path().trim_end_matches('/').ends_with("/v1");
    let appended = if path_is_v1 {
        &["messages"][..]
    } else {
        &["v1", "messages"][..]
    };
    let mut url = base.clone();
    url.path_segments_mut()
        .map_err(|_| ProviderError::before_send(ProviderErrorKind::Rejected))?
        .pop_if_empty()
        .extend(appended.iter().copied());
    Ok(url)
}

pub(super) fn map_status(status: StatusCode) -> ProviderError {
    let kind = match status.as_u16() {
        401 | 403 => ProviderErrorKind::Unauthorized,
        429 => ProviderErrorKind::RateLimited,
        400..=499 => ProviderErrorKind::Rejected,
        _ => ProviderErrorKind::Unavailable,
    };
    ProviderError::after_send(kind)
}

pub(super) fn map_reqwest_error(error: reqwest::Error) -> ProviderError {
    ProviderError::after_send(if error.is_timeout() {
        ProviderErrorKind::Timeout
    } else {
        ProviderErrorKind::Unavailable
    })
}

pub(super) const fn invalid_response() -> ProviderError {
    ProviderError::after_send(ProviderErrorKind::InvalidResponse)
}

pub(super) const fn stream_timeout() -> ProviderError {
    ProviderError::after_send(ProviderErrorKind::Timeout)
}

pub(super) async fn read_complete_body(
    mut response: reqwest::Response,
) -> Result<Vec<u8>, ProviderError> {
    if response
        .content_length()
        .is_some_and(|length| length > MAX_RESPONSE_BYTES as u64)
    {
        return Err(invalid_response());
    }

    let mut body = Vec::new();
    loop {
        let chunk = tokio::time::timeout(STREAM_IDLE_TIMEOUT, response.chunk())
            .await
            .map_err(|_| stream_timeout())?
            .map_err(map_reqwest_error)?;
        match chunk {
            Some(chunk) => {
                if body.len().saturating_add(chunk.len()) > MAX_RESPONSE_BYTES {
                    return Err(invalid_response());
                }
                body.extend_from_slice(&chunk);
            }
            None => return Ok(body),
        }
    }
}

#[derive(Deserialize)]
struct CompleteMessage {
    id: String,
    #[serde(rename = "type")]
    kind: String,
    role: String,
    model: String,
    content: Vec<CompleteBlock>,
    stop_reason: Option<String>,
    stop_sequence: Option<String>,
    usage: Value,
}

#[derive(Deserialize)]
#[serde(tag = "type")]
enum CompleteBlock {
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
        input: Value,
    },
}

fn parse_complete_message(
    body: &[u8],
    logical_model: &str,
) -> Result<MessageResult, ProviderError> {
    let message: CompleteMessage = serde_json::from_slice(body).map_err(|_| invalid_response())?;
    validate_message_identity(&message.id, &message.kind, &message.role, &message.model)?;
    let content = message
        .content
        .into_iter()
        .map(|block| match block {
            CompleteBlock::Text { text } => Ok(ResponseBlock::Text { text }),
            CompleteBlock::Thinking {
                thinking,
                signature,
            } => Ok(ResponseBlock::Thinking {
                thinking,
                signature,
            }),
            CompleteBlock::RedactedThinking { data } => {
                if data.is_empty() {
                    return Err(invalid_response());
                }
                Ok(ResponseBlock::RedactedThinking { data })
            }
            CompleteBlock::ToolUse { id, name, input } => {
                validate_tool_call(&id, &name, &input)?;
                Ok(ResponseBlock::ToolUse { id, name, input })
            }
        })
        .collect::<Result<Vec<_>, ProviderError>>()?;
    Ok(MessageResult {
        id: message.id,
        logical_model: logical_model.to_owned(),
        content,
        stop_reason: message.stop_reason,
        stop_sequence: message.stop_sequence,
        usage: parse_usage(&message.usage, UsageKind::Complete)?,
    })
}

pub(super) fn validate_tool_call(id: &str, name: &str, input: &Value) -> Result<(), ProviderError> {
    if id.is_empty()
        || name.is_empty()
        || id.chars().any(char::is_control)
        || name.chars().any(char::is_control)
        || !input.is_object()
    {
        return Err(invalid_response());
    }
    Ok(())
}

fn validate_message_identity(
    id: &str,
    kind: &str,
    role: &str,
    model: &str,
) -> Result<(), ProviderError> {
    if id.is_empty() || kind != "message" || role != "assistant" || model.is_empty() {
        return Err(invalid_response());
    }
    Ok(())
}

#[derive(Clone, Copy)]
enum UsageKind {
    Complete,
    Delta,
}

fn parse_usage(value: &Value, kind: UsageKind) -> Result<TokenUsage, ProviderError> {
    let object = value.as_object().ok_or_else(invalid_response)?;
    let input = match kind {
        UsageKind::Complete => Some(required_usage_value(object, "input_tokens")?),
        UsageKind::Delta => optional_usage_value(object, "input_tokens")?,
    };
    Ok(TokenUsage {
        input,
        output: Some(required_usage_value(object, "output_tokens")?),
        cache_creation_input: optional_usage_value(object, "cache_creation_input_tokens")?,
        cache_read_input: optional_usage_value(object, "cache_read_input_tokens")?,
    })
}

fn required_usage_value(object: &Map<String, Value>, key: &str) -> Result<i64, ProviderError> {
    let value = object.get(key).ok_or_else(invalid_response)?;
    usage_number(value)
}

fn optional_usage_value(
    object: &Map<String, Value>,
    key: &str,
) -> Result<Option<i64>, ProviderError> {
    match object.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(value) => usage_number(value).map(Some),
    }
}

fn usage_number(value: &Value) -> Result<i64, ProviderError> {
    let value = value.as_u64().ok_or_else(invalid_response)?;
    i64::try_from(value).map_err(|_| invalid_response())
}

/// Incremental SSE decoder. Only an unfinished line and the current event are
/// retained; complete lines in a network chunk are processed without copying the
/// whole chunk or queueing an unbounded number of decoded events.
#[derive(Default)]
pub(super) struct SseParser {
    line: Vec<u8>,
    event_type: Option<String>,
    data: Vec<u8>,
    data_lines: usize,
    event_bytes: usize,
    has_dispatch_fields: bool,
}

impl SseParser {
    pub(super) fn push_segment(
        &mut self,
        segment: &[u8],
        terminated: bool,
    ) -> Result<Option<RawSseEvent>, ProviderError> {
        if !terminated {
            self.append_line_segment(segment)?;
            return Ok(None);
        }

        if self.line.is_empty() {
            return self.process_line(segment);
        }
        self.append_line_segment(segment)?;
        let line = std::mem::take(&mut self.line);
        self.process_line(&line)
    }

    fn append_line_segment(&mut self, segment: &[u8]) -> Result<(), ProviderError> {
        if self.line.len().saturating_add(segment.len()) > MAX_SSE_LINE_BYTES {
            return Err(invalid_response());
        }
        self.line.extend_from_slice(segment);
        Ok(())
    }

    fn process_line(&mut self, line: &[u8]) -> Result<Option<RawSseEvent>, ProviderError> {
        if line.len() > MAX_SSE_LINE_BYTES {
            return Err(invalid_response());
        }
        let line = match line.last() {
            Some(b'\r') => &line[..line.len() - 1],
            _ => line,
        };
        self.event_bytes = self
            .event_bytes
            .saturating_add(line.len().saturating_add(1));
        if self.event_bytes > MAX_SSE_EVENT_BYTES {
            return Err(invalid_response());
        }

        if line.is_empty() {
            return self.dispatch_event();
        }
        if line.starts_with(b":") {
            return Ok(None);
        }

        let (field, value) = match line.iter().position(|byte| *byte == b':') {
            Some(colon) => (&line[..colon], &line[colon + 1..]),
            None => (line, &[][..]),
        };
        let value = value.strip_prefix(b" ").unwrap_or(value);
        match field {
            b"event" => {
                let value = std::str::from_utf8(value).map_err(|_| invalid_response())?;
                self.event_type = Some(value.to_owned());
                self.has_dispatch_fields = true;
            }
            b"data" => {
                if self.data_lines > 0 {
                    self.data.push(b'\n');
                }
                self.data.extend_from_slice(value);
                self.data_lines += 1;
                self.has_dispatch_fields = true;
            }
            _ => {
                // SSE id, retry, and extension fields do not alter the fixed
                // Anthropic operation and are never forwarded downstream.
            }
        }
        Ok(None)
    }

    fn dispatch_event(&mut self) -> Result<Option<RawSseEvent>, ProviderError> {
        self.event_bytes = 0;
        if !self.has_dispatch_fields {
            self.event_type = None;
            self.data.clear();
            self.data_lines = 0;
            return Ok(None);
        }
        self.has_dispatch_fields = false;
        self.data_lines = 0;
        Ok(Some(RawSseEvent {
            event_type: self.event_type.take().unwrap_or_default(),
            data: std::mem::take(&mut self.data),
        }))
    }

    pub(super) fn finish(&mut self) -> Result<Option<RawSseEvent>, ProviderError> {
        if !self.line.is_empty() {
            let line = std::mem::take(&mut self.line);
            if let Some(event) = self.process_line(&line)? {
                return Ok(Some(event));
            }
        }
        self.dispatch_event()
    }
}

pub(super) struct RawSseEvent {
    pub(super) event_type: String,
    pub(super) data: Vec<u8>,
}

#[derive(Default)]
struct StreamProtocol {
    started: bool,
    message_delta_seen: bool,
    next_index: u32,
    open_blocks: BTreeMap<u32, OpenBlockKind>,
}

#[derive(Clone, Copy)]
enum OpenBlockKind {
    Text,
    Thinking,
    RedactedThinking,
    ToolUse,
}

impl StreamProtocol {
    fn apply(&mut self, raw: RawSseEvent) -> Result<MessageEvent, ProviderError> {
        match raw.event_type.as_str() {
            "message_start" => self.message_start(&raw.data),
            "content_block_start" => self.content_block_start(&raw.data),
            "content_block_delta" => self.content_block_delta(&raw.data),
            "content_block_stop" => self.content_block_stop(&raw.data),
            "message_delta" => self.message_delta(&raw.data),
            "message_stop" => self.message_stop(&raw.data),
            "ping" => {
                let event: PingEvent = parse_event_data(&raw.data)?;
                require_event_type(&event.kind, "ping")?;
                Ok(MessageEvent::Ping)
            }
            _ => Err(invalid_response()),
        }
    }

    fn message_start(&mut self, data: &[u8]) -> Result<MessageEvent, ProviderError> {
        if self.started {
            return Err(invalid_response());
        }
        let event: MessageStartEvent = parse_event_data(data)?;
        require_event_type(&event.kind, "message_start")?;
        validate_message_identity(
            &event.message.id,
            &event.message.kind,
            &event.message.role,
            &event.message.model,
        )?;
        if !event.message.content.is_empty() {
            // ContentBlockStart has no initial text in the internal contract, so
            // accepting non-empty initial content would silently discard text.
            return Err(invalid_response());
        }
        let usage = parse_usage(&event.message.usage, UsageKind::Complete)?;
        self.started = true;
        Ok(MessageEvent::MessageStart {
            id: event.message.id,
            usage,
        })
    }

    fn content_block_start(&mut self, data: &[u8]) -> Result<MessageEvent, ProviderError> {
        self.ensure_content_allowed()?;
        let event: ContentBlockStartEvent = parse_event_data(data)?;
        require_event_type(&event.kind, "content_block_start")?;
        if event.index != self.next_index {
            return Err(invalid_response());
        }
        let (start, kind) = match event.content_block {
            StartBlock::Text { text } => {
                if !text.is_empty() {
                    return Err(invalid_response());
                }
                (BlockStart::Text, OpenBlockKind::Text)
            }
            StartBlock::Thinking {
                thinking,
                signature,
            } => (
                BlockStart::Thinking {
                    thinking,
                    signature: signature.unwrap_or_default(),
                },
                OpenBlockKind::Thinking,
            ),
            StartBlock::RedactedThinking { data } => {
                if data.is_empty() {
                    return Err(invalid_response());
                }
                (
                    BlockStart::RedactedThinking { data },
                    OpenBlockKind::RedactedThinking,
                )
            }
            StartBlock::ToolUse { id, name, input } => {
                if id.is_empty()
                    || name.is_empty()
                    || id.chars().any(char::is_control)
                    || name.chars().any(char::is_control)
                    || input.as_ref().is_some_and(|input| {
                        !input.is_null() && !input.as_object().is_some_and(Map::is_empty)
                    })
                {
                    return Err(invalid_response());
                }
                (BlockStart::ToolUse { id, name }, OpenBlockKind::ToolUse)
            }
        };
        self.next_index = self
            .next_index
            .checked_add(1)
            .ok_or_else(invalid_response)?;
        self.open_blocks.insert(event.index, kind);
        Ok(MessageEvent::ContentBlockStart {
            index: event.index,
            start,
        })
    }

    fn content_block_delta(&mut self, data: &[u8]) -> Result<MessageEvent, ProviderError> {
        self.ensure_content_allowed()?;
        let event: ContentBlockDeltaEvent = parse_event_data(data)?;
        require_event_type(&event.kind, "content_block_delta")?;
        let Some(kind) = self.open_blocks.get(&event.index).copied() else {
            return Err(invalid_response());
        };
        let delta = match event.delta {
            StreamDelta::Text { text } => {
                if !matches!(kind, OpenBlockKind::Text) {
                    return Err(invalid_response());
                }
                BlockDelta::Text { text }
            }
            StreamDelta::Thinking { thinking } => {
                if !matches!(kind, OpenBlockKind::Thinking) {
                    return Err(invalid_response());
                }
                BlockDelta::Thinking { thinking }
            }
            StreamDelta::Signature { signature } => {
                if !matches!(kind, OpenBlockKind::Thinking) {
                    return Err(invalid_response());
                }
                BlockDelta::Signature { signature }
            }
            StreamDelta::InputJson { partial_json } => {
                if !matches!(kind, OpenBlockKind::ToolUse) {
                    return Err(invalid_response());
                }
                BlockDelta::InputJson { partial_json }
            }
        };
        Ok(MessageEvent::ContentBlockDelta {
            index: event.index,
            delta,
        })
    }

    fn content_block_stop(&mut self, data: &[u8]) -> Result<MessageEvent, ProviderError> {
        self.ensure_content_allowed()?;
        let event: ContentBlockStopEvent = parse_event_data(data)?;
        require_event_type(&event.kind, "content_block_stop")?;
        if self.open_blocks.remove(&event.index).is_none() {
            return Err(invalid_response());
        }
        Ok(MessageEvent::ContentBlockStop { index: event.index })
    }

    fn message_delta(&mut self, data: &[u8]) -> Result<MessageEvent, ProviderError> {
        if !self.started || self.message_delta_seen || !self.open_blocks.is_empty() {
            return Err(invalid_response());
        }
        let event: MessageDeltaEvent = parse_event_data(data)?;
        require_event_type(&event.kind, "message_delta")?;
        let usage = parse_usage(&event.usage, UsageKind::Delta)?;
        self.message_delta_seen = true;
        Ok(MessageEvent::MessageDelta {
            stop_reason: event.delta.stop_reason,
            stop_sequence: event.delta.stop_sequence,
            usage,
        })
    }

    fn message_stop(&mut self, data: &[u8]) -> Result<MessageEvent, ProviderError> {
        if !self.started || !self.open_blocks.is_empty() {
            return Err(invalid_response());
        }
        let event: MessageStopEvent = parse_event_data(data)?;
        require_event_type(&event.kind, "message_stop")?;
        Ok(MessageEvent::MessageStop)
    }

    fn ensure_content_allowed(&self) -> Result<(), ProviderError> {
        if !self.started || self.message_delta_seen {
            return Err(invalid_response());
        }
        Ok(())
    }
}

#[derive(Deserialize)]
struct MessageStartEvent {
    #[serde(rename = "type")]
    kind: String,
    message: MessageStartMessage,
}

#[derive(Deserialize)]
struct MessageStartMessage {
    id: String,
    #[serde(rename = "type")]
    kind: String,
    role: String,
    model: String,
    content: Vec<Value>,
    usage: Value,
}

#[derive(Deserialize)]
struct ContentBlockStartEvent {
    #[serde(rename = "type")]
    kind: String,
    index: u32,
    content_block: StartBlock,
}

#[derive(Deserialize)]
struct ContentBlockDeltaEvent {
    #[serde(rename = "type")]
    kind: String,
    index: u32,
    delta: StreamDelta,
}

#[derive(Deserialize)]
#[serde(tag = "type")]
enum StartBlock {
    #[serde(rename = "text")]
    Text { text: String },
    #[serde(rename = "thinking")]
    Thinking {
        thinking: String,
        #[serde(default)]
        signature: Option<String>,
    },
    #[serde(rename = "redacted_thinking")]
    RedactedThinking { data: String },
    #[serde(rename = "tool_use")]
    ToolUse {
        id: String,
        name: String,
        #[serde(default)]
        input: Option<Value>,
    },
}

#[derive(Deserialize)]
#[serde(tag = "type")]
enum StreamDelta {
    #[serde(rename = "text_delta")]
    Text { text: String },
    #[serde(rename = "thinking_delta")]
    Thinking { thinking: String },
    #[serde(rename = "signature_delta")]
    Signature { signature: String },
    #[serde(rename = "input_json_delta")]
    InputJson { partial_json: String },
}

#[derive(Deserialize)]
struct ContentBlockStopEvent {
    #[serde(rename = "type")]
    kind: String,
    index: u32,
}

#[derive(Deserialize)]
struct MessageDeltaEvent {
    #[serde(rename = "type")]
    kind: String,
    delta: MessageDeltaBody,
    usage: Value,
}

#[derive(Deserialize)]
struct MessageDeltaBody {
    stop_reason: Option<String>,
    stop_sequence: Option<String>,
}

#[derive(Deserialize)]
struct MessageStopEvent {
    #[serde(rename = "type")]
    kind: String,
}

#[derive(Deserialize)]
struct PingEvent {
    #[serde(rename = "type")]
    kind: String,
}

fn parse_event_data<T: for<'de> Deserialize<'de>>(data: &[u8]) -> Result<T, ProviderError> {
    serde_json::from_slice(data).map_err(|_| invalid_response())
}

fn require_event_type(actual: &str, expected: &str) -> Result<(), ProviderError> {
    if actual != expected {
        return Err(invalid_response());
    }
    Ok(())
}

fn sse_stream(response: reqwest::Response) -> AnthropicStream {
    let stream = async_stream::try_stream! {
        let mut response = response;
        let mut parser = SseParser::default();
        let mut protocol = StreamProtocol::default();

        'upstream: loop {
            let chunk = tokio::time::timeout(STREAM_IDLE_TIMEOUT, response.chunk())
                .await
                .map_err(|_| stream_timeout())?
                .map_err(map_reqwest_error)?;
            let Some(chunk) = chunk else {
                if let Some(raw) = parser.finish()? {
                    let event = protocol.apply(raw)?;
                    let terminal = matches!(event, MessageEvent::MessageStop);
                    yield AnthropicStreamItem { event };
                    if terminal {
                        break 'upstream;
                    }
                }
                Err(invalid_response())?;
                break 'upstream;
            };

            let mut offset = 0;
            while offset < chunk.len() {
                let remaining = &chunk[offset..];
                if let Some(relative_end) = remaining.iter().position(|byte| *byte == b'\n') {
                    let end = offset + relative_end;
                    let raw = parser.push_segment(&chunk[offset..end], true)?;
                    offset = end + 1;
                    if let Some(raw) = raw {
                        let event = protocol.apply(raw)?;
                        let terminal = matches!(event, MessageEvent::MessageStop);
                        yield AnthropicStreamItem { event };
                        if terminal {
                            break 'upstream;
                        }
                    }
                } else {
                    parser.push_segment(remaining, false)?;
                    offset = chunk.len();
                }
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
        http::{HeaderMap, StatusCode},
        response::{IntoResponse, Response},
        routing::post,
    };
    use futures_util::StreamExt as _;
    use serde_json::json;
    use tokio::task::JoinHandle;
    use uuid::Uuid;

    use super::*;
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
                .expect("bind local Anthropic mock");
            let address = listener.local_addr().expect("local mock address");
            let task = tokio::spawn(async move {
                axum::serve(listener, app)
                    .await
                    .expect("serve local Anthropic mock");
            });
            Self { address, task }
        }

        fn target(&self, path: &str) -> RouteSelection {
            target(&format!("http://{}{path}", self.address))
        }
    }

    impl Drop for MockServer {
        fn drop(&mut self) {
            self.task.abort();
        }
    }

    fn target(base_url: &str) -> RouteSelection {
        RouteSelection {
            route_id: Uuid::new_v4(),
            model_id: Uuid::new_v4(),
            provider_id: Uuid::new_v4(),
            channel_id: Uuid::new_v4(),
            channel_name: "local-test-channel".to_owned(),
            channel_model_id: Uuid::new_v4(),
            protocol: ProviderProtocol::AnthropicMessages,
            base_url: ProviderBaseUrl::parse(base_url).expect("valid test base URL"),
            upstream_model: "claude-upstream".to_owned(),
            max_output_tokens: 4096,
            max_context_tokens: 32_000,
            matched_group_id: None,
            route_priority: None,
            selection: crate::domain::snapshot::RouteSelectionKind::Default,
        }
    }

    async fn execute(
        provider: &HttpAnthropicProvider,
        target: &RouteSelection,
        credential: &ChannelApiKey,
        stream: bool,
    ) -> Result<AnthropicResponse, ProviderError> {
        let messages = vec![
            InputMessage {
                role: MessageRole::User,
                content: vec![ContentBlock::Text {
                    text: "Hello".to_owned(),
                }],
            },
            InputMessage {
                role: MessageRole::Assistant,
                content: vec![ContentBlock::Text {
                    text: "Hi".to_owned(),
                }],
            },
        ];
        let tools = Vec::new();
        provider
            .execute(AnthropicRequest {
                target,
                logical_model: "logical-chat",
                credential,
                messages: &messages,
                system: Some("Be concise"),
                tools: &tools,
                thinking: None,
                max_tokens: 64,
                stream,
            })
            .await
    }

    fn complete_json() -> Value {
        json!({
            "id": "msg_complete",
            "type": "message",
            "role": "assistant",
            "model": "upstream-response-model",
            "content": [
                {"type": "text", "text": "Hello, "},
                {"type": "text", "text": "world"}
            ],
            "stop_reason": "stop_sequence",
            "stop_sequence": "END",
            "usage": {
                "input_tokens": 11,
                "output_tokens": 7,
                "cache_creation_input_tokens": 3,
                "cache_read_input_tokens": 2
            }
        })
    }

    fn message_start() -> String {
        concat!(
            "event: message_start\r\n",
            "data: {\"type\":\"message_start\",\"message\":{",
            "\"id\":\"msg_stream\",\"type\":\"message\",\"role\":\"assistant\",",
            "\"model\":\"upstream-hidden\",\"content\":[],",
            "\"usage\":{\"input_tokens\":9,\"output_tokens\":0,",
            "\"cache_creation_input_tokens\":1,\"cache_read_input_tokens\":2}}}\r\n\r\n"
        )
        .to_owned()
    }

    fn valid_sse() -> String {
        let mut stream = String::from(": local comment\r\n\r\n");
        stream.push_str(&message_start());
        stream.push_str(concat!(
            "event: ping\n",
            "data: {\"type\":\"ping\"}\n\n",
            "event: content_block_start\r\n",
            "data: {\"type\":\"content_block_start\",\"index\":0,",
            "\"content_block\":{\"type\":\"text\",\"text\":\"\"}}\r\n\r\n",
            "event: content_block_delta\r\n",
            "data: {\"type\":\"content_block_delta\",\r\n",
            "data:  \"index\":0,\r\n",
            "data:  \"delta\":{\"type\":\"text_delta\",\"text\":\"你好\"}}\r\n\r\n",
            "event: content_block_stop\n",
            "data: {\"type\":\"content_block_stop\",\"index\":0}\n\n",
            "event: message_delta\r\n",
            "data: {\"type\":\"message_delta\",\"delta\":{",
            "\"stop_reason\":\"end_turn\",\"stop_sequence\":null},",
            "\"usage\":{\"output_tokens\":5,\"cache_read_input_tokens\":4}}\r\n\r\n",
            "event: message_stop\n",
            "data: {\"type\":\"message_stop\"}\n\n"
        ));
        stream
    }

    fn byte_stream_response(chunks: Vec<Vec<u8>>) -> Response {
        let stream = futures_util::stream::iter(
            chunks
                .into_iter()
                .map(|chunk| Ok::<Bytes, std::io::Error>(Bytes::from(chunk))),
        );
        Response::builder()
            .status(StatusCode::OK)
            .header(CONTENT_TYPE, "text/event-stream")
            .body(Body::from_stream(stream))
            .expect("build local streaming response")
    }

    async fn stream_events(
        response: AnthropicResponse,
    ) -> Vec<Result<MessageEvent, ProviderError>> {
        let AnthropicResponse::Stream(stream) = response else {
            panic!("expected an Anthropic stream");
        };
        stream
            .map(|item| item.map(|item| item.event))
            .collect()
            .await
    }

    async fn expect_stream_error(response: AnthropicResponse) -> ProviderError {
        for event in stream_events(response).await {
            if let Err(error) = event {
                return error;
            }
        }
        panic!("expected a stream protocol error");
    }

    fn expect_execute_error(result: Result<AnthropicResponse, ProviderError>) -> ProviderError {
        match result {
            Err(error) => error,
            Ok(_) => panic!("expected provider execution to fail"),
        }
    }

    #[test]
    fn messages_url_matrix_appends_the_fixed_operation_once() {
        for (input, expected) in [
            ("https://api.anthropic.com", "/v1/messages"),
            ("https://api.anthropic.com/", "/v1/messages"),
            ("https://api.anthropic.com/v1", "/v1/messages"),
            ("https://api.anthropic.com/v1/", "/v1/messages"),
            ("https://gateway.example/prefix", "/prefix/v1/messages"),
            ("https://gateway.example/prefix/v1", "/prefix/v1/messages"),
            ("https://gateway.example/prefix/v1/", "/prefix/v1/messages"),
        ] {
            let url = messages_url(&target(input)).expect("construct Messages URL");
            assert_eq!(url.path(), expected, "base URL: {input}");
            assert_eq!(url.query(), None);
        }
    }

    #[test]
    fn client_uses_the_required_bounded_timeouts() {
        assert_eq!(CONNECT_TIMEOUT, Duration::from_secs(3));
        assert_eq!(RESPONSE_HEADERS_TIMEOUT, Duration::from_secs(30));
        assert_eq!(STREAM_IDLE_TIMEOUT, Duration::from_secs(60));
        HttpAnthropicProvider::new().expect("construct shared provider client");
    }

    #[tokio::test]
    async fn upstream_request_omits_default_thinking_and_uses_the_internal_contract() {
        let observed = Arc::new(Mutex::new(None));
        let observed_handler = observed.clone();
        let app = Router::new().route(
            "/anthropic/v1/messages",
            post(move |headers: HeaderMap, body: Bytes| {
                let observed = observed_handler.clone();
                async move {
                    let body: Value = serde_json::from_slice(&body).expect("request JSON");
                    let thinking_disabled =
                        body["thinking"].is_null() || body["thinking"]["type"] == "disabled";
                    *observed.lock().expect("observed request") = Some((headers, body));
                    let mut response = complete_json();
                    if !thinking_disabled {
                        // Reproduce providers whose default thinking response
                        // breaks a text-only client before the request fix.
                        response["content"]
                            .as_array_mut()
                            .expect("content blocks")
                            .insert(0, json!({"type":"thinking","thinking":"hidden"}));
                    }
                    Json(response).into_response()
                }
            }),
        );
        let server = MockServer::start(app).await;
        let provider = HttpAnthropicProvider::new().expect("provider");

        let response = execute(
            &provider,
            &server.target("/anthropic/v1"),
            &ChannelApiKey::new("sk-upstream-test".to_owned()),
            false,
        )
        .await
        .expect("complete local invocation");
        let AnthropicResponse::Complete(result) = response else {
            panic!("expected non-streaming result");
        };
        assert_eq!(result.id, "msg_complete");
        assert_eq!(result.logical_model, "logical-chat");
        assert_eq!(
            result.content,
            vec![
                ResponseBlock::Text {
                    text: "Hello, ".to_owned()
                },
                ResponseBlock::Text {
                    text: "world".to_owned()
                }
            ]
        );
        assert_eq!(result.stop_reason.as_deref(), Some("stop_sequence"));
        assert_eq!(result.stop_sequence.as_deref(), Some("END"));
        assert_eq!(
            result.usage,
            TokenUsage {
                input: Some(11),
                output: Some(7),
                cache_creation_input: Some(3),
                cache_read_input: Some(2),
            }
        );

        let observed = observed.lock().expect("observed request");
        let (headers, body) = observed.as_ref().expect("one upstream request");
        assert_eq!(
            headers
                .get("x-api-key")
                .and_then(|value| value.to_str().ok()),
            Some("sk-upstream-test")
        );
        assert_eq!(
            headers
                .get("anthropic-version")
                .and_then(|value| value.to_str().ok()),
            Some("2023-06-01")
        );
        assert!(headers.get("authorization").is_none());
        assert_eq!(
            *body,
            json!({
                "model": "claude-upstream",
                "messages": [
                    {"role": "user", "content": [{"type": "text", "text": "Hello"}]},
                    {"role": "assistant", "content": [{"type": "text", "text": "Hi"}]}
                ],
                "system": "Be concise",
                "max_tokens": 64,
                "stream": false
            })
        );
        assert!(headers.get("anthropic-beta").is_none());
    }

    #[test]
    fn complete_parser_concatenates_only_text_and_validates_usage_numbers() {
        let result = parse_complete_message(
            &serde_json::to_vec(&complete_json()).expect("response JSON"),
            "logical-chat",
        )
        .expect("valid complete message");
        assert_eq!(
            result.content,
            vec![
                ResponseBlock::Text {
                    text: "Hello, ".to_owned()
                },
                ResponseBlock::Text {
                    text: "world".to_owned()
                }
            ]
        );

        for usage in [
            json!({"input_tokens": -1, "output_tokens": 1}),
            json!({"input_tokens": 1, "output_tokens": -1}),
            json!({
                "input_tokens": 1,
                "output_tokens": 1,
                "cache_creation_input_tokens": -1
            }),
            json!({
                "input_tokens": 1,
                "output_tokens": 1,
                "cache_read_input_tokens": (i64::MAX as u64) + 1
            }),
            json!({"input_tokens": 1}),
            json!({"output_tokens": 1}),
        ] {
            let mut message = complete_json();
            message["usage"] = usage;
            let error = parse_complete_message(
                &serde_json::to_vec(&message).expect("response JSON"),
                "logical-chat",
            )
            .expect_err("invalid usage must fail");
            assert_eq!(error.kind, ProviderErrorKind::InvalidResponse);
            assert!(!error.before_send);
        }
    }

    #[test]
    fn complete_parser_accepts_tool_use_content() {
        let mut message = complete_json();
        message["content"] = json!([
            {"type": "text", "text": "Let me check."},
            {"type": "tool_use", "id": "tool-1", "name": "bash", "input": {"command": "pwd"}}
        ]);
        message["stop_reason"] = json!("tool_use");
        let result = parse_complete_message(
            &serde_json::to_vec(&message).expect("response JSON"),
            "logical-chat",
        )
        .expect("valid tool response");
        assert_eq!(
            result.content,
            vec![
                ResponseBlock::Text {
                    text: "Let me check.".to_owned()
                },
                ResponseBlock::ToolUse {
                    id: "tool-1".to_owned(),
                    name: "bash".to_owned(),
                    input: json!({"command": "pwd"}),
                }
            ]
        );
        assert_eq!(result.stop_reason.as_deref(), Some("tool_use"));

        let mut invalid = message;
        invalid["content"] = json!([
            {"type": "tool_use", "id": "tool-1", "name": "bash", "input": "not-an-object"}
        ]);
        let error = parse_complete_message(
            &serde_json::to_vec(&invalid).expect("response JSON"),
            "logical-chat",
        )
        .expect_err("tool input must be an object");
        assert_eq!(error.kind, ProviderErrorKind::InvalidResponse);
    }

    #[test]
    fn complete_parser_rejects_damaged_or_unsupported_messages() {
        let mut unknown_block = complete_json();
        unknown_block["content"] = json!([{"type": "image", "source": {}}]);
        let mut wrong_type = complete_json();
        wrong_type["type"] = json!("error");
        let mut wrong_role = complete_json();
        wrong_role["role"] = json!("user");
        let mut missing_id = complete_json();
        missing_id.as_object_mut().expect("object").remove("id");
        let mut missing_model = complete_json();
        missing_model
            .as_object_mut()
            .expect("object")
            .remove("model");

        for body in [
            "not JSON".to_owned(),
            "{}".to_owned(),
            unknown_block.to_string(),
            wrong_type.to_string(),
            wrong_role.to_string(),
            missing_id.to_string(),
            missing_model.to_string(),
        ] {
            let error = parse_complete_message(body.as_bytes(), "logical-chat")
                .expect_err("invalid response must fail closed");
            assert_eq!(error.kind, ProviderErrorKind::InvalidResponse);
            assert!(!error.before_send);
        }
    }

    #[tokio::test]
    async fn upstream_request_forwards_tools_and_tool_blocks() {
        let observed = Arc::new(Mutex::new(None));
        let observed_handler = observed.clone();
        let app = Router::new().route(
            "/v1/messages",
            post(move |body: Bytes| {
                let observed = observed_handler.clone();
                async move {
                    let body: Value = serde_json::from_slice(&body).expect("request JSON");
                    *observed.lock().expect("observed request") = Some(body);
                    Json(complete_json()).into_response()
                }
            }),
        );
        let server = MockServer::start(app).await;
        let provider = HttpAnthropicProvider::new().expect("provider");
        let messages = vec![
            InputMessage {
                role: MessageRole::User,
                content: vec![ContentBlock::Text {
                    text: "hello".to_owned(),
                }],
            },
            InputMessage {
                role: MessageRole::Assistant,
                content: vec![ContentBlock::ToolUse {
                    id: "tool-1".to_owned(),
                    name: "bash".to_owned(),
                    input: json!({"command": "pwd"}),
                }],
            },
            InputMessage {
                role: MessageRole::User,
                content: vec![ContentBlock::ToolResult {
                    tool_use_id: "tool-1".to_owned(),
                    content: "/tmp".to_owned(),
                    is_error: false,
                }],
            },
        ];
        let tools = vec![ToolDefinition {
            name: "bash".to_owned(),
            description: Some("run a command".to_owned()),
            input_schema: json!({
                "type": "object",
                "properties": {"command": {"type": "string"}}
            }),
        }];
        provider
            .execute(AnthropicRequest {
                target: &server.target(""),
                logical_model: "logical-chat",
                credential: &ChannelApiKey::new("sk-upstream-test".to_owned()),
                messages: &messages,
                system: Some("Be concise"),
                tools: &tools,
                thinking: None,
                max_tokens: 64,
                stream: false,
            })
            .await
            .expect("complete local invocation");

        let observed = observed.lock().expect("observed request");
        assert_eq!(
            *observed.as_ref().expect("one upstream request"),
            json!({
                "model": "claude-upstream",
                "messages": [
                    {"role": "user", "content": [{"type": "text", "text": "hello"}]},
                    {"role": "assistant", "content": [{
                        "type": "tool_use",
                        "id": "tool-1",
                        "name": "bash",
                        "input": {"command": "pwd"}
                    }]},
                    {"role": "user", "content": [{
                        "type": "tool_result",
                        "tool_use_id": "tool-1",
                        "content": "/tmp",
                        "is_error": false
                    }]}
                ],
                "system": "Be concise",
                "max_tokens": 64,
                "stream": false,
                "tools": [{
                    "name": "bash",
                    "description": "run a command",
                    "input_schema": {
                        "type": "object",
                        "properties": {"command": {"type": "string"}}
                    }
                }]
            })
        );
    }

    #[test]
    fn upstream_request_serializes_base64_image_blocks() {
        let messages = vec![InputMessage {
            role: MessageRole::User,
            content: vec![
                ContentBlock::Image {
                    media_type: ImageMediaType::Webp,
                    data: "AA==".to_owned(),
                },
                ContentBlock::Text {
                    text: "describe this image".to_owned(),
                },
            ],
        }];
        let tools = Vec::new();
        let target = target("https://provider.example.com");
        let credential = ChannelApiKey::new("sk-upstream-test".to_owned());
        let request = AnthropicRequest {
            target: &target,
            logical_model: "logical-chat",
            credential: &credential,
            messages: &messages,
            system: None,
            tools: &tools,
            thinking: None,
            max_tokens: 64,
            stream: false,
        };
        let body = serde_json::to_value(UpstreamRequest::from(&request))
            .expect("serialize upstream request");
        assert_eq!(
            body["messages"][0]["content"],
            json!([
                {
                    "type": "image",
                    "source": {
                        "type": "base64",
                        "media_type": "image/webp",
                        "data": "AA=="
                    }
                },
                {"type": "text", "text": "describe this image"}
            ])
        );
    }

    #[test]
    fn upstream_request_preserves_enabled_thinking_and_signed_history() {
        let messages = vec![InputMessage {
            role: MessageRole::Assistant,
            content: vec![
                ContentBlock::Thinking {
                    thinking: "considering".to_owned(),
                    signature: "signed".to_owned(),
                },
                ContentBlock::RedactedThinking {
                    data: "opaque".to_owned(),
                },
                ContentBlock::Text {
                    text: "answer".to_owned(),
                },
            ],
        }];
        let tools = Vec::new();
        let target = target("https://provider.example.com");
        let credential = ChannelApiKey::new("sk-upstream-test".to_owned());
        let request = AnthropicRequest {
            target: &target,
            logical_model: "logical-chat",
            credential: &credential,
            messages: &messages,
            system: None,
            tools: &tools,
            thinking: Some(ThinkingConfig::Enabled {
                budget_tokens: 3072,
                display: crate::application::llm::ThinkingDisplay::Omitted,
            }),
            max_tokens: 4096,
            stream: true,
        };

        let body = serde_json::to_value(UpstreamRequest::from(&request))
            .expect("serialize enabled thinking request");
        assert_eq!(
            body["thinking"],
            json!({"type":"enabled","budget_tokens":3072,"display":"omitted"})
        );
        let disabled = AnthropicRequest {
            thinking: Some(ThinkingConfig::Disabled),
            ..request
        };
        let body = serde_json::to_value(UpstreamRequest::from(&disabled))
            .expect("serialize disabled thinking request");
        assert_eq!(body["thinking"], json!({"type":"disabled"}));
        assert_eq!(
            body["messages"][0]["content"],
            json!([
                {"type":"thinking","thinking":"considering","signature":"signed"},
                {"type":"redacted_thinking","data":"opaque"},
                {"type":"text","text":"answer"}
            ])
        );
    }

    #[test]
    fn complete_parser_preserves_thinking_signatures_and_redacted_blocks() {
        let mut message = complete_json();
        message["content"] = json!([
            {"type":"thinking","thinking":"considering","signature":"signed"},
            {"type":"redacted_thinking","data":"opaque"},
            {"type":"text","text":"answer"}
        ]);
        let result = parse_complete_message(
            &serde_json::to_vec(&message).expect("response JSON"),
            "logical-chat",
        )
        .expect("thinking response");
        assert_eq!(
            result.content,
            vec![
                ResponseBlock::Thinking {
                    thinking: "considering".to_owned(),
                    signature: "signed".to_owned(),
                },
                ResponseBlock::RedactedThinking {
                    data: "opaque".to_owned(),
                },
                ResponseBlock::Text {
                    text: "answer".to_owned(),
                },
            ]
        );

        message["content"] = json!([{"type":"thinking","thinking":"missing signature"}]);
        assert!(
            parse_complete_message(
                &serde_json::to_vec(&message).expect("response JSON"),
                "logical-chat",
            )
            .is_err()
        );
    }

    #[test]
    fn stream_protocol_tracks_thinking_signature_and_redacted_blocks() {
        let mut protocol = StreamProtocol::default();
        let mut apply = |event_type: &str, data: Value| {
            protocol.apply(RawSseEvent {
                event_type: event_type.to_owned(),
                data: serde_json::to_vec(&data).expect("event JSON"),
            })
        };
        let events = vec![
            apply(
                "message_start",
                json!({"type":"message_start","message":{
                    "id":"msg-thinking","type":"message","role":"assistant",
                    "model":"upstream","content":[],
                    "usage":{"input_tokens":3,"output_tokens":0}
                }}),
            ),
            apply(
                "content_block_start",
                json!({"type":"content_block_start","index":0,"content_block":{
                    "type":"thinking","thinking":"","signature":""
                }}),
            ),
            apply(
                "content_block_delta",
                json!({"type":"content_block_delta","index":0,"delta":{
                    "type":"thinking_delta","thinking":"reasoning"
                }}),
            ),
            apply(
                "content_block_delta",
                json!({"type":"content_block_delta","index":0,"delta":{
                    "type":"signature_delta","signature":"signed"
                }}),
            ),
            apply(
                "content_block_stop",
                json!({"type":"content_block_stop","index":0}),
            ),
            apply(
                "content_block_start",
                json!({"type":"content_block_start","index":1,"content_block":{
                    "type":"redacted_thinking","data":"opaque"
                }}),
            ),
            apply(
                "content_block_stop",
                json!({"type":"content_block_stop","index":1}),
            ),
            apply(
                "message_delta",
                json!({"type":"message_delta","delta":{"stop_reason":"end_turn"},
                    "usage":{"output_tokens":4}}),
            ),
            apply("message_stop", json!({"type":"message_stop"})),
        ];
        assert!(events.iter().all(Result::is_ok), "events: {events:?}");
        assert!(matches!(
            &events[2],
            Ok(MessageEvent::ContentBlockDelta {
                delta: BlockDelta::Thinking { thinking },
                ..
            }) if thinking == "reasoning"
        ));
        assert!(matches!(
            &events[3],
            Ok(MessageEvent::ContentBlockDelta {
                delta: BlockDelta::Signature { signature },
                ..
            }) if signature == "signed"
        ));
        assert!(matches!(
            &events[5],
            Ok(MessageEvent::ContentBlockStart {
                start: BlockStart::RedactedThinking { data },
                ..
            }) if data == "opaque"
        ));
    }

    #[test]
    fn non_success_statuses_have_closed_error_mappings() {
        for (status, kind) in [
            (401, ProviderErrorKind::Unauthorized),
            (403, ProviderErrorKind::Unauthorized),
            (429, ProviderErrorKind::RateLimited),
            (400, ProviderErrorKind::Rejected),
            (404, ProviderErrorKind::Rejected),
            (422, ProviderErrorKind::Rejected),
            (302, ProviderErrorKind::Unavailable),
            (500, ProviderErrorKind::Unavailable),
            (503, ProviderErrorKind::Unavailable),
        ] {
            let error = map_status(StatusCode::from_u16(status).expect("valid status"));
            assert_eq!(error.kind, kind, "HTTP {status}");
            assert!(!error.before_send);
        }
    }

    #[tokio::test]
    async fn upstream_error_body_is_not_retained_or_exposed() {
        let app = Router::new().route(
            "/v1/messages",
            post(|| async {
                (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "secret-upstream-body-and-key-material",
                )
            }),
        );
        let server = MockServer::start(app).await;
        let provider = HttpAnthropicProvider::new().expect("provider");
        let error = expect_execute_error(
            execute(
                &provider,
                &server.target(""),
                &ChannelApiKey::new("sk-local-test".to_owned()),
                false,
            )
            .await,
        );
        assert_eq!(error.kind, ProviderErrorKind::Unavailable);
        assert!(!error.before_send);
        assert!(!format!("{error:?}").contains("secret-upstream-body"));
    }

    #[tokio::test]
    async fn invalid_header_construction_fails_before_send() {
        let provider = HttpAnthropicProvider::new().expect("provider");
        let error = expect_execute_error(
            execute(
                &provider,
                &target("https://api.anthropic.com"),
                &ChannelApiKey::new("invalid\nheader-secret".to_owned()),
                false,
            )
            .await,
        );
        assert_eq!(error.kind, ProviderErrorKind::Rejected);
        assert!(error.before_send);
    }

    #[tokio::test]
    async fn complete_body_is_bounded_while_reading_chunks() {
        let app = Router::new().route(
            "/v1/messages",
            post(|| async {
                byte_stream_response(vec![vec![b'x'; MAX_RESPONSE_BYTES], vec![b'x'; 1]])
            }),
        );
        let server = MockServer::start(app).await;
        let provider = HttpAnthropicProvider::new().expect("provider");
        let error = expect_execute_error(
            execute(
                &provider,
                &server.target(""),
                &ChannelApiKey::new("sk-local-test".to_owned()),
                false,
            )
            .await,
        );
        assert_eq!(error.kind, ProviderErrorKind::InvalidResponse);
        assert!(!error.before_send);
    }

    #[tokio::test]
    async fn sse_handles_cross_chunk_crlf_lf_comments_ping_and_multiline_data() {
        let chunks: Vec<Vec<u8>> = valid_sse()
            .into_bytes()
            .chunks(7)
            .map(<[u8]>::to_vec)
            .collect();
        let app = Router::new().route(
            "/v1/messages",
            post(move || {
                let chunks = chunks.clone();
                async move { byte_stream_response(chunks) }
            }),
        );
        let server = MockServer::start(app).await;
        let provider = HttpAnthropicProvider::new().expect("provider");
        let response = execute(
            &provider,
            &server.target(""),
            &ChannelApiKey::new("sk-local-test".to_owned()),
            true,
        )
        .await
        .expect("open local SSE stream");
        let events = stream_events(response).await;
        assert_eq!(events.len(), 7, "events: {events:?}");
        assert!(matches!(
            &events[0],
            Ok(MessageEvent::MessageStart { id, usage })
                if id == "msg_stream"
                    && *usage == TokenUsage {
                        input: Some(9),
                        output: Some(0),
                        cache_creation_input: Some(1),
                        cache_read_input: Some(2),
                    }
        ));
        assert!(matches!(&events[1], Ok(MessageEvent::Ping)));
        assert!(matches!(
            &events[2],
            Ok(MessageEvent::ContentBlockStart {
                index: 0,
                start: BlockStart::Text
            })
        ));
        assert!(matches!(
            &events[3],
            Ok(MessageEvent::ContentBlockDelta {
                index: 0,
                delta: BlockDelta::Text { text },
            }) if text == "你好"
        ));
        assert!(matches!(
            &events[4],
            Ok(MessageEvent::ContentBlockStop { index: 0 })
        ));
        assert!(matches!(
            &events[5],
            Ok(MessageEvent::MessageDelta {
                stop_reason: Some(reason),
                stop_sequence: None,
                usage,
            }) if reason == "end_turn"
                && *usage == TokenUsage {
                    input: None,
                    output: Some(5),
                    cache_creation_input: None,
                    cache_read_input: Some(4),
                }
        ));
        assert!(matches!(&events[6], Ok(MessageEvent::MessageStop)));
    }

    #[tokio::test]
    async fn sse_rejects_bad_json_unknown_events_and_unknown_content() {
        let unknown_content = message_start()
            + concat!(
                "event: content_block_start\n",
                "data: {\"type\":\"content_block_start\",\"index\":0,",
                "\"content_block\":{\"type\":\"image\",\"source\":{}}}\n\n"
            );
        for body in [
            "event: ping\ndata: {not-json}\n\n".to_owned(),
            "event: new_event\ndata: {\"type\":\"new_event\"}\n\n".to_owned(),
            unknown_content,
        ] {
            let app = Router::new().route(
                "/v1/messages",
                post(move || {
                    let body = body.clone();
                    async move { byte_stream_response(vec![body.into_bytes()]) }
                }),
            );
            let server = MockServer::start(app).await;
            let provider = HttpAnthropicProvider::new().expect("provider");
            let response = execute(
                &provider,
                &server.target(""),
                &ChannelApiKey::new("sk-local-test".to_owned()),
                true,
            )
            .await
            .expect("headers precede SSE protocol errors");
            let error = expect_stream_error(response).await;
            assert_eq!(error.kind, ProviderErrorKind::InvalidResponse);
            assert!(!error.before_send);
        }
    }

    #[tokio::test]
    async fn sse_forwards_tool_use_blocks_and_input_json_deltas() {
        let body = message_start()
            + concat!(
                "event: content_block_start\n",
                "data: {\"type\":\"content_block_start\",\"index\":0,",
                "\"content_block\":{\"type\":\"tool_use\",\"id\":\"tool-1\",",
                "\"name\":\"bash\",\"input\":{}}}\n\n",
                "event: content_block_delta\n",
                "data: {\"type\":\"content_block_delta\",\"index\":0,",
                "\"delta\":{\"type\":\"input_json_delta\",\"partial_json\":\"{\\\"command\\\":\"}}\n\n",
                "event: content_block_delta\n",
                "data: {\"type\":\"content_block_delta\",\"index\":0,",
                "\"delta\":{\"type\":\"input_json_delta\",\"partial_json\":\"\\\"pwd\\\"}\"}}\n\n",
                "event: content_block_stop\n",
                "data: {\"type\":\"content_block_stop\",\"index\":0}\n\n",
                "event: message_delta\n",
                "data: {\"type\":\"message_delta\",\"delta\":{",
                "\"stop_reason\":\"tool_use\",\"stop_sequence\":null},",
                "\"usage\":{\"output_tokens\":5}}\n\n",
                "event: message_stop\n",
                "data: {\"type\":\"message_stop\"}\n\n"
            );
        let chunks = body
            .into_bytes()
            .chunks(5)
            .map(<[u8]>::to_vec)
            .collect::<Vec<_>>();
        let app = Router::new().route(
            "/v1/messages",
            post(move || {
                let chunks = chunks.clone();
                async move { byte_stream_response(chunks) }
            }),
        );
        let server = MockServer::start(app).await;
        let provider = HttpAnthropicProvider::new().expect("provider");
        let response = execute(
            &provider,
            &server.target(""),
            &ChannelApiKey::new("sk-local-test".to_owned()),
            true,
        )
        .await
        .expect("open local SSE stream");
        let events = stream_events(response).await;
        assert_eq!(events.len(), 7, "events: {events:?}");
        assert!(matches!(
            &events[1],
            Ok(MessageEvent::ContentBlockStart {
                index: 0,
                start: BlockStart::ToolUse { id, name }
            }) if id == "tool-1" && name == "bash"
        ));
        assert!(matches!(
            &events[2],
            Ok(MessageEvent::ContentBlockDelta {
                index: 0,
                delta: BlockDelta::InputJson { partial_json },
            }) if partial_json == "{\"command\":"
        ));
        assert!(matches!(
            &events[3],
            Ok(MessageEvent::ContentBlockDelta {
                index: 0,
                delta: BlockDelta::InputJson { partial_json },
            }) if partial_json == "\"pwd\"}"
        ));
        assert!(matches!(
            &events[4],
            Ok(MessageEvent::ContentBlockStop { index: 0 })
        ));
        assert!(matches!(
            &events[5],
            Ok(MessageEvent::MessageDelta {
                stop_reason: Some(reason),
                ..
            }) if reason == "tool_use"
        ));
        assert!(matches!(&events[6], Ok(MessageEvent::MessageStop)));
    }

    #[tokio::test]
    async fn sse_rejects_invalid_indexes_and_content_before_message_start() {
        for body in [
            concat!(
                "event: content_block_delta\n",
                "data: {\"type\":\"content_block_delta\",\"index\":0,",
                "\"delta\":{\"type\":\"text_delta\",\"text\":\"bad\"}}\n\n"
            )
            .to_owned(),
            message_start()
                + concat!(
                    "event: content_block_start\n",
                    "data: {\"type\":\"content_block_start\",\"index\":1,",
                    "\"content_block\":{\"type\":\"text\",\"text\":\"\"}}\n\n"
                ),
            message_start()
                + concat!(
                    "event: content_block_start\n",
                    "data: {\"type\":\"content_block_start\",\"index\":0,",
                    "\"content_block\":{\"type\":\"text\",\"text\":\"\"}}\n\n",
                    "event: content_block_delta\n",
                    "data: {\"type\":\"content_block_delta\",\"index\":0,",
                    "\"delta\":{\"type\":\"input_json_delta\",\"partial_json\":\"{}\"}}\n\n"
                ),
            message_start()
                + concat!(
                    "event: content_block_start\n",
                    "data: {\"type\":\"content_block_start\",\"index\":0,",
                    "\"content_block\":{\"type\":\"tool_use\",\"id\":\"tool-1\",",
                    "\"name\":\"bash\",\"input\":{}}}\n\n",
                    "event: content_block_delta\n",
                    "data: {\"type\":\"content_block_delta\",\"index\":0,",
                    "\"delta\":{\"type\":\"text_delta\",\"text\":\"bad\"}}\n\n"
                ),
            message_start()
                + concat!(
                    "event: content_block_start\n",
                    "data: {\"type\":\"content_block_start\",\"index\":0,",
                    "\"content_block\":{\"type\":\"tool_use\",\"id\":\"tool-1\",",
                    "\"name\":\"bash\",\"input\":{\"command\":\"pwd\"}}}\n\n"
                ),
        ] {
            let app = Router::new().route(
                "/v1/messages",
                post(move || {
                    let body = body.clone();
                    async move { byte_stream_response(vec![body.into_bytes()]) }
                }),
            );
            let server = MockServer::start(app).await;
            let provider = HttpAnthropicProvider::new().expect("provider");
            let response = execute(
                &provider,
                &server.target(""),
                &ChannelApiKey::new("sk-local-test".to_owned()),
                true,
            )
            .await
            .expect("headers precede SSE protocol errors");
            let error = expect_stream_error(response).await;
            assert_eq!(error.kind, ProviderErrorKind::InvalidResponse);
        }
    }

    #[test]
    fn sse_line_event_and_unfinished_input_buffers_are_bounded() {
        let mut parser = SseParser::default();
        let error = parser
            .push_segment(&vec![b'x'; MAX_SSE_LINE_BYTES + 1], false)
            .map(|_| ())
            .expect_err("unfinished line exceeds its bound");
        assert_eq!(error.kind, ProviderErrorKind::InvalidResponse);

        let mut parser = SseParser::default();
        let mut bounded = Err(invalid_response());
        for _ in 0..(MAX_SSE_EVENT_BYTES / 1024 + 2) {
            bounded = parser.push_segment(&vec![b':'; 1023], true).map(|_| ());
            if bounded.is_err() {
                break;
            }
        }
        assert_eq!(
            bounded.expect_err("event exceeds its bound").kind,
            ProviderErrorKind::InvalidResponse
        );
    }

    #[tokio::test]
    async fn upstream_eof_before_message_stop_is_an_invalid_incomplete_stream() {
        let app = Router::new().route(
            "/v1/messages",
            post(|| async { byte_stream_response(vec![message_start().into_bytes()]) }),
        );
        let server = MockServer::start(app).await;
        let provider = HttpAnthropicProvider::new().expect("provider");
        let response = execute(
            &provider,
            &server.target(""),
            &ChannelApiKey::new("sk-local-test".to_owned()),
            true,
        )
        .await
        .expect("open local SSE stream");
        let events = stream_events(response).await;
        assert_eq!(events.len(), 2);
        assert!(matches!(&events[0], Ok(MessageEvent::MessageStart { .. })));
        let error = events[1].as_ref().expect_err("unexpected EOF must fail");
        assert_eq!(error.kind, ProviderErrorKind::InvalidResponse);
        assert!(!error.before_send);
    }
}
