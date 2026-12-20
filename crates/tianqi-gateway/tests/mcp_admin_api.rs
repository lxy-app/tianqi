use axum::{
    Router,
    body::Body,
    http::{Request, StatusCode, header},
    response::Response,
};
use serde_json::{Value, json};
use tianqi_gateway::{router::build_router, test_support::authenticated_mcp_admin_state};
use tower::ServiceExt;

async fn call(
    app: &Router,
    method: &str,
    uri: &str,
    token: Option<&str>,
    body: Option<Value>,
    include_origin: bool,
) -> Response {
    let mut request = Request::builder().method(method).uri(uri);
    if let Some(token) = token {
        request = request.header(header::COOKIE, format!("tianqi_session={token}"));
    }
    if include_origin {
        request = request.header(header::ORIGIN, "http://127.0.0.1:8080");
    }
    let body = if let Some(body) = body {
        request = request.header(header::CONTENT_TYPE, "application/json");
        Body::from(body.to_string())
    } else {
        Body::empty()
    };
    app.clone()
        .oneshot(request.body(body).expect("valid request"))
        .await
        .expect("router should not fail")
}

async fn json_body(response: Response) -> Value {
    let body = axum::body::to_bytes(response.into_body(), 1024 * 1024)
        .await
        .expect("response body");
    serde_json::from_slice(&body).expect("JSON response")
}

#[tokio::test]
async fn mcp_admin_read_and_write_roles_are_enforced() {
    let (state, viewer) = authenticated_mcp_admin_state(&["viewer"]).await;
    let app = build_router(state);

    let list = call(
        &app,
        "GET",
        "/api/admin/v1/mcp/rest-apis",
        Some(&viewer),
        None,
        false,
    )
    .await;
    assert_eq!(list.status(), StatusCode::OK);
    let body = json_body(list).await;
    assert_eq!(body["items"][0]["name"], "erp");

    let create = call(
        &app,
        "POST",
        "/api/admin/v1/mcp/rest-apis",
        Some(&viewer),
        Some(json!({"name": "crm", "base_url": "https://crm.example.test"})),
        true,
    )
    .await;
    assert_eq!(create.status(), StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn mcp_admin_can_enable_a_disabled_rest_api() {
    let (state, admin) = authenticated_mcp_admin_state(&["platform_admin"]).await;
    let app = build_router(state);

    let response = call(
        &app,
        "POST",
        "/api/admin/v1/mcp/rest-apis/00000000-0000-0000-0000-000000000301/enable",
        Some(&admin),
        None,
        true,
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let body = json_body(response).await;
    assert_eq!(body["disabled"], false);
}

#[tokio::test]
async fn mcp_admin_create_validates_the_registered_target() {
    let (state, admin) = authenticated_mcp_admin_state(&["platform_admin"]).await;
    let app = build_router(state);

    let invalid = call(
        &app,
        "POST",
        "/api/admin/v1/mcp/rest-apis",
        Some(&admin),
        Some(json!({"name": "crm", "base_url": "http://crm.example.test"})),
        true,
    )
    .await;
    assert_eq!(invalid.status(), StatusCode::BAD_REQUEST);

    let created = call(
        &app,
        "POST",
        "/api/admin/v1/mcp/rest-apis",
        Some(&admin),
        Some(json!({"name": "crm", "base_url": "http://127.0.0.1:18081"})),
        true,
    )
    .await;
    assert_eq!(created.status(), StatusCode::OK);
    let body = json_body(created).await;
    assert_eq!(body["name"], "crm");
    assert_eq!(body["base_url"], "http://127.0.0.1:18081/");
}

#[tokio::test]
async fn mcp_admin_create_operation_validates_the_fixed_mapping() {
    let (state, admin) = authenticated_mcp_admin_state(&["platform_admin"]).await;
    let app = build_router(state);

    let invalid = call(
        &app,
        "POST",
        "/api/admin/v1/mcp/rest-apis/00000000-0000-0000-0000-000000000301/operations",
        Some(&admin),
        Some(json!({
            "name": "invoice.get",
            "method": "GET",
            "path_template": "/invoices/{id}/",
            "query_parameters": []
        })),
        true,
    )
    .await;
    assert_eq!(invalid.status(), StatusCode::BAD_REQUEST);

    let created = call(
        &app,
        "POST",
        "/api/admin/v1/mcp/rest-apis/00000000-0000-0000-0000-000000000301/operations",
        Some(&admin),
        Some(json!({
            "name": "invoice.get",
            "method": "GET",
            "path_template": "/invoices/{id}",
            "query_parameters": ["status"]
        })),
        true,
    )
    .await;
    assert_eq!(created.status(), StatusCode::OK);
    let body = json_body(created).await;
    assert_eq!(body["path_template"], "/invoices/{id}");
    assert_eq!(body["query_parameters"], json!(["status"]));
}

#[tokio::test]
async fn mcp_admin_rejects_write_tools_and_invalid_policy_rules_before_storage() {
    let (state, admin) = authenticated_mcp_admin_state(&["platform_admin"]).await;
    let app = build_router(state);

    let write_tool = call(
        &app,
        "POST",
        "/api/admin/v1/mcp/tools/00000000-0000-0000-0000-000000000401/versions",
        Some(&admin),
        Some(json!({
            "input_schema": {
                "type": "object",
                "properties": {},
                "additionalProperties": false
            },
            "effect": "write",
            "risk_level": "high",
            "rest_operation_id": "00000000-0000-0000-0000-000000000501",
            "timeout_seconds": 10
        })),
        true,
    )
    .await;
    assert_eq!(write_tool.status(), StatusCode::BAD_REQUEST);
    let body = json_body(write_tool).await;
    assert_eq!(body["error"]["code"], "unsupported_mcp_operation");

    let duplicate_rule = json!({
        "rules": [
            {
                "group_id": "00000000-0000-0000-0000-000000000601",
                "service_id": "00000000-0000-0000-0000-000000000301",
                "action": "service.use",
                "effect": "allow"
            },
            {
                "group_id": "00000000-0000-0000-0000-000000000601",
                "service_id": "00000000-0000-0000-0000-000000000301",
                "action": "service.use",
                "effect": "deny"
            }
        ]
    });
    let invalid_policy = call(
        &app,
        "PUT",
        "/api/admin/v1/mcp/policies/current",
        Some(&admin),
        Some(duplicate_rule),
        true,
    )
    .await;
    assert_eq!(invalid_policy.status(), StatusCode::BAD_REQUEST);
    let body = json_body(invalid_policy).await;
    assert_eq!(body["error"]["code"], "invalid_mcp_policy");

    let saved = call(
        &app,
        "PUT",
        "/api/admin/v1/mcp/policies/current",
        Some(&admin),
        Some(json!({
            "rules": [{
                "group_id": "00000000-0000-0000-0000-000000000601",
                "service_id": "00000000-0000-0000-0000-000000000301",
                "action": "service.use",
                "effect": "allow"
            }]
        })),
        true,
    )
    .await;
    assert_eq!(saved.status(), StatusCode::OK);
    let body = json_body(saved).await;
    assert_eq!(body["release"]["version"], 7);
    assert_eq!(body["release"]["rules"][0]["action"], "service.use");
}
