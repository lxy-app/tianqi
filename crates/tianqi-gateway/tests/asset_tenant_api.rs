use axum::{
    Router,
    body::Body,
    http::{Request, StatusCode, header},
    response::Response,
};
use serde_json::{Value, json};
use tianqi_gateway::{router::build_router, test_support::authenticated_asset_state_with_tenants};
use tower::ServiceExt;
use uuid::Uuid;

const DEFAULT_TENANT_ID: Uuid = Uuid::from_u128(1);
const TENANT_A: Uuid = Uuid::from_u128(0xA001);
const TENANT_B: Uuid = Uuid::from_u128(0xB001);
const TENANT_DISABLED: Uuid = Uuid::from_u128(0xD001);
const GROUP_A: Uuid = Uuid::from_u128(0xA002);
const GROUP_B: Uuid = Uuid::from_u128(0xB002);

async fn call(app: Router, method: &str, uri: &str, token: &str, body: Option<Value>) -> Response {
    let mut request = Request::builder()
        .method(method)
        .uri(uri)
        .header(header::COOKIE, format!("tianqi_session={token}"))
        .header(header::ORIGIN, "http://127.0.0.1:8080");
    let body = match body {
        Some(value) => {
            request = request.header(header::CONTENT_TYPE, "application/json");
            Body::from(value.to_string())
        }
        None => Body::empty(),
    };
    app.oneshot(request.body(body).expect("valid request"))
        .await
        .expect("router should not fail")
}

async fn json_body(response: Response) -> Value {
    let bytes = axum::body::to_bytes(response.into_body(), 1024 * 1024)
        .await
        .expect("readable response body");
    serde_json::from_slice(&bytes).expect("valid JSON body")
}

fn pricing() -> Value {
    json!({
        "currency": "CNY",
        "input_micros_per_million_tokens": 2000000,
        "output_micros_per_million_tokens": 8000000,
        "cache_creation_input_micros_per_million_tokens": 0,
        "cache_read_input_micros_per_million_tokens": 0
    })
}

fn model_body(name: &str, tenant_id: Option<Uuid>) -> Value {
    let mut body = json!({
        "name": name,
        "max_context_tokens": 32000,
        "max_request_bytes": 1048576,
        "pricing": pricing()
    });
    if let Some(tenant_id) = tenant_id {
        body["tenant_id"] = json!(tenant_id);
    }
    body
}

fn provider_body(name: &str, tenant_id: Option<Uuid>) -> Value {
    let mut body = json!({
        "name": name,
        "protocol": "anthropic_messages",
        "base_url": "https://channel.example.com",
        "models": [{
            "upstream_model": "upstream-chat",
            "max_context_tokens": 32000,
            "max_output_tokens": 8000,
            "input_modalities": ["text"]
        }]
    });
    if let Some(tenant_id) = tenant_id {
        body["tenant_id"] = json!(tenant_id);
    }
    body
}

fn channel_body(
    name: &str,
    provider_id: &str,
    provider_model_id: &str,
    tenant_id: Option<Uuid>,
) -> Value {
    let mut body = json!({
        "name": name,
        "provider_id": provider_id,
        "models": [{
            "provider_model_id": provider_model_id,
            "upstream_model": "upstream-chat"
        }]
    });
    if let Some(tenant_id) = tenant_id {
        body["tenant_id"] = json!(tenant_id);
    }
    body
}

fn route_body(
    name: &str,
    model_id: &str,
    group_id: Option<Uuid>,
    priority: Option<u32>,
    channel_id: &str,
    channel_model_id: &str,
    tenant_id: Option<Uuid>,
) -> Value {
    let mut body = json!({
        "name": name,
        "model_id": model_id,
        "candidates": [{
            "channel_id": channel_id,
            "channel_model_id": channel_model_id,
            "weight": 1
        }]
    });
    if let Some(group_id) = group_id {
        body["group_id"] = json!(group_id);
    }
    if let Some(priority) = priority {
        body["priority"] = json!(priority);
    }
    if let Some(tenant_id) = tenant_id {
        body["tenant_id"] = json!(tenant_id);
    }
    body
}

async fn create_ok(app: &Router, token: &str, uri: &str, body: Value) -> Value {
    let response = call(app.clone(), "POST", uri, token, Some(body)).await;
    assert_eq!(response.status(), StatusCode::OK);
    json_body(response).await
}

fn id_of(value: &str) -> String {
    value.to_owned()
}

#[tokio::test]
async fn asset_list_and_create_tenant_selection_contract() {
    let (state, token) = authenticated_asset_state_with_tenants(
        &["platform_admin"],
        &[
            (TENANT_A, "tenant-a", true),
            (TENANT_DISABLED, "tenant-off", false),
        ],
        &[],
    )
    .await;
    let app = build_router(state);

    let default_model = create_ok(
        &app,
        &token,
        "/api/admin/v1/models",
        model_body("shared-model", None),
    )
    .await;
    assert_eq!(default_model["asset"]["tenant"], "default");
    let default_model_id = default_model["asset"]["id"]
        .as_str()
        .expect("id")
        .to_owned();

    let tenant_model = create_ok(
        &app,
        &token,
        "/api/admin/v1/models",
        model_body("shared-model", Some(TENANT_A)),
    )
    .await;
    assert_eq!(tenant_model["asset"]["tenant"], "tenant-a");
    let tenant_model_id = tenant_model["asset"]["id"].as_str().expect("id").to_owned();

    // Explicit default tenant UUID also targets default.
    let explicit_default = create_ok(
        &app,
        &token,
        "/api/admin/v1/models",
        model_body("explicit-default", Some(DEFAULT_TENANT_ID)),
    )
    .await;
    assert_eq!(explicit_default["asset"]["tenant"], "default");

    // Default list stays default-only and includes tenant slug on summary.
    let list =
        json_body(call(app.clone(), "GET", "/api/admin/v1/models", &token, None).await).await;
    assert_eq!(list["total"], 2);
    for item in list["items"].as_array().expect("items") {
        assert_eq!(item["tenant"], "default");
    }

    let tenant_list = json_body(
        call(
            app.clone(),
            "GET",
            &format!("/api/admin/v1/models?tenant_id={TENANT_A}"),
            &token,
            None,
        )
        .await,
    )
    .await;
    assert_eq!(tenant_list["total"], 1);
    assert_eq!(tenant_list["items"][0]["id"], tenant_model_id);
    assert_eq!(tenant_list["items"][0]["tenant"], "tenant-a");

    let default_by_id_list = json_body(
        call(
            app.clone(),
            "GET",
            &format!("/api/admin/v1/models?tenant_id={DEFAULT_TENANT_ID}"),
            &token,
            None,
        )
        .await,
    )
    .await;
    assert_eq!(default_by_id_list["total"], 2);
    assert!(
        default_by_id_list["items"]
            .as_array()
            .expect("items")
            .iter()
            .any(|item| item["id"] == id_of(&default_model_id))
    );

    // Detail and update by UUID remain platform-global and keep the asset tenant.
    let detail_response = call(
        app.clone(),
        "GET",
        &format!("/api/admin/v1/models/{tenant_model_id}"),
        &token,
        None,
    )
    .await;
    assert_eq!(detail_response.status(), StatusCode::OK);
    assert_eq!(json_body(detail_response).await["tenant"], "tenant-a");

    let update_response = call(
        app.clone(),
        "PUT",
        &format!("/api/admin/v1/models/{tenant_model_id}"),
        &token,
        Some(json!({
            "name": "renamed-in-a",
            "max_context_tokens": 64000,
            "max_request_bytes": 1048576,
            "pricing": pricing()
        })),
    )
    .await;
    assert_eq!(update_response.status(), StatusCode::OK);
    let updated = json_body(update_response).await;
    assert_eq!(updated["asset"]["tenant"], "tenant-a");
    assert_eq!(updated["asset"]["name"], "renamed-in-a");

    // Tenant is immutable on update requests.
    let update_tenant = call(
        app.clone(),
        "PUT",
        &format!("/api/admin/v1/models/{tenant_model_id}"),
        &token,
        Some(json!({
            "name": "renamed-in-a",
            "tenant_id": DEFAULT_TENANT_ID,
            "max_context_tokens": 64000,
            "max_request_bytes": 1048576,
            "pricing": pricing()
        })),
    )
    .await;
    assert_eq!(update_tenant.status(), StatusCode::BAD_REQUEST);

    // Unknown or disabled tenant_id on create fails closed with 404.
    for tenant_id in [Uuid::new_v4(), TENANT_DISABLED] {
        let response = call(
            app.clone(),
            "POST",
            "/api/admin/v1/models",
            &token,
            Some(model_body("unavailable-tenant", Some(tenant_id))),
        )
        .await;
        assert_eq!(response.status(), StatusCode::NOT_FOUND);
        assert_eq!(
            json_body(response).await["error"]["code"],
            "asset_not_found"
        );
    }

    // Malformed tenant_id fails protocol validation.
    let bad_body = call(
        app.clone(),
        "POST",
        "/api/admin/v1/models",
        &token,
        Some(json!({
            "name": "bad-tenant",
            "tenant_id": "not-a-uuid",
            "max_context_tokens": 32000,
            "max_request_bytes": 1048576,
            "pricing": pricing()
        })),
    )
    .await;
    assert_eq!(bad_body.status(), StatusCode::BAD_REQUEST);

    let bad_query = call(
        app.clone(),
        "GET",
        "/api/admin/v1/models?tenant_id=not-a-uuid",
        &token,
        None,
    )
    .await;
    assert_eq!(bad_query.status(), StatusCode::BAD_REQUEST);

    // Global management roles keep platform-wide read/write rules for tenant_id.
    for role in ["viewer", "auditor"] {
        let (role_state, role_token) =
            authenticated_asset_state_with_tenants(&[role], &[(TENANT_A, "tenant-a", true)], &[])
                .await;
        let role_app = build_router(role_state);
        let list_response = call(
            role_app.clone(),
            "GET",
            &format!("/api/admin/v1/models?tenant_id={TENANT_A}"),
            &role_token,
            None,
        )
        .await;
        assert_eq!(list_response.status(), StatusCode::OK);

        let create_response = call(
            role_app,
            "POST",
            "/api/admin/v1/models",
            &role_token,
            Some(model_body("forbidden-model", Some(TENANT_A))),
        )
        .await;
        assert_eq!(create_response.status(), StatusCode::FORBIDDEN);
    }
}

#[tokio::test]
async fn non_default_full_asset_graph_and_cross_tenant_references_over_http() {
    let (state, token) = authenticated_asset_state_with_tenants(
        &["platform_admin"],
        &[(TENANT_A, "tenant-a", true), (TENANT_B, "tenant-b", true)],
        &[
            (GROUP_A, TENANT_A, "group-a"),
            (GROUP_B, TENANT_B, "group-b"),
        ],
    )
    .await;
    let app = build_router(state);

    let model_a = create_ok(
        &app,
        &token,
        "/api/admin/v1/models",
        model_body("chat-model", Some(TENANT_A)),
    )
    .await;
    let model_a_id = model_a["asset"]["id"].as_str().expect("id").to_owned();

    let provider_a = create_ok(
        &app,
        &token,
        "/api/admin/v1/providers",
        provider_body("shared-provider", Some(TENANT_A)),
    )
    .await;
    assert_eq!(provider_a["asset"]["tenant"], "tenant-a");
    let provider_a_id = provider_a["asset"]["id"].as_str().expect("id").to_owned();
    let pm_a = provider_a["asset"]["definition"]["models"][0]["provider_model_id"]
        .as_str()
        .expect("provider model id")
        .to_owned();

    let channel_a = create_ok(
        &app,
        &token,
        "/api/admin/v1/channels",
        channel_body("shared-channel", &provider_a_id, &pm_a, Some(TENANT_A)),
    )
    .await;
    assert_eq!(channel_a["asset"]["tenant"], "tenant-a");
    let channel_a_id = channel_a["asset"]["id"].as_str().expect("id").to_owned();
    let cm_a = channel_a["asset"]["definition"]["models"][0]["channel_model_id"]
        .as_str()
        .expect("channel model id")
        .to_owned();

    // Tenant B may reuse the exact same asset names.
    let model_b = create_ok(
        &app,
        &token,
        "/api/admin/v1/models",
        model_body("chat-model", Some(TENANT_B)),
    )
    .await;
    let model_b_id = model_b["asset"]["id"].as_str().expect("id").to_owned();
    assert_ne!(model_a_id, model_b_id);

    let provider_b = create_ok(
        &app,
        &token,
        "/api/admin/v1/providers",
        provider_body("shared-provider", Some(TENANT_B)),
    )
    .await;
    assert_eq!(provider_b["asset"]["tenant"], "tenant-b");
    let provider_b_id = provider_b["asset"]["id"].as_str().expect("id").to_owned();
    let pm_b = provider_b["asset"]["definition"]["models"][0]["provider_model_id"]
        .as_str()
        .expect("provider model id")
        .to_owned();

    let channel_b = create_ok(
        &app,
        &token,
        "/api/admin/v1/channels",
        channel_body("shared-channel", &provider_b_id, &pm_b, Some(TENANT_B)),
    )
    .await;
    assert_eq!(channel_b["asset"]["tenant"], "tenant-b");
    let channel_b_id = channel_b["asset"]["id"].as_str().expect("id").to_owned();
    let cm_b = channel_b["asset"]["definition"]["models"][0]["channel_model_id"]
        .as_str()
        .expect("channel model id")
        .to_owned();

    // Cross-tenant Channel -> Provider is rejected.
    let cross_provider = call(
        app.clone(),
        "POST",
        "/api/admin/v1/channels",
        &token,
        Some(channel_body(
            "cross-provider-channel",
            &provider_b_id,
            &pm_b,
            Some(TENANT_A),
        )),
    )
    .await;
    assert_eq!(cross_provider.status(), StatusCode::CONFLICT);
    assert_eq!(
        json_body(cross_provider).await["error"]["code"],
        "asset_conflict"
    );

    // Cross-tenant update switching channel A to provider B is rejected.
    let switch_provider = call(
        app.clone(),
        "PUT",
        &format!("/api/admin/v1/channels/{channel_a_id}"),
        &token,
        Some(json!({
            "provider_id": provider_b_id,
            "models": [{
                "provider_model_id": pm_b,
                "upstream_model": "upstream-chat"
            }]
        })),
    )
    .await;
    assert_eq!(switch_provider.status(), StatusCode::CONFLICT);

    // Cross-tenant Route -> Channel (backed by provider B) is rejected.
    let cross_channel_route = call(
        app.clone(),
        "POST",
        "/api/admin/v1/routes",
        &token,
        Some(route_body(
            "cross-channel-route",
            &model_a_id,
            None,
            None,
            &channel_b_id,
            &cm_b,
            Some(TENANT_A),
        )),
    )
    .await;
    assert_eq!(cross_channel_route.status(), StatusCode::CONFLICT);
    assert_eq!(
        json_body(cross_channel_route).await["error"]["code"],
        "asset_conflict"
    );

    // Cross-tenant Route -> Model is rejected.
    let cross_model_route = call(
        app.clone(),
        "POST",
        "/api/admin/v1/routes",
        &token,
        Some(route_body(
            "cross-model-route",
            &model_b_id,
            None,
            None,
            &channel_a_id,
            &cm_a,
            Some(TENANT_A),
        )),
    )
    .await;
    assert_eq!(cross_model_route.status(), StatusCode::CONFLICT);

    // Cross-tenant Route -> Group is rejected.
    let cross_group_route = call(
        app.clone(),
        "POST",
        "/api/admin/v1/routes",
        &token,
        Some(route_body(
            "cross-group-route",
            &model_a_id,
            Some(GROUP_B),
            Some(10),
            &channel_a_id,
            &cm_a,
            Some(TENANT_A),
        )),
    )
    .await;
    assert_eq!(cross_group_route.status(), StatusCode::BAD_REQUEST);
    assert_eq!(
        json_body(cross_group_route).await["error"]["code"],
        "invalid_asset"
    );

    // Same-tenant group route in non-default tenant succeeds and keeps its tenant.
    let valid_route = create_ok(
        &app,
        &token,
        "/api/admin/v1/routes",
        route_body(
            "tenant-a-group-route",
            &model_a_id,
            Some(GROUP_A),
            Some(10),
            &channel_a_id,
            &cm_a,
            Some(TENANT_A),
        ),
    )
    .await;
    assert_eq!(valid_route["asset"]["tenant"], "tenant-a");
    let route_id = valid_route["asset"]["id"].as_str().expect("id").to_owned();

    let route_detail = json_body(
        call(
            app.clone(),
            "GET",
            &format!("/api/admin/v1/routes/{route_id}"),
            &token,
            None,
        )
        .await,
    )
    .await;
    assert_eq!(route_detail["tenant"], "tenant-a");
    assert_eq!(route_detail["route_group_name"], "group-a");

    let tenant_routes = json_body(
        call(
            app.clone(),
            "GET",
            &format!("/api/admin/v1/routes?tenant_id={TENANT_A}"),
            &token,
            None,
        )
        .await,
    )
    .await;
    assert_eq!(tenant_routes["total"], 1);
    assert_eq!(tenant_routes["items"][0]["tenant"], "tenant-a");

    let default_routes =
        json_body(call(app, "GET", "/api/admin/v1/routes", &token, None).await).await;
    assert_eq!(default_routes["total"], 0);
}
