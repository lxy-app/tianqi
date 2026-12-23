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

#[tokio::test]
async fn mcp_admin_lists_and_creates_are_scoped_by_optional_tenant_id() {
    let (state, admin) = authenticated_mcp_admin_state(&["platform_admin"]).await;
    let app = build_router(state);
    let tenant_a = "00000000-0000-0000-0000-0000000000a1";
    let tenant_b = "00000000-0000-0000-0000-0000000000b2";

    let default_api = call(
        &app,
        "POST",
        "/api/admin/v1/mcp/rest-apis",
        Some(&admin),
        Some(json!({"name": "shared", "base_url": "http://127.0.0.1:18081"})),
        true,
    )
    .await;
    assert_eq!(default_api.status(), StatusCode::OK);

    for tenant_id in [tenant_a, tenant_b] {
        let response = call(
            &app,
            "POST",
            "/api/admin/v1/mcp/rest-apis",
            Some(&admin),
            Some(json!({
                "name": "shared",
                "base_url": "http://127.0.0.1:18082",
                "tenant_id": tenant_id
            })),
            true,
        )
        .await;
        assert_eq!(response.status(), StatusCode::OK);

        let tool = call(
            &app,
            "POST",
            "/api/admin/v1/mcp/tools",
            Some(&admin),
            Some(json!({"name": format!("tool-{tenant_id}"), "tenant_id": tenant_id})),
            true,
        )
        .await;
        assert_eq!(tool.status(), StatusCode::OK);

        let service = call(
            &app,
            "POST",
            "/api/admin/v1/mcp/services",
            Some(&admin),
            Some(json!({"name": format!("svc-{tenant_id}"), "tenant_id": tenant_id})),
            true,
        )
        .await;
        assert_eq!(service.status(), StatusCode::OK);
    }

    let default_list = call(
        &app,
        "GET",
        "/api/admin/v1/mcp/rest-apis",
        Some(&admin),
        None,
        false,
    )
    .await;
    let body = json_body(default_list).await;
    assert_eq!(body["items"].as_array().expect("items").len(), 2);

    let tenant_a_list = call(
        &app,
        "GET",
        &format!("/api/admin/v1/mcp/rest-apis?tenant_id={tenant_a}"),
        Some(&admin),
        None,
        false,
    )
    .await;
    let body = json_body(tenant_a_list).await;
    assert_eq!(body["items"].as_array().expect("items").len(), 1);
    assert_eq!(body["items"][0]["base_url"], "http://127.0.0.1:18082/");

    let tools_a = call(
        &app,
        "GET",
        &format!("/api/admin/v1/mcp/tools?tenant_id={tenant_a}"),
        Some(&admin),
        None,
        false,
    )
    .await;
    let body = json_body(tools_a).await;
    assert_eq!(body["items"].as_array().expect("items").len(), 1);
    assert_eq!(body["items"][0]["name"], format!("tool-{tenant_a}"));

    let tools_default = call(
        &app,
        "GET",
        "/api/admin/v1/mcp/tools",
        Some(&admin),
        None,
        false,
    )
    .await;
    let body = json_body(tools_default).await;
    assert!(body["items"].as_array().expect("items").is_empty());

    let services_b = call(
        &app,
        "GET",
        &format!("/api/admin/v1/mcp/services?tenant_id={tenant_b}"),
        Some(&admin),
        None,
        false,
    )
    .await;
    let body = json_body(services_b).await;
    assert_eq!(body["items"].as_array().expect("items").len(), 1);
    assert_eq!(body["items"][0]["name"], format!("svc-{tenant_b}"));

    let invalid_query = call(
        &app,
        "GET",
        "/api/admin/v1/mcp/rest-apis?tenant_id=not-a-uuid",
        Some(&admin),
        None,
        false,
    )
    .await;
    assert_eq!(invalid_query.status(), StatusCode::BAD_REQUEST);

    let invalid_policy_query = call(
        &app,
        "GET",
        "/api/admin/v1/mcp/policies/current?tenant_id=not-a-uuid",
        Some(&admin),
        None,
        false,
    )
    .await;
    assert_eq!(invalid_policy_query.status(), StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn mcp_admin_policy_publish_and_current_are_independent_per_tenant_query() {
    let (state, admin) = authenticated_mcp_admin_state(&["platform_admin"]).await;
    let app = build_router(state);
    let tenant_a = "00000000-0000-0000-0000-0000000000a1";
    let rule_a = json!({
        "rules": [{
            "group_id": "00000000-0000-0000-0000-000000000601",
            "service_id": "00000000-0000-0000-0000-000000000301",
            "action": "service.use",
            "effect": "allow"
        }]
    });

    let publish_a = call(
        &app,
        "PUT",
        &format!("/api/admin/v1/mcp/policies/current?tenant_id={tenant_a}"),
        Some(&admin),
        Some(rule_a),
        true,
    )
    .await;
    assert_eq!(publish_a.status(), StatusCode::OK);

    let current_a = call(
        &app,
        "GET",
        &format!("/api/admin/v1/mcp/policies/current?tenant_id={tenant_a}"),
        Some(&admin),
        None,
        false,
    )
    .await;
    assert_eq!(current_a.status(), StatusCode::OK);
    let body = json_body(current_a).await;
    assert_eq!(body["release"]["version"], 7);
    assert_eq!(body["release"]["rules"].as_array().expect("rules").len(), 1);

    // default (missing query) must not inherit tenant A's policy
    let current_default = call(
        &app,
        "GET",
        "/api/admin/v1/mcp/policies/current",
        Some(&admin),
        None,
        false,
    )
    .await;
    assert_eq!(current_default.status(), StatusCode::OK);
    let body = json_body(current_default).await;
    assert!(body["release"].is_null());

    // publishing default policy must not overwrite tenant A
    let publish_default = call(
        &app,
        "PUT",
        "/api/admin/v1/mcp/policies/current",
        Some(&admin),
        Some(json!({
            "rules": [{
                "group_id": "00000000-0000-0000-0000-000000000602",
                "service_id": "00000000-0000-0000-0000-000000000302",
                "action": "service.use",
                "effect": "deny"
            }]
        })),
        true,
    )
    .await;
    assert_eq!(publish_default.status(), StatusCode::OK);
    let body = json_body(publish_default).await;
    assert_eq!(body["release"]["version"], 7);

    let current_a_again = call(
        &app,
        "GET",
        &format!("/api/admin/v1/mcp/policies/current?tenant_id={tenant_a}"),
        Some(&admin),
        None,
        false,
    )
    .await;
    let body = json_body(current_a_again).await;
    assert_eq!(body["release"]["version"], 7);
    assert_eq!(body["release"]["rules"][0]["effect"], "allow");
}
