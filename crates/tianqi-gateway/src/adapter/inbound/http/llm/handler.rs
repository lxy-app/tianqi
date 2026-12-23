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
    application::llm::{BlockDelta, BlockStart, LlmError, MessageEvent, MessageInvocation},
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
    let credential = super::super::data_plane::credential(&headers)
        .ok_or_else(MessagesError::unauthenticated)?;
    let principal = state.llm()?.authenticator.authenticate(credential).await?;
    let Query(query) = query.map_err(|_| MessagesError::invalid_model_query())?;
    let page = state
        .llm()?
        .governance
        .own_model_page(
            principal.user.id,
            query.into(),
            principal.api_key_route_group_id,
        )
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
        (status = 413, description = "Request body exceeds the selected logical model size limit", body = super::dto::AnthropicErrorResponse),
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
    let credential = super::super::data_plane::credential(&headers)
        .ok_or_else(MessagesError::unauthenticated)?;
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
                    // Anthropic clients require integer input_tokens and
                    // output_tokens on message_start. OpenAI upstreams only
                    // report prompt usage at the end of a stream, so missing
                    // fields stay None in internal TokenUsage for settlement
                    // and are encoded as 0 only on this wire envelope.
                    "usage": {
                        "input_tokens": usage.input.unwrap_or(0),
                        "output_tokens": usage.output.unwrap_or(0),
                        "cache_creation_input_tokens": usage.cache_creation_input,
                        "cache_read_input_tokens": usage.cache_read_input,
                    },
                }
            }),
        ),
        MessageEvent::ContentBlockStart { index, start } => {
            let content_block = match start {
                BlockStart::Text => json!({"type":"text","text":""}),
                BlockStart::Thinking {
                    thinking,
                    signature,
                } => json!({"type":"thinking","thinking":thinking,"signature":signature}),
                BlockStart::RedactedThinking { data } => {
                    json!({"type":"redacted_thinking","data":data})
                }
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
                BlockDelta::Thinking { thinking } => {
                    json!({"type":"thinking_delta","thinking":thinking})
                }
                BlockDelta::Signature { signature } => {
                    json!({"type":"signature_delta","signature":signature})
                }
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
    fn message_start_wire_usage_always_has_integer_token_fields() {
        let event = encode_event(
            "logical-chat",
            MessageEvent::MessageStart {
                id: "chatcmpl-1".to_owned(),
                usage: TokenUsage::default(),
            },
        )
        .expect("encode SSE");
        let rendered = format!("{event:?}");
        assert!(rendered.contains(r#"\"input_tokens\":0"#), "{rendered}");
        assert!(rendered.contains(r#"\"output_tokens\":0"#), "{rendered}");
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

    #[test]
    fn thinking_blocks_encode_as_standard_anthropic_sse_events() {
        let start = encode_event(
            "logical-chat",
            MessageEvent::ContentBlockStart {
                index: 0,
                start: BlockStart::Thinking {
                    thinking: String::new(),
                    signature: String::new(),
                },
            },
        )
        .expect("encode thinking start");
        let start = format!("{start:?}");
        assert!(start.contains("thinking"));
        assert!(start.contains(r#"signature\""#));

        for delta in [
            BlockDelta::Thinking {
                thinking: "reasoning".to_owned(),
            },
            BlockDelta::Signature {
                signature: "signed".to_owned(),
            },
        ] {
            let event = encode_event(
                "logical-chat",
                MessageEvent::ContentBlockDelta { index: 0, delta },
            )
            .expect("encode thinking delta");
            let rendered = format!("{event:?}");
            assert!(rendered.contains("content_block_delta"));
        }

        let redacted = encode_event(
            "logical-chat",
            MessageEvent::ContentBlockStart {
                index: 1,
                start: BlockStart::RedactedThinking {
                    data: "opaque".to_owned(),
                },
            },
        )
        .expect("encode redacted thinking");
        let rendered = format!("{redacted:?}");
        assert!(rendered.contains("redacted_thinking"));
        assert!(rendered.contains("opaque"));
    }

    mod openai_end_to_end {
        use std::sync::{Arc, Mutex};
        use std::time::Duration;

        use async_trait::async_trait;
        use axum::body::{Body, to_bytes};
        use axum::http::{Request, StatusCode, header};
        use axum::routing::post;
        use serde_json::{Value, json};
        use tower::ServiceExt as _;
        use uuid::Uuid;

        use super::*;
        use crate::{
            adapter::outbound::provider::HttpMessagesProvider,
            application::{
                asset::{
                    AssetApplicationError, AssetSnapshotService, AssetSnapshotStore, ChannelApiKey,
                    ChannelTargetError, ChannelTargetValidator,
                },
                llm::{
                    FinishMessage, MessageCredentialResolver, MessageStore, MessageTarget,
                    MessageTerminalStatus, MessagesService, MessagesTimeouts,
                    ResolvedMessageCredential,
                },
            },
            domain::{
                asset::{
                    AssetDefinition, AssetKind, ChannelDefinition, ChannelModelDefinition,
                    InputModality, ModelDefinition, ProviderBaseUrl, ProviderDefinition,
                    ProviderModelDefinition, ProviderProtocol, RouteCandidate, RouteDefinition,
                },
                pricing::{Currency, ModelPricing},
                quota::TokenUsage,
                snapshot::{McpSnapshotData, RouteSelection, SnapshotAsset, SnapshotData},
            },
            state::LlmServices,
        };

        struct StaticSnapshotData(SnapshotData);

        #[async_trait]
        impl AssetSnapshotStore for StaticSnapshotData {
            async fn load_snapshot(&self) -> Result<SnapshotData, AssetApplicationError> {
                Ok(self.0.clone())
            }
        }

        struct AllowTargets;

        #[async_trait]
        impl ChannelTargetValidator for AllowTargets {
            async fn validate(&self, _: &ProviderBaseUrl) -> Result<(), ChannelTargetError> {
                Ok(())
            }
        }

        #[derive(Default)]
        struct RecordingMessageStore {
            finishes: Mutex<Vec<FinishMessage>>,
            fail_begin: bool,
        }

        #[async_trait]
        impl MessageStore for RecordingMessageStore {
            async fn begin_message(
                &self,
                _: crate::application::llm::BeginMessage,
            ) -> Result<crate::application::llm::BegunMessage, LlmError> {
                if self.fail_begin {
                    Err(LlmError::StoreUnavailable)
                } else {
                    Ok(crate::application::llm::BegunMessage {
                        call_id: Uuid::new_v4(),
                        authorized_group_ids: Default::default(),
                    })
                }
            }

            async fn attach_message_target(&self, _: MessageTarget) -> Result<(), LlmError> {
                Ok(())
            }

            async fn finish_message(&self, finish: FinishMessage) -> Result<(), LlmError> {
                self.finishes
                    .lock()
                    .map_err(|_| LlmError::StoreUnavailable)?
                    .push(finish);
                Ok(())
            }
        }

        struct StaticCredentialResolver(bool);

        #[async_trait]
        impl MessageCredentialResolver for StaticCredentialResolver {
            async fn resolve_message(
                &self,
                _: &RouteSelection,
            ) -> Result<ResolvedMessageCredential, LlmError> {
                if self.0 {
                    Err(LlmError::CredentialUnavailable)
                } else {
                    Ok(ResolvedMessageCredential {
                        credential_id: Uuid::new_v4(),
                        api_key: ChannelApiKey::new("sk-e2e-upstream-openai".to_owned()),
                    })
                }
            }
        }

        async fn build_e2e_state(
            upstream_base_url: &str,
            store: Arc<RecordingMessageStore>,
            credentials_unavailable: bool,
        ) -> (AppState, String) {
            let provider_model_id = Uuid::new_v4();
            let channel_model_id = Uuid::new_v4();
            let model_id = Uuid::new_v4();
            let provider_id = Uuid::new_v4();
            let channel_id = Uuid::new_v4();
            let asset = |id: Uuid, kind: AssetKind, name: &str, definition: AssetDefinition| {
                SnapshotAsset {
                    id,
                    tenant: "default".to_owned(),
                    kind,
                    name: name.to_owned(),
                    disabled: false,
                    definition,
                }
            };
            let snapshot_data = SnapshotData {
                revision: 1,
                tenants: vec!["default".to_owned()],
                assets: vec![
                    asset(
                        model_id,
                        AssetKind::Model,
                        "chat-default",
                        AssetDefinition::Model(ModelDefinition {
                            display_name: None,
                            max_context_tokens: 32_000,
                            max_request_bytes: 65_536,
                            pricing: ModelPricing {
                                currency: Currency::Cny,
                                input: 1_000_000,
                                output: 2_000_000,
                                cache_creation_input: 1_000_000,
                                cache_read_input: 500_000,
                            },
                        }),
                    ),
                    asset(
                        provider_id,
                        AssetKind::Provider,
                        "deepseek",
                        AssetDefinition::Provider(ProviderDefinition {
                            display_name: None,
                            protocol: ProviderProtocol::OpenAiCompatible,
                            base_url: ProviderBaseUrl::parse(upstream_base_url)
                                .expect("valid upstream base URL"),
                            models: vec![ProviderModelDefinition {
                                provider_model_id,
                                upstream_model: "upstream-deepseek-model".to_owned(),
                                display_name: None,
                                max_context_tokens: 32_000,
                                max_output_tokens: 4096,
                                input_modalities: std::collections::BTreeSet::from([
                                    InputModality::Text,
                                ]),
                                reasoning: None,
                                position: 0,
                            }],
                        }),
                    ),
                    asset(
                        channel_id,
                        AssetKind::Channel,
                        "openai-channel",
                        AssetDefinition::Channel(ChannelDefinition {
                            provider_id,
                            account_label: None,
                            plan_label: None,
                            models: vec![ChannelModelDefinition {
                                channel_model_id,
                                provider_model_id,
                                upstream_model: "upstream-deepseek-model".to_owned(),
                                disabled: false,
                                position: 0,
                            }],
                        }),
                    ),
                    asset(
                        Uuid::new_v4(),
                        AssetKind::Route,
                        "chat-route",
                        AssetDefinition::Route(RouteDefinition {
                            model_id,
                            group_id: None,
                            priority: None,
                            candidates: vec![RouteCandidate {
                                channel_id,
                                channel_model_id: Some(channel_model_id),
                                weight: 1,
                            }],
                        }),
                    ),
                ],
                mcp: McpSnapshotData::default(),
            };
            let snapshot = Arc::new(AssetSnapshotService::new(
                Arc::new(StaticSnapshotData(snapshot_data)),
                Arc::new(AllowTargets),
                Duration::from_secs(120),
            ));
            snapshot.refresh().await.expect("load snapshot");

            let provider =
                Arc::new(HttpMessagesProvider::new().expect("construct HTTP messages provider"));
            let messages = MessagesService::new(
                snapshot,
                store,
                Arc::new(StaticCredentialResolver(credentials_unavailable)),
                provider,
                8,
                MessagesTimeouts {
                    idle: Duration::from_secs(5),
                    total: Duration::from_secs(30),
                },
            );
            let (state, api_key) = crate::test_support::authenticated_data_plane_state();
            let base_services = state.llm().expect("existing llm services").clone();
            let services = LlmServices {
                messages,
                ..base_services
            };
            (state.with_llm_services(services), api_key)
        }

        fn post_messages_request(api_key: &str, body: Value) -> Request<Body> {
            Request::builder()
                .method("POST")
                .uri("/v1/messages")
                .header(header::CONTENT_TYPE, "application/json")
                .header("anthropic-version", "2023-06-01")
                .header("x-api-key", api_key)
                .body(Body::from(body.to_string()))
                .expect("build messages HTTP request")
        }

        #[tokio::test]
        async fn openai_compatible_channel_serves_anthropic_json_and_sse_end_to_end() {
            let upstream_calls = Arc::new(Mutex::new(
                Vec::<(Option<String>, Option<String>, Value)>::new(),
            ));
            let recorded = upstream_calls.clone();
            let upstream_app = axum::Router::new().route(
                "/v1/chat/completions",
                post(move |headers: axum::http::HeaderMap, body: axum::body::Bytes| {
                    let recorded = recorded.clone();
                    async move {
                        let json: Value =
                            serde_json::from_slice(&body).expect("valid OpenAI JSON body");
                        let bearer = headers
                            .get("authorization")
                            .and_then(|v| v.to_str().ok())
                            .map(str::to_owned);
                        let downstream_key = headers
                            .get("x-api-key")
                            .and_then(|v| v.to_str().ok())
                            .map(str::to_owned);
                        recorded
                            .lock()
                            .expect("upstream calls")
                            .push((bearer, downstream_key, json.clone()));
                        if json["stream"] == true {
                            let sse = concat!(
                                "data: {\"id\":\"chatcmpl-e2e\",\"object\":\"chat.completion.chunk\",\"model\":\"upstream-private\",\"choices\":[{\"index\":0,\"delta\":{\"role\":\"assistant\",\"content\":\"pong\"},\"finish_reason\":null}]}\n\n",
                                "data: {\"id\":\"chatcmpl-e2e\",\"object\":\"chat.completion.chunk\",\"model\":\"upstream-private\",\"choices\":[{\"index\":0,\"delta\":{},\"finish_reason\":\"stop\"}]}\n\n",
                                "data: {\"id\":\"chatcmpl-e2e\",\"object\":\"chat.completion.chunk\",\"model\":\"upstream-private\",\"choices\":[],\"usage\":{\"prompt_tokens\":11,\"completion_tokens\":4,\"prompt_tokens_details\":{\"cached_tokens\":1}}}\n\n",
                                "data: [DONE]\n\n"
                            );
                            axum::response::Response::builder()
                                .header(header::CONTENT_TYPE, "text/event-stream")
                                .body(Body::from(sse))
                                .expect("SSE response")
                        } else {
                            axum::Json(json!({
                                "id": "chatcmpl-e2e-complete",
                                "object": "chat.completion",
                                "model": "upstream-private",
                                "choices": [{
                                    "index": 0,
                                    "message": {"role": "assistant", "content": "pong from openai"},
                                    "finish_reason": "stop"
                                }],
                                "usage": {
                                    "prompt_tokens": 11,
                                    "completion_tokens": 4,
                                    "prompt_tokens_details": {"cached_tokens": 1}
                                }
                            }))
                            .into_response()
                        }
                    }
                }),
            );
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
                .await
                .expect("bind e2e upstream");
            let address = listener.local_addr().expect("e2e upstream address");
            let server_task = tokio::spawn(async move {
                axum::serve(listener, upstream_app)
                    .await
                    .expect("serve e2e upstream");
            });

            let store = Arc::new(RecordingMessageStore::default());
            let (state, api_key) =
                build_e2e_state(&format!("http://{address}/v1"), store.clone(), false).await;

            // Non-streaming JSON response.
            let complete_response =
                crate::adapter::inbound::http::router::build_router(state.clone())
                    .oneshot(post_messages_request(
                        &api_key,
                        json!({
                            "model": "chat-default",
                            "max_tokens": 32,
                            "messages": [{"role": "user", "content": "ping"}]
                        }),
                    ))
                    .await
                    .expect("complete route response");
            assert_eq!(complete_response.status(), StatusCode::OK);
            let body = to_bytes(complete_response.into_body(), 1 << 20)
                .await
                .expect("complete body");
            let text = String::from_utf8(body.to_vec()).expect("utf8 body");
            assert!(!text.contains("upstream-private"), "{text}");
            let json_body: Value = serde_json::from_slice(&body).expect("response JSON");
            assert_eq!(json_body["type"], "message");
            assert_eq!(json_body["role"], "assistant");
            assert_eq!(json_body["model"], "chat-default");
            assert_eq!(json_body["stop_reason"], "end_turn");
            assert_eq!(
                json_body["content"],
                json!([{"type": "text", "text": "pong from openai"}])
            );
            assert_eq!(json_body["usage"]["input_tokens"], 10);
            assert_eq!(json_body["usage"]["output_tokens"], 4);
            assert_eq!(json_body["usage"]["cache_read_input_tokens"], 1);

            // Streaming SSE response.
            let stream_response = crate::adapter::inbound::http::router::build_router(state)
                .oneshot(post_messages_request(
                    &api_key,
                    json!({
                        "model": "chat-default",
                        "max_tokens": 32,
                        "stream": true,
                        "messages": [{"role": "user", "content": "ping stream"}]
                    }),
                ))
                .await
                .expect("stream route response");
            assert_eq!(stream_response.status(), StatusCode::OK);
            assert!(
                stream_response
                    .headers()
                    .get(header::CONTENT_TYPE)
                    .and_then(|value| value.to_str().ok())
                    .is_some_and(|value| value.starts_with("text/event-stream"))
            );
            let body = to_bytes(stream_response.into_body(), 1 << 20)
                .await
                .expect("SSE body");
            let sse_text = String::from_utf8(body.to_vec()).expect("utf8 SSE");
            assert!(!sse_text.contains("upstream-private"), "{sse_text}");
            assert!(sse_text.contains("event: message_start"), "{sse_text}");
            assert!(sse_text.contains(r#""input_tokens":0"#), "{sse_text}");
            assert!(sse_text.contains("pong"), "{sse_text}");
            assert!(sse_text.contains("event: message_delta"), "{sse_text}");
            assert!(sse_text.contains(r#""output_tokens":4"#), "{sse_text}");
            assert!(sse_text.contains("event: message_stop"), "{sse_text}");

            let calls = upstream_calls.lock().expect("calls");
            assert_eq!(calls.len(), 2);
            for (bearer, downstream_key, body) in calls.iter() {
                assert_eq!(bearer.as_deref(), Some("Bearer sk-e2e-upstream-openai"));
                assert_eq!(downstream_key.as_deref(), None);
                assert_eq!(body["model"], "upstream-deepseek-model");
            }
            drop(calls);

            let finishes = store.finishes.lock().expect("finishes");
            assert_eq!(finishes.len(), 2);
            for finish in finishes.iter() {
                assert_eq!(finish.status, MessageTerminalStatus::Succeeded);
                assert_eq!(finish.error_code, None);
                assert_eq!(
                    finish.usage,
                    TokenUsage {
                        input: Some(10),
                        output: Some(4),
                        cache_creation_input: None,
                        cache_read_input: Some(1),
                    }
                );
            }
            server_task.abort();
        }

        #[tokio::test]
        async fn credential_and_store_failures_return_specific_503_api_error_envelopes() {
            let upstream_base = "http://127.0.0.1:9/v1".to_owned();

            let store = Arc::new(RecordingMessageStore::default());
            let (state, api_key) = build_e2e_state(&upstream_base, store, true).await;
            let response = crate::adapter::inbound::http::router::build_router(state)
                .oneshot(post_messages_request(
                    &api_key,
                    json!({
                        "model": "chat-default",
                        "max_tokens": 16,
                        "messages": [{"role": "user", "content": "hi"}]
                    }),
                ))
                .await
                .expect("credential failure response");
            assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
            let body = to_bytes(response.into_body(), 4096).await.expect("body");
            let json: Value = serde_json::from_slice(&body).expect("json");
            assert_eq!(json["error"]["type"], "api_error");
            assert_eq!(
                json["error"]["message"],
                "The selected channel credential is unavailable."
            );

            let store = Arc::new(RecordingMessageStore {
                fail_begin: true,
                ..RecordingMessageStore::default()
            });
            let (state, api_key) = build_e2e_state(&upstream_base, store, false).await;
            let response = crate::adapter::inbound::http::router::build_router(state)
                .oneshot(post_messages_request(
                    &api_key,
                    json!({
                        "model": "chat-default",
                        "max_tokens": 16,
                        "messages": [{"role": "user", "content": "hi"}]
                    }),
                ))
                .await
                .expect("store failure response");
            assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
            let body = to_bytes(response.into_body(), 4096).await.expect("body");
            let json: Value = serde_json::from_slice(&body).expect("json");
            assert_eq!(json["error"]["type"], "api_error");
            assert_eq!(
                json["error"]["message"],
                "The model gateway storage is temporarily unavailable."
            );
        }
    }
}
