use async_trait::async_trait;

use super::{
    anthropic_messages::{HttpAnthropicProvider, build_shared_client},
    openai_messages::HttpOpenAiMessagesProvider,
};
use crate::{
    application::llm::{AnthropicProvider, AnthropicRequest, AnthropicResponse, ProviderError},
    domain::asset::ProviderProtocol,
};

/// Routes Messages invocations to the upstream protocol adapter registered for
/// the selected Provider's protocol, sharing one HTTP connection pool.
pub(crate) struct HttpMessagesProvider {
    anthropic: HttpAnthropicProvider,
    openai: HttpOpenAiMessagesProvider,
}

impl HttpMessagesProvider {
    pub(crate) fn new() -> Result<Self, ProviderError> {
        let client = build_shared_client()?;
        Ok(Self {
            anthropic: HttpAnthropicProvider::with_client(client.clone()),
            openai: HttpOpenAiMessagesProvider::with_client(client),
        })
    }
}

#[async_trait]
impl AnthropicProvider for HttpMessagesProvider {
    async fn execute(
        &self,
        request: AnthropicRequest<'_>,
    ) -> Result<AnthropicResponse, ProviderError> {
        match request.target.protocol {
            ProviderProtocol::AnthropicMessages => self.anthropic.execute(request).await,
            ProviderProtocol::OpenAiCompatible => self.openai.execute(request).await,
        }
    }
}

#[cfg(test)]
mod tests {
    use axum::{Json, Router, routing::post};
    use serde_json::json;
    use uuid::Uuid;

    use super::*;
    use crate::{
        application::asset::ChannelApiKey,
        domain::{
            asset::{ProviderBaseUrl, ProviderProtocol},
            snapshot::RouteSelection,
        },
    };

    fn target(base_url: &str, protocol: ProviderProtocol) -> RouteSelection {
        RouteSelection {
            route_id: Uuid::new_v4(),
            model_id: Uuid::new_v4(),
            provider_id: Uuid::new_v4(),
            channel_id: Uuid::new_v4(),
            channel_name: "dispatch-channel".to_owned(),
            channel_model_id: Uuid::new_v4(),
            protocol,
            base_url: ProviderBaseUrl::parse(base_url).expect("valid base URL"),
            upstream_model: "upstream-model".to_owned(),
            max_output_tokens: 1024,
            max_context_tokens: 16_000,
            matched_group_id: None,
            route_priority: None,
            selection: crate::domain::snapshot::RouteSelectionKind::Default,
        }
    }

    #[tokio::test]
    async fn dispatches_to_the_selected_provider_protocol_endpoint() {
        let app = Router::new()
            .route(
                "/v1/chat/completions",
                post(|| async {
                    Json(json!({
                        "id": "chatcmpl-dispatch",
                        "object": "chat.completion",
                        "model": "up-openai",
                        "choices": [{
                            "index": 0,
                            "message": {"role": "assistant", "content": "from openai"},
                            "finish_reason": "stop"
                        }],
                        "usage": {"prompt_tokens": 3, "completion_tokens": 2}
                    }))
                }),
            )
            .route(
                "/anthropic/v1/messages",
                post(|| async {
                    Json(json!({
                        "id": "msg-dispatch",
                        "type": "message",
                        "role": "assistant",
                        "model": "up-anthropic",
                        "content": [{"type": "text", "text": "from anthropic"}],
                        "stop_reason": "end_turn",
                        "usage": {"input_tokens": 4, "output_tokens": 3}
                    }))
                }),
            );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind dispatch mock");
        let address = listener.local_addr().expect("dispatch mock address");
        let server = tokio::spawn(async move {
            axum::serve(listener, app)
                .await
                .expect("serve dispatch mock");
        });

        let provider = HttpMessagesProvider::new().expect("messages provider");
        let credential = ChannelApiKey::new("sk-dispatch".to_owned());
        let messages = Vec::new();
        let tools = Vec::new();

        for (protocol, base, expected_text) in [
            (
                ProviderProtocol::OpenAiCompatible,
                format!("http://{address}/v1"),
                "from openai",
            ),
            (
                ProviderProtocol::AnthropicMessages,
                format!("http://{address}/anthropic"),
                "from anthropic",
            ),
        ] {
            let target = target(&base, protocol);
            let response = provider
                .execute(AnthropicRequest {
                    target: &target,
                    logical_model: "logical-dispatch",
                    credential: &credential,
                    messages: &messages,
                    system: None,
                    tools: &tools,
                    thinking: None,
                    max_tokens: 32,
                    stream: false,
                })
                .await
                .expect("dispatched invocation");
            let AnthropicResponse::Complete(result) = response else {
                panic!("expected complete result");
            };
            assert_eq!(result.logical_model, "logical-dispatch");
            let texts: Vec<&str> = result
                .content
                .iter()
                .map(|block| match block {
                    crate::application::llm::ResponseBlock::Text { text } => text.as_str(),
                    _ => panic!("expected text block"),
                })
                .collect();
            assert_eq!(texts, vec![expected_text]);
        }

        server.abort();
    }
}
