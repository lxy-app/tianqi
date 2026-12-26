use axum::{
    Router,
    body::{Body, Bytes},
    http::{Request, StatusCode, header},
    response::Response,
};
use tianqi_gateway::{
    openapi::document,
    router::{build_router, build_router_with_docs},
    state::AppState,
    test_support::authenticated_state,
};
use tower::ServiceExt;

async fn get(app: Router, uri: &str) -> Response {
    get_with_cookie(app, uri, None).await
}

async fn get_with_cookie(app: Router, uri: &str, cookie: Option<&str>) -> Response {
    let mut request = Request::builder().uri(uri);
    if let Some(cookie) = cookie {
        request = request.header(header::COOKIE, format!("tianqi_session={cookie}"));
    }
    app.oneshot(
        request
            .body(Body::empty())
            .expect("request should be valid"),
    )
    .await
    .expect("router should not fail")
}

async fn body(response: Response) -> Bytes {
    axum::body::to_bytes(response.into_body(), 2 * 1024 * 1024)
        .await
        .expect("response body should be readable")
}

#[tokio::test]
async fn enabled_docs_serve_the_generated_openapi_document() {
    let (state, token) = authenticated_state(&["viewer"]);
    let app = build_router_with_docs(state, true);
    let response = get_with_cookie(app, "/api-docs/openapi.json", Some(&token)).await;

    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(response.headers()[header::CONTENT_TYPE], "application/json");
    let value: serde_json::Value =
        serde_json::from_slice(&body(response).await).expect("response should be JSON");
    let expected = serde_json::to_value(document()).expect("OpenAPI document should serialize");
    assert_eq!(value, expected);
}

#[tokio::test]
async fn enabled_docs_serve_swagger_ui() {
    let (state, token) = authenticated_state(&["viewer"]);
    let app = build_router_with_docs(state, true);

    let response = get_with_cookie(app.clone(), "/docs", Some(&token)).await;
    assert_eq!(response.status(), StatusCode::SEE_OTHER);
    assert_eq!(response.headers()[header::LOCATION], "/docs/");

    let response = get_with_cookie(app, "/docs/", Some(&token)).await;
    assert_eq!(response.status(), StatusCode::OK);
    let content_type = response.headers()[header::CONTENT_TYPE]
        .to_str()
        .expect("content type should be visible ASCII");
    assert!(content_type.starts_with("text/html"));
    let body = body(response).await;
    assert!(String::from_utf8_lossy(&body).contains("Swagger UI"));
}

#[tokio::test]
async fn enabled_docs_reject_anonymous_access() {
    let app = build_router_with_docs(AppState::new(), true);

    let response = get(app, "/api-docs/openapi.json").await;
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn docs_routes_are_not_mounted_when_disabled() {
    let app = build_router(AppState::new());

    let response = get(app.clone(), "/api-docs/openapi.json").await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    let response = get(app, "/docs/").await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
}

#[test]
fn exported_document_matches_the_runtime_contract() {
    let exported: serde_json::Value =
        serde_json::from_str(include_str!("../../../web/openapi.json"))
            .expect("exported OpenAPI document should be valid JSON; run make api-generate");
    let runtime = serde_json::to_value(document()).expect("OpenAPI document should serialize");

    assert_eq!(
        exported, runtime,
        "web/openapi.json is stale; run make api-generate"
    );

    let operation = &exported["paths"]["/api/admin/v1/overview"]["get"];
    assert_eq!(
        operation["responses"]["200"]["description"],
        "Service overview and readiness"
    );
    assert_eq!(
        operation["responses"]["200"]["content"]["application/json"]["schema"]["$ref"],
        "#/components/schemas/OverviewResponse"
    );

    for (path, schema) in [
        ("/v1/models", "AnthropicModelListResponse"),
        ("/api/me/v1/models", "AccountModelListResponse"),
        ("/api/me/v1/api-key-policy", "ApiKeyPolicyResponse"),
        (
            "/api/admin/v1/users/{id}/api-key-policy",
            "ApiKeyPolicyResponse",
        ),
    ] {
        assert_eq!(
            exported["paths"][path]["get"]["responses"]["200"]["content"]["application/json"]["schema"]
                ["$ref"],
            format!("#/components/schemas/{schema}")
        );
    }
    let model = &exported["components"]["schemas"]["AccountModelResponse"];
    let properties = model["properties"].as_object().expect("model properties");
    assert_eq!(properties.len(), 5);
    for property in [
        "name",
        "display_name",
        "max_context_tokens",
        "max_request_bytes",
        "pricing",
    ] {
        assert!(properties.contains_key(property));
    }
    assert!(
        exported["components"]["schemas"]
            .as_object()
            .expect("schemas")
            .contains_key("AccountModelListResponse")
    );
    let data_plane_model = &exported["components"]["schemas"]["AnthropicModelResponse"];
    let properties = data_plane_model["properties"]
        .as_object()
        .expect("data-plane model properties");
    assert_eq!(properties.len(), 5);
    for property in ["type", "id", "display_name", "created_at", "context_window"] {
        assert!(properties.contains_key(property));
    }

    let token_count = &exported["components"]["schemas"]["TokenCountInput"];
    assert_eq!(token_count["oneOf"][0]["type"], "integer");
    assert_eq!(token_count["oneOf"][0]["minimum"], 1);
    assert_eq!(token_count["oneOf"][1]["type"], "string");
    for (schema, field) in [
        ("CreateModelRequest", "max_context_tokens"),
        ("UpdateModelRequest", "max_context_tokens"),
        ("ProviderModelRequest", "max_context_tokens"),
        ("ProviderModelRequest", "max_output_tokens"),
    ] {
        assert_eq!(
            exported["components"]["schemas"][schema]["properties"][field]["$ref"],
            "#/components/schemas/TokenCountInput"
        );
    }
    assert_eq!(
        exported["components"]["schemas"]["ProviderModelResponse"]["properties"]["max_context_tokens"]
            ["type"],
        "integer"
    );

    let mut operation_ids = std::collections::BTreeSet::new();
    for path_item in exported["paths"].as_object().expect("paths").values() {
        for operation in path_item.as_object().expect("path item").values() {
            if let Some(operation_id) = operation.get("operationId").and_then(|id| id.as_str()) {
                assert!(
                    operation_ids.insert(operation_id),
                    "duplicate OpenAPI operationId: {operation_id}"
                );
            }
        }
    }
    assert!(!operation_ids.is_empty());
}
