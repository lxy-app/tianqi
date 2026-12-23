use axum::{
    body::Body,
    http::{Request, StatusCode, header},
    response::Response,
};
use tianqi_gateway::{
    router::build_router, state::AppState, test_support::authenticated_data_plane_state,
};
use tower::ServiceExt as _;

fn model_request(uri: &str, api_key: Option<&str>, version: Option<&str>) -> Request<Body> {
    let mut request = Request::builder().method("GET").uri(uri);
    if let Some(api_key) = api_key {
        request = request.header("x-api-key", api_key);
    }
    if let Some(version) = version {
        request = request.header("anthropic-version", version);
    }
    request.body(Body::empty()).expect("request")
}

async fn json_body(response: Response) -> serde_json::Value {
    let body = axum::body::to_bytes(response.into_body(), 64 * 1024)
        .await
        .expect("response body");
    serde_json::from_slice(&body).expect("JSON response")
}

#[tokio::test]
async fn model_discovery_requires_anthropic_version_and_a_data_plane_credential() {
    let app = build_router(AppState::new());
    let response = app
        .clone()
        .oneshot(model_request(
            "/v1/models?limit=1000",
            None,
            Some("2023-06-01"),
        ))
        .await
        .expect("router");
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
    assert_eq!(response.headers()[header::CACHE_CONTROL], "no-store");
    let value = json_body(response).await;
    assert_eq!(value["error"]["type"], "authentication_error");

    let response = app
        .oneshot(model_request(
            "/v1/models",
            Some("not-a-real-key"),
            Some("2024-01-01"),
        ))
        .await
        .expect("router");
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert_eq!(
        json_body(response).await["error"]["type"],
        "invalid_request_error"
    );
}

#[tokio::test]
async fn model_discovery_returns_only_authorized_models_and_paginates_by_logical_name() {
    let (state, api_key) = authenticated_data_plane_state();
    let app = build_router(state);

    let response = app
        .clone()
        .oneshot(model_request(
            "/v1/models?limit=1",
            Some(&api_key),
            Some("2023-06-01"),
        ))
        .await
        .expect("router");
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(response.headers()[header::CACHE_CONTROL], "no-store");
    let first = json_body(response).await;
    assert_eq!(first["has_more"], true);
    assert_eq!(first["first_id"], "alpha-chat");
    assert_eq!(first["last_id"], "alpha-chat");
    let items = first["data"].as_array().expect("model data");
    assert_eq!(items.len(), 1);
    assert_eq!(items[0]["type"], "model");
    assert_eq!(items[0]["id"], "alpha-chat");
    assert_eq!(items[0]["display_name"], "Alpha Chat");
    assert_eq!(items[0]["created_at"], "2023-11-14T22:13:20Z");
    assert_eq!(items[0]["context_window"], 32_000);
    assert_eq!(items[0].as_object().expect("model object").len(), 5);

    let response = app
        .clone()
        .oneshot(model_request(
            "/v1/models?limit=1000&after_id=alpha-chat",
            Some(&api_key),
            Some("2023-06-01"),
        ))
        .await
        .expect("router");
    let next = json_body(response).await;
    assert_eq!(next["has_more"], false);
    assert_eq!(next["data"][0]["id"], "zeta-chat");
    assert_eq!(next["data"][0]["display_name"], "zeta-chat");
    assert_eq!(next["data"][0]["context_window"], 64_000);

    let response = app
        .clone()
        .oneshot(model_request(
            "/v1/models?limit=1&before_id=zeta-chat",
            Some(&api_key),
            Some("2023-06-01"),
        ))
        .await
        .expect("router");
    let previous = json_body(response).await;
    assert_eq!(previous["has_more"], false);
    assert_eq!(previous["data"][0]["id"], "alpha-chat");

    let serialized = next.to_string();
    for filtered in [
        "ungranted-chat",
        "disabled-chat",
        "provider",
        "channel",
        "base_url",
        "credential",
        "max_request_bytes",
    ] {
        assert!(
            !serialized.contains(filtered),
            "unexpected field: {filtered}"
        );
    }

    let response = app
        .clone()
        .oneshot(
            Request::builder()
                .method("GET")
                .uri("/v1/models?limit=1000")
                .header(header::AUTHORIZATION, "Bearer test-oidc-access-token")
                .header("anthropic-version", "2023-06-01")
                .body(Body::empty())
                .expect("request"),
        )
        .await
        .expect("router");
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(
        json_body(response).await["data"].as_array().map(Vec::len),
        Some(2)
    );

    let response = app
        .clone()
        .oneshot(
            Request::builder()
                .method("GET")
                .uri("/v1/models")
                .header("x-api-key", &api_key)
                .header(header::AUTHORIZATION, "Bearer test-oidc-access-token")
                .header("anthropic-version", "2023-06-01")
                .body(Body::empty())
                .expect("request"),
        )
        .await
        .expect("router");
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);

    for uri in [
        "/v1/models?limit=0",
        "/v1/models?limit=1001",
        "/v1/models?before_id=alpha-chat&after_id=zeta-chat",
        "/v1/models?after_id=not-authorized",
        "/v1/models?unexpected=true",
    ] {
        let response = app
            .clone()
            .oneshot(model_request(uri, Some(&api_key), Some("2023-06-01")))
            .await
            .expect("router");
        assert_eq!(response.status(), StatusCode::BAD_REQUEST, "URI: {uri}");
        assert_eq!(
            json_body(response).await["error"]["type"],
            "invalid_request_error"
        );
    }
}

#[tokio::test]
async fn bound_api_key_model_discovery_does_not_fall_back_to_other_user_groups() {
    let (state, _) = authenticated_data_plane_state();
    let app = build_router(state);
    let bound_key = format!("tq_sk_{}", "b".repeat(43));
    let response = app
        .oneshot(model_request(
            "/v1/models?limit=1000",
            Some(&bound_key),
            Some("2023-06-01"),
        ))
        .await
        .expect("router");
    assert_eq!(response.status(), StatusCode::OK);
    let value = json_body(response).await;
    assert_eq!(value["data"].as_array().map(Vec::len), Some(0));
    assert_eq!(value["has_more"], false);
}

#[tokio::test]
async fn messages_requires_a_data_plane_credential_and_uses_anthropic_errors() {
    let response = build_router(AppState::new())
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/v1/messages?beta=true")
                .header(header::CONTENT_TYPE, "application/json")
                .header("anthropic-version", "2023-06-01")
                .body(Body::from(
                    r#"{"model":"chat-default","messages":[{"role":"user","content":"hello"}],"max_tokens":10}"#,
                ))
                .expect("request"),
        )
        .await
        .expect("router");
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
    assert_eq!(response.headers()[header::CACHE_CONTROL], "no-store");
    let body = axum::body::to_bytes(response.into_body(), 16 * 1024)
        .await
        .expect("error body");
    let value: serde_json::Value = serde_json::from_slice(&body).expect("JSON error");
    assert_eq!(value["type"], "error");
    assert_eq!(value["error"]["type"], "authentication_error");
    assert!(
        value
            .get("error")
            .and_then(|error| error.get("code"))
            .is_none()
    );
}

#[tokio::test]
async fn messages_rejects_wrong_protocol_version_before_forwarding() {
    let response = build_router(AppState::new())
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/v1/messages")
                .header(header::CONTENT_TYPE, "application/json")
                .header("anthropic-version", "2024-01-01")
                .header("x-api-key", "not-a-real-key")
                .body(Body::from("{}"))
                .expect("request"),
        )
        .await
        .expect("router");
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    let body = axum::body::to_bytes(response.into_body(), 16 * 1024)
        .await
        .expect("error body");
    let value: serde_json::Value = serde_json::from_slice(&body).expect("JSON error");
    assert_eq!(value["error"]["type"], "invalid_request_error");
}

#[tokio::test]
async fn openai_chat_completions_remains_unregistered() {
    let response = build_router(AppState::new())
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/v1/chat/completions")
                .body(Body::from("{}"))
                .expect("request"),
        )
        .await
        .expect("router");
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn tool_calling_messages_pass_the_http_contract_before_route_lookup() {
    let (state, api_key) = authenticated_data_plane_state();
    let response = build_router(state)
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/v1/messages?beta=true")
                .header(header::CONTENT_TYPE, "application/json")
                .header("anthropic-version", "2023-06-01")
                .header("x-api-key", &api_key)
                .body(Body::from(
                    serde_json::json!({
                        "model": "chat-default",
                        "max_tokens": 64,
                        "stream": true,
                        "system": [{
                            "type": "text",
                            "text": "be concise",
                            "cache_control": {"type": "ephemeral"}
                        }],
                        "tools": [{
                            "name": "bash",
                            "description": "run a command",
                            "input_schema": {"type": "object"},
                            "eager_input_streaming": true,
                            "cache_control": {"type": "ephemeral"}
                        }],
                        "messages": [
                            {"role": "user", "content": "list files"},
                            {"role": "assistant", "content": [{
                                "type": "tool_use",
                                "id": "call-1",
                                "name": "bash",
                                "input": {"command": "ls"}
                            }]},
                            {"role": "user", "content": [{
                                "type": "tool_result",
                                "tool_use_id": "call-1",
                                "content": "README.md",
                                "is_error": false
                            }]}
                        ]
                    })
                    .to_string(),
                ))
                .expect("request"),
        )
        .await
        .expect("router");
    // The isolated fixture authenticates and validates the request but has no
    // loaded route snapshot, so the next failure is snapshot availability
    // rather than request parsing.
    assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(
        json_body(response).await["error"]["type"],
        "overloaded_error"
    );
}

#[tokio::test]
async fn dsh_high_thinking_and_signed_history_pass_the_http_contract() {
    let (state, api_key) = authenticated_data_plane_state();
    let response = build_router(state)
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/v1/messages")
                .header(header::CONTENT_TYPE, "application/json")
                .header("anthropic-version", "2023-06-01")
                .header("x-api-key", &api_key)
                .body(Body::from(
                    serde_json::json!({
                        "model": "chat-default",
                        "max_tokens": 4096,
                        "stream": true,
                        "thinking": {
                            "type": "enabled",
                            "budget_tokens": 3072,
                            "display": "summarized"
                        },
                        "betas": ["interleaved-thinking-2025-05-14"],
                        "messages": [
                            {"role": "user", "content": "hello"},
                            {"role": "assistant", "content": [
                                {
                                    "type": "thinking",
                                    "thinking": "considering",
                                    "signature": "signed"
                                },
                                {"type": "text", "text": "answer"}
                            ]},
                            {"role": "user", "content": "continue"}
                        ]
                    })
                    .to_string(),
                ))
                .expect("request"),
        )
        .await
        .expect("router");
    // Passing parsing and command conversion reaches route lookup. The
    // isolated fixture intentionally has no loaded route snapshot.
    assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(
        json_body(response).await["error"]["type"],
        "overloaded_error"
    );
}

#[tokio::test]
async fn base64_image_messages_pass_the_http_contract_before_route_lookup() {
    let (state, api_key) = authenticated_data_plane_state();
    let response = build_router(state)
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/v1/messages")
                .header(header::CONTENT_TYPE, "application/json")
                .header("anthropic-version", "2023-06-01")
                .header("x-api-key", &api_key)
                .body(Body::from(
                    serde_json::json!({
                        "model": "chat-default",
                        "max_tokens": 64,
                        "stream": true,
                        "messages": [{"role": "user", "content": [
                            {
                                "type": "image",
                                "source": {
                                    "type": "base64",
                                    "media_type": "image/webp",
                                    "data": "AA=="
                                },
                                "cache_control": {"type": "ephemeral"}
                            },
                            {"type": "text", "text": "describe this image"}
                        ]}]
                    })
                    .to_string(),
                ))
                .expect("request"),
        )
        .await
        .expect("router");
    assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(
        json_body(response).await["error"]["type"],
        "overloaded_error"
    );
}

#[tokio::test]
async fn invalid_image_blocks_are_rejected_before_route_lookup() {
    let (state, api_key) = authenticated_data_plane_state();
    for content in [
        serde_json::json!([
            {"type": "image", "source": {"type": "url", "url": "https://example.com/image.png"}}
        ]),
        serde_json::json!([
            {"type": "image", "source": {"type": "base64", "media_type": "image/png", "data": "not base64"}}
        ]),
        serde_json::json!([
            {"type": "image", "source": {"type": "base64", "media_type": "image/svg+xml", "data": "AA=="}}
        ]),
        serde_json::json!([
            {"type": "image", "source": {"type": "base64", "media_type": "image/png", "data": "AA==", "url": "https://example.com"}}
        ]),
        serde_json::json!([
            {"type": "tool_result", "tool_use_id": "call-1", "content": [
                {"type": "image", "source": {"type": "base64", "media_type": "image/png", "data": "AA=="}}
            ]}
        ]),
    ] {
        let response = build_router(state.clone())
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/v1/messages")
                    .header(header::CONTENT_TYPE, "application/json")
                    .header("anthropic-version", "2023-06-01")
                    .header("x-api-key", &api_key)
                    .body(Body::from(
                        serde_json::json!({
                            "model": "chat-default",
                            "max_tokens": 64,
                            "messages": [{"role": "user", "content": content}]
                        })
                        .to_string(),
                    ))
                    .expect("request"),
            )
            .await
            .expect("router");
        assert_eq!(response.status(), StatusCode::BAD_REQUEST);
        assert_eq!(
            json_body(response).await["error"]["type"],
            "invalid_request_error"
        );
    }
}
