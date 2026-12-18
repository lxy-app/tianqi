use std::convert::Infallible;

use axum::{
    Json,
    body::Bytes,
    extract::{
        Query, State,
        rejection::{BytesRejection, QueryRejection},
    },
    http::{HeaderMap, header},
    response::{
        IntoResponse, Response,
        sse::{Event, KeepAlive, Sse},
    },
};
use futures_util::StreamExt as _;
use serde_json::json;

use super::{
    MessagesError,
    dto::{
        AnthropicModelListResponse, MessageResponse, MessagesRequest, ModelListQueryParams,
        UsageResponse,
    },
};
use crate::{
    adapter::inbound::http::auth::middleware::request_id,
    application::llm::{
        BlockDelta, BlockStart, DataPlaneCredential, LlmError, MessageEvent, MessageInvocation,
    },
    state::AppState,
};

const MAX_MESSAGES_BODY_BYTES: usize = 4 * 1024 * 1024 + 64 * 1024;
pub(crate) const BODY_LIMIT: usize = MAX_MESSAGES_BODY_BYTES;
const ANTHROPIC_VERSION: &str = "2023-06-01";

#[utoipa::path(
    get,
    path = "/v1/models",
    tag = "Models",
    params(
        ModelListQueryParams,
        ("anthropic-version" = String, Header, description = "Must be 2023-06-01"),
        ("x-api-key" = Option<String>, Header, description = "Gateway API key; alternatively use Authorization Bearer"),
        ("authorization" = Option<String>, Header, description = "OIDC Bearer access token; alternatively use x-api-key")
    ),
    responses(
        (status = 200, description = "Current principal's authorized logical models", body = AnthropicModelListResponse),
        (status = 400, description = "Unsupported protocol version or invalid pagination", body = super::dto::AnthropicErrorResponse),
        (status = 401, description = "Invalid data-plane credential", body = super::dto::AnthropicErrorResponse),
        (status = 503, description = "Model catalog storage unavailable", body = super::dto::AnthropicErrorResponse)
    )
)]
pub(crate) async fn list_data_plane_models(
    State(state): State<AppState>,
    headers: HeaderMap,
    query: Result<Query<ModelListQueryParams>, QueryRejection>,
) -> Result<Json<AnthropicModelListResponse>, MessagesError> {
    validate_anthropic_version(&headers).map_err(|_| MessagesError::invalid_model_protocol())?;
    let credential = credential(&headers)?;
    let principal = state.llm()?.authenticator.authenticate(credential).await?;
    let Query(query) = query.map_err(|_| MessagesError::invalid_model_query())?;
    let page = state
        .llm()?
        .governance
        .own_model_page(principal.user.id, query.into())
        .await
        .map_err(|error| match error {
            LlmError::InvalidRequest => MessagesError::invalid_model_query(),
            error => error.into(),
        })?;
    Ok(Json(page.into()))
}

#[utoipa::path(
    post,
    path = "/v1/messages",
    tag = "Messages",
    params(
        ("anthropic-version" = String, Header, description = "Must be 2023-06-01"),
        ("x-api-key" = Option<String>, Header, description = "Gateway API key; alternatively use Authorization Bearer"),
        ("authorization" = Option<String>, Header, description = "OIDC Bearer access token; alternatively use x-api-key")
    ),
    request_body = MessagesRequest,
    responses(
        (status = 200, description = "Non-streaming Anthropic message; streaming requests return text/event-stream", body = MessageResponse),
        (status = 400, description = "Unsupported or invalid request", body = super::dto::AnthropicErrorResponse),
        (status = 401, description = "Invalid data-plane credential", body = super::dto::AnthropicErrorResponse),
        (status = 403, description = "Logical model not granted", body = super::dto::AnthropicErrorResponse),
        (status = 429, description = "Quota or concurrency limit exceeded", body = super::dto::AnthropicErrorResponse),
        (status = 502, description = "Upstream protocol or request failure", body = super::dto::AnthropicErrorResponse),
        (status = 503, description = "Route or store unavailable", body = super::dto::AnthropicErrorResponse)
    )
)]
pub(crate) async fn create_message(
    State(state): State<AppState>,
    headers: HeaderMap,
    body: Result<Bytes, BytesRejection>,
) -> Result<Response, MessagesError> {
    validate_protocol_headers(&headers)?;
    let credential = credential(&headers)?;
    let principal = state.llm()?.authenticator.authenticate(credential).await?;
    let body = body.map_err(|_| MessagesError::body_too_large())?;
    let request: MessagesRequest =
        serde_json::from_slice(&body).map_err(|_| MessagesError::invalid_body())?;
    let command = request
        .try_into_command(body.len())
        .map_err(|_| MessagesError::invalid_body())?;
    let invocation = state
        .llm()?
        .messages
        .invoke(principal, request_id(&headers), command)
        .await?;
    match invocation {
        MessageInvocation::Complete(result) => {
            Ok(Json(MessageResponse::from(result)).into_response())
        }
        MessageInvocation::Stream {
            logical_model,
            events,
        } => {
            let stream = futures_util::stream::unfold(events, |mut events| async move {
                events.recv().await.map(|event| (event, events))
            });
            let stream = stream.map(move |event| {
                let event = match event {
                    Ok(event) => encode_event(&logical_model, event)
                        .unwrap_or_else(|error| encode_error(error.into())),
                    Err(error) => encode_error(error.into()),
                };
                Ok::<_, Infallible>(event)
            });
            let mut response = Sse::new(stream)
                .keep_alive(KeepAlive::default())
                .into_response();
            response.headers_mut().insert(
                header::CACHE_CONTROL,
                header::HeaderValue::from_static("no-store"),
            );
            response.headers_mut().insert(
                header::HeaderName::from_static("x-accel-buffering"),
                header::HeaderValue::from_static("no"),
            );
            Ok(response)
        }
    }
}

fn validate_protocol_headers(headers: &HeaderMap) -> Result<(), MessagesError> {
    validate_anthropic_version(headers)?;
    let content_types = headers.get_all(header::CONTENT_TYPE);
    let mut content_types = content_types.iter();
    let json = content_types
        .next()
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.split(';').next())
        .is_some_and(|value| value.trim().eq_ignore_ascii_case("application/json"))
        && content_types.next().is_none();
    if json {
        Ok(())
    } else {
        Err(MessagesError::invalid_body())
    }
}

fn validate_anthropic_version(headers: &HeaderMap) -> Result<(), MessagesError> {
    let version_matches = headers
        .get_all("anthropic-version")
        .iter()
        .filter_map(|value| value.to_str().ok())
        .eq([ANTHROPIC_VERSION]);
    if version_matches {
        Ok(())
    } else {
        Err(MessagesError::invalid_body())
    }
}

fn credential(headers: &HeaderMap) -> Result<DataPlaneCredential, MessagesError> {
    let api_keys = headers.get_all("x-api-key");
    let mut api_keys = api_keys.iter();
    let api_key = api_keys.next().and_then(|value| value.to_str().ok());
    let authorizations = headers.get_all(header::AUTHORIZATION);
    let mut authorizations = authorizations.iter();
    let bearer = authorizations
        .next()
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.strip_prefix("Bearer "));
    if api_keys.next().is_some() || authorizations.next().is_some() {
        return Err(MessagesError::unauthenticated());
    }
    match (api_key, bearer) {
        (Some(_), Some(_)) | (None, None) => Err(MessagesError::unauthenticated()),
        (Some(key), None) => Ok(DataPlaneCredential::ApiKey(key.to_owned())),
        (None, Some(token)) => Ok(DataPlaneCredential::Oidc(token.to_owned())),
    }
}

fn encode_event(logical_model: &str, event: MessageEvent) -> Result<Event, LlmError> {
    let (name, value) = match event {
        MessageEvent::MessageStart { id, usage } => (
            "message_start",
            json!({
                "type": "message_start",
                "message": {
                    "id": id,
                    "type": "message",
                    "role": "assistant",
                    "model": logical_model,
                    "content": [],
                    "stop_reason": null,
                    "stop_sequence": null,
                    "usage": UsageResponse::from(usage),
                }
            }),
        ),
        MessageEvent::ContentBlockStart { index, start } => {
            let content_block = match start {
                BlockStart::Text => json!({"type":"text","text":""}),
                BlockStart::ToolUse { id, name } => {
                    json!({"type":"tool_use","id":id,"name":name,"input":{}})
                }
            };
            (
                "content_block_start",
                json!({
                    "type": "content_block_start",
                    "index": index,
                    "content_block": content_block
                }),
            )
        }
        MessageEvent::ContentBlockDelta { index, delta } => {
            let delta = match delta {
                BlockDelta::Text { text } => json!({"type":"text_delta","text":text}),
                BlockDelta::InputJson { partial_json } => {
                    json!({"type":"input_json_delta","partial_json":partial_json})
                }
            };
            (
                "content_block_delta",
                json!({
                    "type": "content_block_delta",
                    "index": index,
                    "delta": delta
                }),
            )
        }
        MessageEvent::ContentBlockStop { index } => (
            "content_block_stop",
            json!({"type":"content_block_stop","index":index}),
        ),
        MessageEvent::MessageDelta {
            stop_reason,
            stop_sequence,
            usage,
        } => (
            "message_delta",
            json!({
                "type":"message_delta",
                "delta":{"stop_reason":stop_reason,"stop_sequence":stop_sequence},
                "usage":UsageResponse::from(usage),
            }),
        ),
        MessageEvent::MessageStop => ("message_stop", json!({"type":"message_stop"})),
        MessageEvent::Ping => ("ping", json!({"type":"ping"})),
    };
    let data = serde_json::to_string(&value).map_err(|_| LlmError::InvalidUpstreamResponse)?;
    Ok(Event::default().event(name).data(data))
}

fn encode_error(error: MessagesError) -> Event {
    Event::default().event("error").data(
        json!({
            "type":"error",
            "error":{"type":error.kind(),"message":error.message()}
        })
        .to_string(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::quota::TokenUsage;

    #[test]
    fn message_start_sse_rewrites_the_upstream_model_to_the_logical_model() {
        let event = encode_event(
            "logical-chat",
            MessageEvent::MessageStart {
                id: "msg-1".to_owned(),
                usage: TokenUsage {
                    input: Some(10),
                    output: Some(0),
                    ..TokenUsage::default()
                },
            },
        )
        .expect("encode SSE");
        let body = format!("{event:?}");
        assert!(body.contains("logical-chat"));
        assert!(!body.contains("upstream-hidden"));
        assert!(body.contains("message_start"));
    }

    #[test]
    fn tool_use_blocks_encode_as_standard_anthropic_sse_events() {
        let start = encode_event(
            "logical-chat",
            MessageEvent::ContentBlockStart {
                index: 1,
                start: BlockStart::ToolUse {
                    id: "tool-1".to_owned(),
                    name: "bash".to_owned(),
                },
            },
        )
        .expect("encode start");
        let start = format!("{start:?}");
        assert!(start.contains("content_block_start"));
        assert!(start.contains("tool_use"));
        assert!(start.contains("tool-1"));
        assert!(start.contains("bash"));
        assert!(start.contains(r#"input\":{}"#));

        let delta = encode_event(
            "logical-chat",
            MessageEvent::ContentBlockDelta {
                index: 1,
                delta: BlockDelta::InputJson {
                    partial_json: r#"{"command":"pwd"}"#.to_owned(),
                },
            },
        )
        .expect("encode delta");
        let delta = format!("{delta:?}");
        assert!(delta.contains("input_json_delta"));
        assert!(delta.contains("partial_json"));
    }
}
