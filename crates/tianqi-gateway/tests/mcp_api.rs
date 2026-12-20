use axum::{
    Router,
    body::{Body, Bytes},
    http::{Request, StatusCode, header},
    response::Response,
};
use serde_json::{Value, json};
use tianqi_gateway::{
    router::build_router,
    test_support::{
        MCP_TEST_SERVICE_NAME, MCP_TEST_TOOL_NAME, authenticated_mcp_denied_state,
        authenticated_mcp_state,
    },
};
use tower::ServiceExt;

const BASE_URI: &str = "http://127.0.0.1:8080";

fn initialize_body() -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "initialize",
        "params": {
            "protocolVersion": "2025-06-18",
            "capabilities": {},
            "clientInfo": {"name": "tianqi-test", "version": "1.0"}
        }
    })
}

fn request(
    service: &str,
    token: Option<&str>,
    session_id: Option<&str>,
    origin: Option<&str>,
    host: Option<&str>,
    body: Option<Value>,
) -> Request<Body> {
    let mut builder = Request::builder()
        .method("POST")
        .uri(format!("{BASE_URI}/mcp/{service}"))
        .header(header::ACCEPT, "application/json, text/event-stream");
    if let Some(token) = token {
        builder = builder.header("x-api-key", token);
    }
    if let Some(session_id) = session_id {
        builder = builder
            .header("mcp-session-id", session_id)
            .header("MCP-Protocol-Version", "2025-06-18");
    }
    if let Some(origin) = origin {
        builder = builder.header(header::ORIGIN, origin);
    }
    if let Some(host) = host {
        builder = builder.header(header::HOST, host);
    }
    match body {
        Some(body) => builder
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(body.to_string()))
            .expect("valid request"),
        None => builder.body(Body::empty()).expect("valid request"),
    }
}

async fn send(app: &Router, request: Request<Body>) -> Response {
    app.clone()
        .oneshot(request)
        .await
        .expect("router should not fail")
}

async fn body(response: Response) -> Bytes {
    axum::body::to_bytes(response.into_body(), 2 * 1024 * 1024)
        .await
        .expect("response body")
}

async fn json_body(response: Response) -> (StatusCode, Value) {
    let status = response.status();
    let content_type = response
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .unwrap_or_default()
        .to_owned();
    let body = body(response).await;
    if content_type.starts_with("text/event-stream") {
        let text = String::from_utf8_lossy(&body);
        let value = text
            .lines()
            .filter_map(|line| line.strip_prefix("data: "))
            .filter_map(|data| serde_json::from_str::<Value>(data).ok())
            .find(|value| value.get("jsonrpc").is_some())
            .unwrap_or_else(|| panic!("expected an SSE JSON-RPC event, got {text:?}"));
        return (status, value);
    }
    let value = serde_json::from_slice(&body).unwrap_or_else(|_| {
        panic!(
            "expected JSON body, got status {status} and body {:?}",
            String::from_utf8_lossy(&body)
        )
    });
    (status, value)
}

async fn initialize(app: &Router, token: &str) -> String {
    let response = send(
        app,
        request(
            MCP_TEST_SERVICE_NAME,
            Some(token),
            None,
            None,
            None,
            Some(initialize_body()),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let session_id = response
        .headers()
        .get("mcp-session-id")
        .expect("initialize must return a session id")
        .to_str()
        .expect("session id is visible ASCII")
        .to_owned();
    let (_, value) = json_body(response).await;
    assert_eq!(value["result"]["serverInfo"]["name"], "tianqi-gateway");

    let notification = send(
        app,
        request(
            MCP_TEST_SERVICE_NAME,
            Some(token),
            Some(&session_id),
            None,
            None,
            Some(json!({"jsonrpc": "2.0", "method": "notifications/initialized"})),
        ),
    )
    .await;
    assert_eq!(notification.status(), StatusCode::ACCEPTED);
    session_id
}

#[tokio::test]
async fn mcp_requires_a_data_plane_credential() {
    let (state, _) = authenticated_mcp_state().await;
    let app = build_router(state);

    let response = send(
        &app,
        request(
            MCP_TEST_SERVICE_NAME,
            None,
            None,
            None,
            None,
            Some(initialize_body()),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
    assert_eq!(response.headers()[header::WWW_AUTHENTICATE], "Bearer");
    assert_eq!(response.headers()[header::CACHE_CONTROL], "no-store");
}

#[tokio::test]
async fn mcp_default_deny_rejects_service_use_before_a_session_is_created() {
    let (state, token) = authenticated_mcp_denied_state().await;
    let app = build_router(state);

    let response = send(
        &app,
        request(
            MCP_TEST_SERVICE_NAME,
            Some(&token),
            None,
            None,
            None,
            Some(initialize_body()),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::FORBIDDEN);
    let (_, value) = json_body(response).await;
    assert_eq!(value["error"]["code"], "forbidden");
}

#[tokio::test]
async fn mcp_unknown_service_is_not_disclosed() {
    let (state, token) = authenticated_mcp_state().await;
    let app = build_router(state);

    let response = send(
        &app,
        request(
            "missing-service",
            Some(&token),
            None,
            None,
            None,
            Some(initialize_body()),
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn mcp_initialize_list_and_call_form_a_minimal_protocol_loop() {
    let (state, token) = authenticated_mcp_state().await;
    let app = build_router(state);
    let session_id = initialize(&app, &token).await;

    let list = send(
        &app,
        request(
            MCP_TEST_SERVICE_NAME,
            Some(&token),
            Some(&session_id),
            None,
            None,
            Some(json!({"jsonrpc": "2.0", "id": 2, "method": "tools/list"})),
        ),
    )
    .await;
    let (status, value) = json_body(list).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(value["result"]["tools"][0]["name"], MCP_TEST_TOOL_NAME);
    assert_eq!(
        value["result"]["tools"][0]["annotations"]["readOnlyHint"],
        true
    );
    assert_eq!(
        value["result"]["tools"][0]["inputSchema"]["additionalProperties"],
        false
    );

    let call = send(
        &app,
        request(
            MCP_TEST_SERVICE_NAME,
            Some(&token),
            Some(&session_id),
            None,
            None,
            Some(json!({
                "jsonrpc": "2.0",
                "id": 3,
                "method": "tools/call",
                "params": {
                    "name": MCP_TEST_TOOL_NAME,
                    "arguments": {"id": 42, "status": "open"}
                }
            })),
        ),
    )
    .await;
    let (status, value) = json_body(call).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        value["result"]["structuredContent"],
        json!({
            "operation": "invoice.get",
            "arguments": {"id": "42", "status": "open"}
        })
    );
    assert_eq!(value["result"]["isError"], false);
}

#[tokio::test]
async fn mcp_rejects_unknown_tools_and_invalid_arguments_without_calling_upstream() {
    let (state, token) = authenticated_mcp_state().await;
    let app = build_router(state);
    let session_id = initialize(&app, &token).await;

    let unknown = send(
        &app,
        request(
            MCP_TEST_SERVICE_NAME,
            Some(&token),
            Some(&session_id),
            None,
            None,
            Some(json!({
                "jsonrpc": "2.0",
                "id": 4,
                "method": "tools/call",
                "params": {"name": "invoice.unknown", "arguments": {}}
            })),
        ),
    )
    .await;
    let (_, value) = json_body(unknown).await;
    assert_eq!(value["error"]["code"], -32601);

    let invalid = send(
        &app,
        request(
            MCP_TEST_SERVICE_NAME,
            Some(&token),
            Some(&session_id),
            None,
            None,
            Some(json!({
                "jsonrpc": "2.0",
                "id": 5,
                "method": "tools/call",
                "params": {
                    "name": MCP_TEST_TOOL_NAME,
                    "arguments": {"id": "not-an-integer"}
                }
            })),
        ),
    )
    .await;
    let (_, value) = json_body(invalid).await;
    assert_eq!(value["error"]["code"], -32602);
}

#[tokio::test]
async fn mcp_rejects_disallowed_host_and_origin_headers() {
    let (state, token) = authenticated_mcp_state().await;
    let app = build_router(state);

    let bad_host = send(
        &app,
        request(
            MCP_TEST_SERVICE_NAME,
            Some(&token),
            None,
            None,
            Some("rebind.example"),
            Some(initialize_body()),
        ),
    )
    .await;
    assert_eq!(bad_host.status(), StatusCode::FORBIDDEN);

    let bad_origin = send(
        &app,
        request(
            MCP_TEST_SERVICE_NAME,
            Some(&token),
            None,
            Some("https://evil.example"),
            None,
            Some(initialize_body()),
        ),
    )
    .await;
    assert_eq!(bad_origin.status(), StatusCode::FORBIDDEN);
}
