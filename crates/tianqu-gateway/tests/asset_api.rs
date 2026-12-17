use axum::{
    Router,
    body::Body,
    http::{Request, StatusCode, header},
    response::Response,
};
use serde_json::{Value, json};
use tianqu_gateway::{
    router::build_router,
    test_support::{authenticated_asset_state, refresh_asset_snapshot, snapshot_provider},
};
use tower::ServiceExt;

async fn call(
    app: Router,
    method: &str,
    uri: &str,
    token: Option<&str>,
    body: Option<Value>,
    include_origin: bool,
) -> Response {
    let mut request = Request::builder().method(method).uri(uri);
    if let Some(token) = token {
        request = request.header(header::COOKIE, format!("tianqu_session={token}"));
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
    app.oneshot(request.body(body).expect("valid request"))
        .await
        .expect("router should not fail")
}

async fn json_body(response: Response) -> Value {
    let body = axum::body::to_bytes(response.into_body(), 1024 * 1024)
        .await
        .expect("readable response");
    serde_json::from_slice(&body).expect("JSON response")
}

async fn mutate(app: Router, uri: &str, token: &str, body: Value) -> Response {
    call(app, "POST", uri, Some(token), Some(body), true).await
}

async fn create_model(app: &Router, token: &str, name: &str, max_context_tokens: u32) -> Value {
    let response = mutate(
        app.clone(),
        "/api/admin/v1/models",
        token,
        json!({
            "name": name,
            "capabilities": ["text_chat"],
            "max_context_tokens": max_context_tokens,
            "max_request_bytes": 1048576
        }),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    json_body(response).await
}

async fn create_provider(app: &Router, token: &str, name: &str) -> Value {
    let response = mutate(
        app.clone(),
        "/api/admin/v1/providers",
        token,
        json!({
            "name": name,
            "display_name": "Primary Provider",
            "protocol": "anthropic_messages",
            "base_url": "https://provider.example.com",
            "api_key": "sk-test-primary",
            "models": [{
                "upstream_model": "upstream-chat",
                "display_name": "Upstream Chat",
                "max_context_tokens": 32000,
                "max_output_tokens": 8000,
                "input_modalities": ["text"],
                "reasoning": {
                    "levels": [
                        {"level": "off", "api_value": null},
                        {"level": "low", "api_value": "low"}
                    ]
                }
            }]
        }),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    json_body(response).await
}

fn provider_request(provider: &Value, display_name: &str) -> Value {
    json!({
        "protocol": provider["asset"]["definition"]["protocol"],
        "base_url": provider["asset"]["definition"]["base_url"],
        "display_name": display_name,
        "models": request_models(provider)
    })
}

fn second_provider_model_request(provider: &Value) -> Vec<Value> {
    let mut models = request_models(provider);
    models[0]["display_name"] = json!("Renamed upstream");
    models
}

fn request_models(provider: &Value) -> Vec<Value> {
    provider["asset"]["definition"]["models"]
        .as_array()
        .expect("provider models")
        .iter()
        .map(|model| {
            let mut model = model.clone();
            model
                .as_object_mut()
                .expect("provider model object")
                .remove("position");
            model
        })
        .collect()
}

#[tokio::test]
async fn asset_reads_and_writes_keep_existing_auth_and_csrf_boundaries() {
    let (state, token) = authenticated_asset_state(&["viewer"]).await;
    let app = build_router(state);
    let response = call(
        app.clone(),
        "GET",
        "/api/admin/v1/models",
        None,
        None,
        false,
    )
    .await;
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);

    let response = call(
        app.clone(),
        "GET",
        "/api/admin/v1/models",
        Some(&token),
        None,
        false,
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(json_body(response).await["total"], 0);

    let create = json!({
        "name": "chat-default",
        "capabilities": ["text_chat"],
        "max_context_tokens": 32000,
        "max_request_bytes": 1048576
    });
    let response = mutate(app.clone(), "/api/admin/v1/models", &token, create.clone()).await;
    assert_eq!(response.status(), StatusCode::FORBIDDEN);
    assert_eq!(json_body(response).await["error"]["code"], "forbidden");

    let (state, token) = authenticated_asset_state(&["platform_admin"]).await;
    let response = call(
        build_router(state),
        "POST",
        "/api/admin/v1/models",
        Some(&token),
        Some(create),
        false,
    )
    .await;
    assert_eq!(response.status(), StatusCode::FORBIDDEN);
    assert_eq!(json_body(response).await["error"]["code"], "csrf_rejected");
}

#[tokio::test]
async fn provider_model_discovery_is_admin_only_and_read_only() {
    let (viewer_state, viewer_token) = authenticated_asset_state(&["viewer"]).await;
    let response = call(
        build_router(viewer_state),
        "POST",
        &format!(
            "/api/admin/v1/providers/{}/model-discovery",
            uuid::Uuid::new_v4()
        ),
        Some(&viewer_token),
        None,
        true,
    )
    .await;
    assert_eq!(response.status(), StatusCode::FORBIDDEN);

    let (state, token) = authenticated_asset_state(&["platform_admin"]).await;
    let app = build_router(state);
    let provider = mutate(
        app.clone(),
        "/api/admin/v1/providers",
        &token,
        json!({
            "name": "primary",
            "protocol": "openai_compatible",
            "base_url": "https://provider.example.com",
            "api_key": "sk-test-primary",
            "models": []
        }),
    )
    .await;
    assert_eq!(provider.status(), StatusCode::OK);
    let provider = json_body(provider).await;
    let provider_id = provider["asset"]["id"].as_str().expect("provider ID");
    let discovery_path = format!("/api/admin/v1/providers/{provider_id}/model-discovery");

    let response = call(
        app.clone(),
        "POST",
        &discovery_path,
        Some(&token),
        Some(json!({
            "base_url": "https://attacker.example.com",
            "api_key": "must-not-be-accepted"
        })),
        true,
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(
        response
            .headers()
            .get(header::CACHE_CONTROL)
            .expect("no-store"),
        "no-store"
    );
    let discovered = json_body(response).await;
    assert_eq!(discovered["provider_id"], provider_id);
    assert_eq!(discovered["protocol"], "openai_compatible");
    assert_eq!(discovered["items"][0]["upstream_model"], "deepseek-flash");
    assert_eq!(discovered["items"][0]["display_name"], "DeepSeek Flash");
    assert_eq!(discovered["items"][0]["max_context_tokens"], 64000);
    assert_eq!(discovered["truncated"], false);
    assert!(discovered.get("credential").is_none());
    assert!(discovered.get("api_key").is_none());
    assert!(discovered.get("connection_version").is_none());

    let response = call(
        app,
        "GET",
        &format!("/api/admin/v1/providers/{provider_id}"),
        Some(&token),
        None,
        false,
    )
    .await;
    let unchanged = json_body(response).await;
    assert_eq!(
        unchanged["definition"]["base_url"],
        "https://provider.example.com/"
    );
    assert_eq!(
        unchanged["definition"]["models"]
            .as_array()
            .expect("models")
            .len(),
        0
    );
    assert_eq!(unchanged["credential"]["configured"], true);
    assert!(unchanged.get("versions").is_none());
}

#[tokio::test]
async fn provider_api_keys_are_write_only_origin_bound_and_rotatable() {
    let (state, token) = authenticated_asset_state(&["platform_admin"]).await;
    let app = build_router(state);
    let response = mutate(
        app.clone(),
        "/api/admin/v1/providers",
        &token,
        json!({
            "name": "credential-provider",
            "protocol": "openai_compatible",
            "base_url": "https://provider.example.com/v1",
            "api_key": "sk-secret-value",
            "models": []
        }),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let body = json_body(response).await;
    assert!(!body.to_string().contains("sk-secret-value"));
    let provider_id = body["asset"]["id"].as_str().expect("provider ID");

    let response = call(
        app.clone(),
        "GET",
        &format!("/api/admin/v1/providers/{provider_id}"),
        Some(&token),
        None,
        false,
    )
    .await;
    let detail = json_body(response).await;
    assert!(!detail.to_string().contains("sk-secret-value"));
    assert_eq!(detail["credential"]["configured"], true);
    assert_eq!(
        detail["credential"]["origin"],
        "https://provider.example.com"
    );

    let response = call(
        app.clone(),
        "PUT",
        &format!("/api/admin/v1/providers/{provider_id}"),
        Some(&token),
        Some(json!({
            "protocol": "openai_compatible",
            "base_url": "https://provider.example.com/v1",
            "display_name": "Rotate Without Re-entering",
            "models": []
        })),
        true,
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let body = json_body(response).await;
    assert!(!body.to_string().contains("sk-secret-value"));

    let response = call(
        app.clone(),
        "PUT",
        &format!("/api/admin/v1/providers/{provider_id}"),
        Some(&token),
        Some(json!({
            "protocol": "openai_compatible",
            "base_url": "https://other.example.com/v1",
            "display_name": "Origin Changed",
            "models": []
        })),
        true,
    )
    .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert_eq!(
        json_body(response).await["error"]["code"],
        "provider_credential_required"
    );

    let response = call(
        app.clone(),
        "PUT",
        &format!("/api/admin/v1/providers/{provider_id}"),
        Some(&token),
        Some(json!({
            "protocol": "openai_compatible",
            "base_url": "https://other.example.com/v1",
            "display_name": "Origin Changed",
            "api_key": "sk-rotated-value",
            "models": []
        })),
        true,
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let body = json_body(response).await;
    assert!(!body.to_string().contains("sk-rotated-value"));

    let response = call(
        app,
        "GET",
        &format!("/api/admin/v1/providers/{provider_id}"),
        Some(&token),
        None,
        false,
    )
    .await;
    let detail = json_body(response).await;
    assert!(!detail.to_string().contains("sk-rotated-value"));
    assert_eq!(detail["credential"]["configured"], true);
    assert_eq!(detail["credential"]["origin"], "https://other.example.com");
}

#[tokio::test]
async fn created_assets_reach_the_local_snapshot_and_updates_apply_directly() {
    let (state, token) = authenticated_asset_state(&["platform_admin"]).await;
    let app = build_router(state.clone());

    let model = create_model(&app, &token, "chat-default", 32000).await;
    let model_id = model["asset"]["id"].as_str().expect("model ID").to_owned();
    assert_eq!(model["changed"], true);
    assert_eq!(model["asset"]["definition"]["max_context_tokens"], 32000);
    assert!(model.get("release_version").is_none());
    assert!(model["asset"].get("versions").is_none());

    let provider = create_provider(&app, &token, "primary").await;
    let provider_id = provider["asset"]["id"]
        .as_str()
        .expect("provider ID")
        .to_owned();
    let provider_model_id = provider["asset"]["definition"]["models"][0]["provider_model_id"]
        .as_str()
        .expect("provider model ID")
        .to_owned();
    assert_eq!(provider["changed"], true);
    assert_eq!(
        provider["asset"]["definition"]["display_name"],
        "Primary Provider"
    );
    assert!(provider["asset"]["definition"].get("credential").is_none());
    assert!(
        provider["asset"]["definition"]["models"][0]
            .get("credential")
            .is_none()
    );

    let response = mutate(
        app.clone(),
        "/api/admin/v1/routes",
        &token,
        json!({
            "name": "chat-route",
            "model_id": model_id,
            "candidates": [{
                "provider_id": provider_id,
                "provider_model_id": provider_model_id,
                "weight": 2
            }]
        }),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let route = json_body(response).await;
    let route_id = route["asset"]["id"].as_str().expect("route ID").to_owned();
    assert_eq!(route["changed"], true);

    refresh_asset_snapshot(&state).await;
    let (selected, revision) = snapshot_provider(&state, "chat-default").expect("active route");
    assert_eq!(selected.to_string(), provider_id);
    assert_eq!(revision, 3);
    let response = call(
        app.clone(),
        "GET",
        "/api/admin/v1/asset-snapshot",
        Some(&token),
        None,
        false,
    )
    .await;
    let snapshot = json_body(response).await;
    assert_eq!(snapshot["health"], "ready");
    assert_eq!(snapshot["revision"], 3);

    let response = call(
        app.clone(),
        "PUT",
        &format!("/api/admin/v1/models/{model_id}"),
        Some(&token),
        Some(json!({
            "capabilities": ["text_chat"],
            "max_context_tokens": 64000,
            "max_request_bytes": 1048576
        })),
        true,
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let updated = json_body(response).await;
    assert_eq!(updated["changed"], true);
    assert_eq!(updated["asset"]["definition"]["max_context_tokens"], 64000);

    let response = call(
        app.clone(),
        "PUT",
        &format!("/api/admin/v1/providers/{provider_id}"),
        Some(&token),
        Some(json!({
            "protocol": "anthropic_messages",
            "base_url": "https://provider.example.com",
            "display_name": "Primary Provider Updated",
            "models": second_provider_model_request(&provider)
        })),
        true,
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let updated = json_body(response).await;
    assert_eq!(updated["changed"], true);
    assert_eq!(
        updated["asset"]["definition"]["display_name"],
        "Primary Provider Updated"
    );
    assert_eq!(
        updated["asset"]["definition"]["models"][0]["provider_model_id"],
        provider_model_id
    );

    let response = call(
        app.clone(),
        "PUT",
        &format!("/api/admin/v1/routes/{route_id}"),
        Some(&token),
        Some(json!({
            "model_id": model_id,
            "candidates": [{
                "provider_id": provider_id,
                "provider_model_id": provider_model_id,
                "weight": 3
            }]
        })),
        true,
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let updated = json_body(response).await;
    assert_eq!(updated["changed"], true);
    assert_eq!(updated["asset"]["definition"]["candidates"][0]["weight"], 3);

    refresh_asset_snapshot(&state).await;
    let (selected, revision) = snapshot_provider(&state, "chat-default").expect("updated route");
    assert_eq!(selected.to_string(), provider_id);
    assert_eq!(revision, 6);

    let response = call(
        app.clone(),
        "GET",
        &format!("/api/admin/v1/models/{model_id}"),
        Some(&token),
        None,
        false,
    )
    .await;
    let model = json_body(response).await;
    assert_eq!(model["definition"]["max_context_tokens"], 64000);
    assert!(model.get("current_version").is_none());
    assert!(model.get("versions").is_none());

    let response = call(
        app.clone(),
        "PUT",
        &format!("/api/admin/v1/providers/{provider_id}"),
        Some(&token),
        Some(provider_request(
            &updated_provider(&provider),
            "Primary Provider Updated",
        )),
        true,
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(json_body(response).await["changed"], false);
    refresh_asset_snapshot(&state).await;
    let response = call(
        app,
        "GET",
        "/api/admin/v1/providers?status=enabled",
        Some(&token),
        None,
        false,
    )
    .await;
    let providers = json_body(response).await;
    assert_eq!(providers["total"], 1);
    assert_eq!(providers["items"][0]["status"], "enabled");
    assert!(providers["items"][0].get("current_version").is_none());
    assert!(providers["items"][0].get("open_version").is_none());
}

// The provider definition used for the no-op update above is the original
// definition with its modified display name and catalog.
fn updated_provider(provider: &Value) -> Value {
    let mut updated = provider.clone();
    updated["asset"]["definition"]["display_name"] = json!("Primary Provider Updated");
    updated["asset"]["definition"]["models"][0]["display_name"] = json!("Renamed upstream");
    updated
}

#[tokio::test]
async fn disabled_assets_can_be_reenabled_by_saving_their_definition() {
    let (state, token) = authenticated_asset_state(&["platform_admin"]).await;
    let app = build_router(state.clone());
    let model = create_model(&app, &token, "chat-default", 32000).await;
    let model_id = model["asset"]["id"].as_str().expect("model ID").to_owned();
    let provider = create_provider(&app, &token, "primary").await;
    let provider_id = provider["asset"]["id"]
        .as_str()
        .expect("provider ID")
        .to_owned();
    let provider_model_id = provider["asset"]["definition"]["models"][0]["provider_model_id"]
        .as_str()
        .expect("provider model ID")
        .to_owned();
    let response = mutate(
        app.clone(),
        "/api/admin/v1/routes",
        &token,
        json!({
            "name": "chat-route",
            "model_id": model_id,
            "candidates": [{
                "provider_id": provider_id,
                "provider_model_id": provider_model_id,
                "weight": 1
            }]
        }),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);

    let response = call(
        app.clone(),
        "POST",
        &format!("/api/admin/v1/providers/{provider_id}/disable"),
        Some(&token),
        None,
        true,
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let disabled = json_body(response).await;
    assert_eq!(disabled["changed"], true);
    assert!(disabled["asset"]["disabled_at"].is_string());

    refresh_asset_snapshot(&state).await;
    assert!(snapshot_provider(&state, "chat-default").is_none());
    let response = call(
        app.clone(),
        "GET",
        "/api/admin/v1/asset-snapshot",
        Some(&token),
        None,
        false,
    )
    .await;
    assert_eq!(json_body(response).await["revision"], 4);

    let response = call(
        app.clone(),
        "GET",
        "/api/admin/v1/providers?status=disabled",
        Some(&token),
        None,
        false,
    )
    .await;
    let disabled_page = json_body(response).await;
    assert_eq!(disabled_page["total"], 1);
    assert_eq!(disabled_page["items"][0]["status"], "disabled");

    let response = call(
        app.clone(),
        "PUT",
        &format!("/api/admin/v1/providers/{provider_id}"),
        Some(&token),
        Some(provider_request(&provider, "Primary Provider")),
        true,
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let enabled = json_body(response).await;
    assert_eq!(enabled["changed"], true);
    assert_eq!(enabled["asset"]["disabled_at"], Value::Null);
    refresh_asset_snapshot(&state).await;
    let (selected, revision) = snapshot_provider(&state, "chat-default").expect("restored route");
    assert_eq!(selected.to_string(), provider_id);
    assert_eq!(revision, 5);
}

#[tokio::test]
async fn removing_a_route_bound_provider_model_is_rejected_during_update() {
    let (state, token) = authenticated_asset_state(&["platform_admin"]).await;
    let app = build_router(state.clone());
    let model = create_model(&app, &token, "chat-default", 32000).await;
    let model_id = model["asset"]["id"].as_str().expect("model ID").to_owned();
    let provider = create_provider(&app, &token, "primary").await;
    let provider_id = provider["asset"]["id"]
        .as_str()
        .expect("provider ID")
        .to_owned();
    let provider_model_id = provider["asset"]["definition"]["models"][0]["provider_model_id"]
        .as_str()
        .expect("provider model ID")
        .to_owned();
    let response = mutate(
        app.clone(),
        "/api/admin/v1/routes",
        &token,
        json!({
            "name": "chat-route",
            "model_id": model_id,
            "candidates": [{
                "provider_id": provider_id,
                "provider_model_id": provider_model_id,
                "weight": 1
            }]
        }),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let route = json_body(response).await;
    let route_id = route["asset"]["id"].as_str().expect("route ID").to_owned();

    let response = call(
        app.clone(),
        "PUT",
        &format!("/api/admin/v1/providers/{provider_id}"),
        Some(&token),
        Some(json!({
            "protocol": "anthropic_messages",
            "base_url": "https://provider.example.com",
            "api_key": "sk-test-primary",
            "display_name": "Primary Provider",
            "models": []
        })),
        true,
    )
    .await;
    assert_eq!(response.status(), StatusCode::CONFLICT);
    assert_eq!(
        json_body(response).await["error"]["code"],
        "provider_model_in_use"
    );

    let response = call(
        app.clone(),
        "PUT",
        &format!("/api/admin/v1/routes/{route_id}"),
        Some(&token),
        Some(json!({
            "model_id": model_id,
            "candidates": [{
                "provider_id": provider_id,
                "provider_model_id": "00000000-0000-0000-0000-000000000003",
                "weight": 1
            }]
        })),
        true,
    )
    .await;
    assert_eq!(response.status(), StatusCode::CONFLICT);
    assert_eq!(json_body(response).await["error"]["code"], "asset_conflict");

    let response = call(
        app.clone(),
        "GET",
        &format!("/api/admin/v1/providers/{provider_id}"),
        Some(&token),
        None,
        false,
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let provider = json_body(response).await;
    assert_eq!(
        provider["definition"]["models"]
            .as_array()
            .expect("provider models")
            .len(),
        1
    );

    let response = call(
        app.clone(),
        "GET",
        &format!("/api/admin/v1/routes/{route_id}"),
        Some(&token),
        None,
        false,
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let route = json_body(response).await;
    assert_eq!(
        route["definition"]["candidates"][0]["provider_model_id"],
        provider_model_id
    );

    refresh_asset_snapshot(&state).await;
    let (selected, revision) = snapshot_provider(&state, "chat-default").expect("unchanged route");
    assert_eq!(selected.to_string(), provider_id);
    assert_eq!(
        revision, 3,
        "failed updates must not advance the snapshot revision"
    );
}

#[tokio::test]
async fn invalid_route_inputs_never_report_success() {
    let (state, token) = authenticated_asset_state(&["platform_admin"]).await;
    let app = build_router(state);
    let response = mutate(
        app.clone(),
        "/api/admin/v1/routes",
        &token,
        json!({
            "name": "broken-route",
            "model_id": "00000000-0000-0000-0000-000000000001",
            "candidates": [{
                "provider_id": "00000000-0000-0000-0000-000000000002",
                "weight": 0
            }]
        }),
    )
    .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert_eq!(json_body(response).await["error"]["code"], "invalid_asset");

    let response = mutate(
        app.clone(),
        "/api/admin/v1/routes",
        &token,
        json!({
            "name": "missing-reference-route",
            "model_id": "00000000-0000-0000-0000-000000000001",
            "candidates": [{
                "provider_id": "00000000-0000-0000-0000-000000000002",
                "provider_model_id": "00000000-0000-0000-0000-000000000003",
                "weight": 1
            }]
        }),
    )
    .await;
    assert_eq!(response.status(), StatusCode::CONFLICT);
    assert_eq!(json_body(response).await["error"]["code"], "asset_conflict");

    let response = call(
        app.clone(),
        "PUT",
        "/api/admin/v1/models/00000000-0000-0000-0000-000000000001",
        Some(&token),
        Some(json!({
            "capabilities": ["text_chat"],
            "max_context_tokens": 32000,
            "max_request_bytes": 1048576
        })),
        true,
    )
    .await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    assert_eq!(
        json_body(response).await["error"]["code"],
        "asset_not_found"
    );

    let response = call(
        app,
        "GET",
        "/api/admin/v1/routes",
        Some(&token),
        None,
        false,
    )
    .await;
    assert_eq!(
        json_body(response).await["total"],
        0,
        "failed creates must not leave partial assets behind"
    );
}

#[tokio::test]
async fn stale_version_fields_are_rejected_on_update() {
    let (state, token) = authenticated_asset_state(&["platform_admin"]).await;
    let app = build_router(state);
    let model = create_model(&app, &token, "chat-default", 32000).await;
    let model_id = model["asset"]["id"].as_str().expect("model ID");

    let response = call(
        app.clone(),
        "PUT",
        &format!("/api/admin/v1/models/{model_id}"),
        Some(&token),
        Some(json!({
            "version": 1,
            "source_state": "published",
            "capabilities": ["text_chat"],
            "max_context_tokens": 64000,
            "max_request_bytes": 1048576
        })),
        true,
    )
    .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert_eq!(json_body(response).await["error"]["code"], "invalid_body");

    let provider = create_provider(&app, &token, "primary").await;
    let provider_id = provider["asset"]["id"]
        .as_str()
        .expect("provider ID")
        .to_owned();
    let response = call(
        app.clone(),
        "PUT",
        &format!("/api/admin/v1/providers/{provider_id}"),
        Some(&token),
        Some(json!({
            "protocol": "anthropic_messages",
            "base_url": "https://provider.example.com",
            "display_name": "Missing Catalog"
        })),
        true,
    )
    .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert_eq!(json_body(response).await["error"]["code"], "invalid_body");
}

#[tokio::test]
async fn openai_protocol_uses_the_storage_and_domain_contract_spelling() {
    let (state, token) = authenticated_asset_state(&["platform_admin"]).await;
    let response = mutate(
        build_router(state),
        "/api/admin/v1/providers",
        &token,
        json!({
            "name": "openai-primary",
            "protocol": "openai_compatible",
            "base_url": "https://provider.example.com",
            "api_key": "sk-test-openai"
        }),
    )
    .await;

    assert_eq!(response.status(), StatusCode::OK);
    let provider = json_body(response).await;
    assert_eq!(provider["changed"], true);
    assert_eq!(
        provider["asset"]["definition"]["protocol"],
        "openai_compatible"
    );
}

#[tokio::test]
async fn retired_version_and_review_routes_return_json_not_found_for_authenticated_admins() {
    let (state, token) = authenticated_asset_state(&["platform_admin"]).await;
    let app = build_router(state);
    let id = "00000000-0000-0000-0000-000000000001";

    for resource in ["models", "providers", "routes"] {
        for (method, action) in [
            ("PUT", "draft"),
            ("GET", "diff"),
            ("POST", "publish"),
            ("POST", "review"),
            ("POST", "approve"),
            ("POST", "reject"),
        ] {
            let response = call(
                app.clone(),
                method,
                &format!("/api/admin/v1/{resource}/{id}/{action}"),
                Some(&token),
                None,
                true,
            )
            .await;
            assert_eq!(
                response.status(),
                StatusCode::NOT_FOUND,
                "{resource} {action}"
            );
            assert_eq!(
                json_body(response).await["error"]["code"],
                "not_found",
                "{resource} {action}"
            );
        }
    }
}

#[tokio::test]
async fn unsafe_provider_targets_are_rejected_on_create_and_update() {
    let (state, token) = authenticated_asset_state(&["platform_admin"]).await;
    let app = build_router(state);
    let response = mutate(
        app.clone(),
        "/api/admin/v1/providers",
        &token,
        json!({
            "name": "unsafe-create",
            "protocol": "anthropic_messages",
            "base_url": "https://169.254.169.254/latest/meta-data",
            "api_key": "sk-test-unsafe"
        }),
    )
    .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert_eq!(json_body(response).await["error"]["code"], "invalid_asset");

    let response = mutate(
        app.clone(),
        "/api/admin/v1/providers",
        &token,
        json!({
            "name": "primary",
            "protocol": "anthropic_messages",
            "base_url": "https://provider.example.com",
            "api_key": "sk-test-primary"
        }),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let provider = json_body(response).await;
    let provider_id = provider["asset"]["id"]
        .as_str()
        .expect("provider ID")
        .to_owned();

    let response = call(
        app.clone(),
        "PUT",
        &format!("/api/admin/v1/providers/{provider_id}"),
        Some(&token),
        Some(json!({
            "protocol": "anthropic_messages",
            "base_url": "https://169.254.169.254/latest/meta-data",
            "api_key": "sk-test-primary",
            "display_name": "Unsafe update",
            "models": []
        })),
        true,
    )
    .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert_eq!(json_body(response).await["error"]["code"], "invalid_asset");

    let response = call(
        app,
        "GET",
        &format!("/api/admin/v1/providers/{provider_id}"),
        Some(&token),
        None,
        false,
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let provider = json_body(response).await;
    assert_eq!(
        provider["definition"]["base_url"],
        "https://provider.example.com/"
    );
    assert!(provider.get("versions").is_none());
}
