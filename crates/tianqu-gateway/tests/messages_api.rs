use axum::{
    body::Body,
    http::{Request, StatusCode, header},
};
use tianqu_gateway::{router::build_router, state::AppState};
use tower::ServiceExt as _;

#[tokio::test]
async fn messages_requires_a_data_plane_credential_and_uses_anthropic_errors() {
    let response = build_router(AppState::new())
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/v1/messages")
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
