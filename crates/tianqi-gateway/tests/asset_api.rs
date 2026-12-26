use axum::{
    Router,
    body::Body,
    http::{Request, StatusCode, header},
    response::Response,
};
use serde_json::{Value, json};
use tianqi_gateway::{
    router::build_router,
    test_support::{
        MCP_TEST_GROUP_ID, ROUTE_TEST_GROUP_ID, authenticated_asset_state, refresh_asset_snapshot,
        snapshot_provider,
    },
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

fn model_pricing() -> Value {
    json!({
        "currency": "CNY",
        "input_micros_per_million_tokens": 2000000,
        "output_micros_per_million_tokens": 8000000,
        "cache_creation_input_micros_per_million_tokens": 2500000,
        "cache_read_input_micros_per_million_tokens": 200000
    })
}

async fn create_model(app: &Router, token: &str, name: &str, max_context_tokens: u32) -> Value {
    let response = mutate(
        app.clone(),
        "/api/admin/v1/models",
        token,
        json!({
            "name": name,
            "max_context_tokens": max_context_tokens,
            "max_request_bytes": 1048576,
            "pricing": model_pricing()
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
            "base_url": "https://channel.example.com",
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

async fn create_channel(
    app: &Router,
    token: &str,
    provider_id: &str,
    provider_model_id: &str,
    name: &str,
) -> Value {
    let response = mutate(
        app.clone(),
        "/api/admin/v1/channels",
        token,
        json!({
            "name": name,
            "provider_id": provider_id,
            "account_label": "team-a",
            "plan_label": "coding-plan",
            "models": [{
                "provider_model_id": provider_model_id,
                "upstream_model": "upstream-chat",
                "disabled": false
            }]
        }),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    json_body(response).await
}

async fn create_route(
    app: &Router,
    token: &str,
    model_id: &str,
    channel_id: &str,
    channel_model_id: &str,
    weight: u32,
) -> Value {
    let response = mutate(
        app.clone(),
        "/api/admin/v1/routes",
        token,
        json!({
            "name": "chat-route",
            "model_id": model_id,
            "candidates": [{
                "channel_id": channel_id,
                "channel_model_id": channel_model_id,
                "weight": weight
            }]
        }),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    json_body(response).await
}

#[allow(clippy::too_many_arguments)]
async fn create_scoped_route(
    app: &Router,
    token: &str,
    name: &str,
    model_id: &str,
    group_id: &str,
    priority: u32,
    channel_id: &str,
    channel_model_id: &str,
) -> Response {
    mutate(
        app.clone(),
        "/api/admin/v1/routes",
        token,
        json!({
            "name": name,
            "model_id": model_id,
            "group_id": group_id,
            "priority": priority,
            "candidates": [{
                "channel_id": channel_id,
                "channel_model_id": channel_model_id,
                "weight": 1
            }]
        }),
    )
    .await
}

async fn create_credential(app: &Router, token: &str, channel_id: &str, label: &str) -> Response {
    mutate(
        app.clone(),
        &format!("/api/admin/v1/channels/{channel_id}/credentials"),
        token,
        json!({"label": label, "api_key": "sk-secret-value"}),
    )
    .await
}

fn provider_request(asset: &Value, display_name: &str) -> Value {
    let models = asset["definition"]["models"]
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
        .collect::<Vec<_>>();
    json!({
        "display_name": display_name,
        "protocol": asset["definition"]["protocol"],
        "base_url": asset["definition"]["base_url"],
        "models": models
    })
}

fn channel_request(channel: &Value) -> Value {
    let definition = &channel["definition"];
    let models = definition["models"]
        .as_array()
        .expect("channel models")
        .iter()
        .map(|model| {
            let mut model = model.clone();
            model
                .as_object_mut()
                .expect("channel model object")
                .remove("position");
            model
        })
        .collect::<Vec<_>>();
    json!({
        "provider_id": definition["provider_id"],
        "account_label": definition["account_label"],
        "plan_label": definition["plan_label"],
        "models": models
    })
}

#[tokio::test]
async fn human_readable_token_counts_are_normalized_by_asset_apis() {
    let (state, token) = authenticated_asset_state(&["platform_admin"]).await;
    let app = build_router(state);

    let response = mutate(
        app.clone(),
        "/api/admin/v1/models",
        &token,
        json!({
            "name": "friendly-model",
            "max_context_tokens": " 1m ",
            "max_request_bytes": 1048576,
            "pricing": model_pricing()
        }),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let model = json_body(response).await;
    assert_eq!(
        model["asset"]["definition"]["max_context_tokens"],
        1_048_576
    );
    let model_id = model["asset"]["id"].as_str().expect("model ID");
    let response = call(
        app.clone(),
        "PUT",
        &format!("/api/admin/v1/models/{model_id}"),
        Some(&token),
        Some(json!({
            "name": "friendly-model",
            "max_context_tokens": "64K",
            "max_request_bytes": 1048576,
            "pricing": model_pricing()
        })),
        true,
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(
        json_body(response).await["asset"]["definition"]["max_context_tokens"],
        65_536
    );

    let response = mutate(
        app.clone(),
        "/api/admin/v1/providers",
        &token,
        json!({
            "name": "friendly-provider",
            "protocol": "anthropic_messages",
            "base_url": "https://channel.example.com",
            "models": [{
                "upstream_model": "friendly-upstream",
                "max_context_tokens": "1M",
                "max_output_tokens": "128K",
                "input_modalities": ["text"]
            }]
        }),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let provider = json_body(response).await;
    assert_eq!(
        provider["asset"]["definition"]["models"][0]["max_context_tokens"],
        1_048_576
    );
    assert_eq!(
        provider["asset"]["definition"]["models"][0]["max_output_tokens"],
        131_072
    );

    for invalid in ["1.5M", "1G", "4194304K", ""] {
        let response = mutate(
            app.clone(),
            "/api/admin/v1/models",
            &token,
            json!({
                "name": "invalid-friendly-model",
                "max_context_tokens": invalid,
                "max_request_bytes": 1048576,
                "pricing": model_pricing()
            }),
        )
        .await;
        assert_eq!(response.status(), StatusCode::BAD_REQUEST);
        assert_eq!(json_body(response).await["error"]["code"], "invalid_body");
    }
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
        "max_context_tokens": 32000,
        "max_request_bytes": 1048576,
            "pricing": model_pricing()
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
async fn channel_model_discovery_is_admin_only_and_read_only() {
    let (viewer_state, viewer_token) = authenticated_asset_state(&["viewer"]).await;
    let response = call(
        build_router(viewer_state),
        "POST",
        &format!(
            "/api/admin/v1/channels/{}/model-discovery",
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
    let provider = create_provider(&app, &token, "primary").await;
    let provider_id = provider["asset"]["id"].as_str().expect("provider ID");
    let provider_model_id = provider["asset"]["definition"]["models"][0]["provider_model_id"]
        .as_str()
        .expect("provider model ID");
    let channel = create_channel(&app, &token, provider_id, provider_model_id, "primary").await;
    let channel_id = channel["asset"]["id"].as_str().expect("channel ID");
    let credential = create_credential(&app, &token, channel_id, "primary").await;
    assert_eq!(credential.status(), StatusCode::OK);
    assert!(
        !json_body(credential)
            .await
            .to_string()
            .contains("sk-secret-value")
    );

    let discovery_path = format!("/api/admin/v1/channels/{channel_id}/model-discovery");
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
    assert_eq!(discovered["channel_id"], channel_id);
    assert_eq!(discovered["protocol"], "anthropic_messages");
    assert_eq!(discovered["items"][0]["upstream_model"], "deepseek-flash");
    assert_eq!(discovered["items"][0]["display_name"], "DeepSeek Flash");
    assert_eq!(discovered["items"][0]["max_context_tokens"], 64000);
    assert_eq!(discovered["truncated"], false);
    assert!(discovered.get("credential").is_none());
    assert!(discovered.get("api_key").is_none());

    let response = call(
        app.clone(),
        "GET",
        &format!("/api/admin/v1/channels/{channel_id}"),
        Some(&token),
        None,
        false,
    )
    .await;
    let unchanged = json_body(response).await;
    assert!(unchanged["definition"].get("base_url").is_none());
    assert!(unchanged["definition"].get("protocol").is_none());
    assert_eq!(
        unchanged["definition"]["models"]
            .as_array()
            .expect("channel models")
            .len(),
        1
    );
    assert!(unchanged.get("credential").is_none());

    let response = call(
        app,
        "GET",
        &format!("/api/admin/v1/channels/{channel_id}/credentials"),
        Some(&token),
        None,
        false,
    )
    .await;
    let credentials = json_body(response).await;
    assert_eq!(
        credentials["items"].as_array().expect("credentials").len(),
        1
    );
    assert_eq!(credentials["items"][0]["label"], "primary");
    assert_eq!(
        credentials["items"][0]["origin"],
        "https://channel.example.com"
    );
    assert!(!credentials.to_string().contains("sk-secret-value"));
}

#[tokio::test]
async fn channel_credentials_are_write_only_multi_key_and_origin_bound() {
    let (state, token) = authenticated_asset_state(&["platform_admin"]).await;
    let app = build_router(state);
    let provider = create_provider(&app, &token, "primary").await;
    let provider_id = provider["asset"]["id"].as_str().expect("provider ID");
    let provider_model_id = provider["asset"]["definition"]["models"][0]["provider_model_id"]
        .as_str()
        .expect("provider model ID");
    let channel = create_channel(&app, &token, provider_id, provider_model_id, "primary").await;
    let channel_id = channel["asset"]["id"]
        .as_str()
        .expect("channel ID")
        .to_owned();
    let response = create_credential(&app, &token, &channel_id, "seat-01").await;
    assert_eq!(response.status(), StatusCode::OK);
    let body = json_body(response).await;
    assert!(!body.to_string().contains("sk-secret-value"));
    assert_eq!(body["changed"], true);
    let credential_id = body["credential"]["id"]
        .as_str()
        .expect("credential ID")
        .to_owned();

    let response = create_credential(&app, &token, &channel_id, "seat-01").await;
    assert_eq!(response.status(), StatusCode::CONFLICT);
    assert_eq!(
        json_body(response).await["error"]["code"],
        "credential_label_conflict"
    );

    let response = create_credential(&app, &token, &channel_id, "seat-02").await;
    assert_eq!(response.status(), StatusCode::OK);
    let list = json_body(
        call(
            app.clone(),
            "GET",
            &format!("/api/admin/v1/channels/{channel_id}/credentials"),
            Some(&token),
            None,
            false,
        )
        .await,
    )
    .await;
    assert_eq!(list["items"].as_array().expect("credentials").len(), 2);
    assert!(!list.to_string().contains("sk-secret-value"));

    let response = call(
        app.clone(),
        "POST",
        &format!("/api/admin/v1/channels/{channel_id}/credentials/{credential_id}/rotate"),
        Some(&token),
        Some(json!({"api_key": "sk-rotated-value"})),
        true,
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let rotated = json_body(response).await;
    assert!(!rotated.to_string().contains("sk-rotated-value"));
    assert_eq!(rotated["credential"]["label"], "seat-01");
    assert_eq!(
        rotated["credential"]["origin"],
        "https://channel.example.com"
    );

    let mut changed = provider_request(&provider["asset"], "Primary Provider");
    changed["base_url"] = json!("https://other.example.com");
    let response = call(
        app.clone(),
        "PUT",
        &format!("/api/admin/v1/providers/{provider_id}"),
        Some(&token),
        Some(changed.clone()),
        true,
    )
    .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert_eq!(
        json_body(response).await["error"]["code"],
        "channel_credential_required"
    );

    for credential in list["items"].as_array().expect("credentials") {
        let id = credential["id"].as_str().expect("credential ID");
        let response = call(
            app.clone(),
            "POST",
            &format!("/api/admin/v1/channels/{channel_id}/credentials/{id}/disable"),
            Some(&token),
            None,
            true,
        )
        .await;
        assert_eq!(response.status(), StatusCode::OK);
    }
    let response = call(
        app.clone(),
        "POST",
        &format!("/api/admin/v1/channels/{channel_id}/credentials/{credential_id}/disable"),
        Some(&token),
        None,
        true,
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(json_body(response).await["changed"], false);

    let response = call(
        app.clone(),
        "PUT",
        &format!("/api/admin/v1/providers/{provider_id}"),
        Some(&token),
        Some(changed),
        true,
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let updated = json_body(response).await;
    assert!(updated.get("credential").is_none());
    assert_eq!(
        updated["asset"]["definition"]["base_url"],
        "https://other.example.com/"
    );

    let response = create_credential(&app, &token, &channel_id, "replacement").await;
    assert_eq!(response.status(), StatusCode::OK);
    let replacement = json_body(response).await;
    assert_eq!(
        replacement["credential"]["origin"],
        "https://other.example.com"
    );
    assert!(!replacement.to_string().contains("sk-secret-value"));
}

#[tokio::test]
async fn created_assets_reach_the_local_snapshot_and_updates_apply_directly() {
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
    let channel = create_channel(&app, &token, &provider_id, &provider_model_id, "primary").await;
    let channel_id = channel["asset"]["id"]
        .as_str()
        .expect("channel ID")
        .to_owned();
    let channel_model_id = channel["asset"]["definition"]["models"][0]["channel_model_id"]
        .as_str()
        .expect("channel model ID")
        .to_owned();
    let route = create_route(&app, &token, &model_id, &channel_id, &channel_model_id, 2).await;
    let route_id = route["asset"]["id"].as_str().expect("route ID").to_owned();
    assert_eq!(
        route["asset"]["definition"]["candidates"][0]["channel_id"],
        channel_id
    );
    assert_eq!(
        route["asset"]["definition"]["candidates"][0]["channel_model_id"],
        channel_model_id
    );

    refresh_asset_snapshot(&state).await;
    let (selected, revision) = snapshot_provider(&state, "chat-default").expect("active route");
    assert_eq!(selected.to_string(), provider_id);
    assert_eq!(revision, 4);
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
    assert_eq!(snapshot["revision"], 4);

    let response = call(
        app.clone(),
        "PUT",
        &format!("/api/admin/v1/models/{model_id}"),
        Some(&token),
        Some(json!({
            "name": "chat-default",
            "max_context_tokens": 64000,
            "max_request_bytes": 1048576,
            "pricing": model_pricing()
        })),
        true,
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(json_body(response).await["changed"], true);

    let response = call(
        app.clone(),
        "PUT",
        &format!("/api/admin/v1/providers/{provider_id}"),
        Some(&token),
        Some(provider_request(
            &provider["asset"],
            "Primary Provider Updated",
        )),
        true,
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let updated_provider = json_body(response).await;
    assert_eq!(updated_provider["changed"], true);
    assert_eq!(
        updated_provider["asset"]["definition"]["display_name"],
        "Primary Provider Updated"
    );

    let response = call(
        app.clone(),
        "PUT",
        &format!("/api/admin/v1/routes/{route_id}"),
        Some(&token),
        Some(json!({
            "model_id": model_id,
            "candidates": [{
                "channel_id": channel_id,
                "channel_model_id": channel_model_id,
                "weight": 3
            }]
        })),
        true,
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(
        json_body(response).await["asset"]["definition"]["candidates"][0]["weight"],
        3
    );

    refresh_asset_snapshot(&state).await;
    let (selected, revision) = snapshot_provider(&state, "chat-default").expect("updated route");
    assert_eq!(selected.to_string(), provider_id);
    assert_eq!(revision, 7);

    let response = call(
        app.clone(),
        "PUT",
        &format!("/api/admin/v1/providers/{provider_id}"),
        Some(&token),
        Some(provider_request(
            &updated_provider["asset"],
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
    let channel = create_channel(&app, &token, &provider_id, &provider_model_id, "primary").await;
    let channel_id = channel["asset"]["id"]
        .as_str()
        .expect("channel ID")
        .to_owned();
    let channel_model_id = channel["asset"]["definition"]["models"][0]["channel_model_id"]
        .as_str()
        .expect("channel model ID")
        .to_owned();
    create_route(&app, &token, &model_id, &channel_id, &channel_model_id, 1).await;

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
    assert_eq!(json_body(response).await["revision"], 5);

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
        app,
        "PUT",
        &format!("/api/admin/v1/providers/{provider_id}"),
        Some(&token),
        Some(provider_request(&provider["asset"], "Primary Provider")),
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
    assert_eq!(revision, 6);
}

#[tokio::test]
async fn channel_model_and_provider_model_removal_respect_enabled_routes() {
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
    let channel = create_channel(&app, &token, &provider_id, &provider_model_id, "primary").await;
    let channel_id = channel["asset"]["id"]
        .as_str()
        .expect("channel ID")
        .to_owned();
    let channel_model_id = channel["asset"]["definition"]["models"][0]["channel_model_id"]
        .as_str()
        .expect("channel model ID")
        .to_owned();
    let route = create_route(&app, &token, &model_id, &channel_id, &channel_model_id, 1).await;
    let route_id = route["asset"]["id"].as_str().expect("route ID").to_owned();

    let response = call(
        app.clone(),
        "PUT",
        &format!("/api/admin/v1/providers/{provider_id}"),
        Some(&token),
        Some({
            let mut request = provider_request(&provider["asset"], "Primary Provider");
            request["models"] = json!([]);
            request
        }),
        true,
    )
    .await;
    assert_eq!(response.status(), StatusCode::CONFLICT);
    assert_eq!(
        json_body(response).await["error"]["code"],
        "provider_model_in_use"
    );

    let mut empty_channel = channel_request(&channel["asset"]);
    empty_channel["models"] = json!([]);
    let response = call(
        app.clone(),
        "PUT",
        &format!("/api/admin/v1/channels/{channel_id}"),
        Some(&token),
        Some(empty_channel.clone()),
        true,
    )
    .await;
    assert_eq!(response.status(), StatusCode::CONFLICT);
    assert_eq!(
        json_body(response).await["error"]["code"],
        "channel_model_in_use"
    );

    let response = call(
        app.clone(),
        "PUT",
        &format!("/api/admin/v1/routes/{route_id}"),
        Some(&token),
        Some(json!({
            "model_id": model_id,
            "candidates": [{
                "channel_id": channel_id,
                "channel_model_id": "00000000-0000-0000-0000-000000000003",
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
        &format!("/api/admin/v1/channels/{channel_id}"),
        Some(&token),
        None,
        false,
    )
    .await;
    let unchanged = json_body(response).await;
    assert_eq!(
        unchanged["definition"]["models"][0]["channel_model_id"],
        channel_model_id
    );

    refresh_asset_snapshot(&state).await;
    let (selected, revision) = snapshot_provider(&state, "chat-default").expect("unchanged route");
    assert_eq!(selected.to_string(), provider_id);
    assert_eq!(
        revision, 4,
        "failed updates must not advance the snapshot revision"
    );

    let response = call(
        app.clone(),
        "POST",
        &format!("/api/admin/v1/routes/{route_id}/disable"),
        Some(&token),
        None,
        true,
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let response = call(
        app.clone(),
        "PUT",
        &format!("/api/admin/v1/channels/{channel_id}"),
        Some(&token),
        Some(empty_channel),
        true,
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let response = call(
        app,
        "PUT",
        &format!("/api/admin/v1/providers/{provider_id}"),
        Some(&token),
        Some({
            let mut request = provider_request(&provider["asset"], "Primary Provider");
            request["models"] = json!([]);
            request
        }),
        true,
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
}

#[tokio::test]
async fn empty_channel_can_add_a_provider_model_from_discovery() {
    let (state, token) = authenticated_asset_state(&["platform_admin"]).await;
    let app = build_router(state.clone());
    let provider = create_provider(&app, &token, "deepseek").await;
    let provider_id = provider["asset"]["id"].as_str().expect("provider ID");
    let provider_model_id = provider["asset"]["definition"]["models"][0]["provider_model_id"]
        .as_str()
        .expect("provider model ID");
    let response = mutate(
        app.clone(),
        "/api/admin/v1/channels",
        &token,
        json!({
            "name": "my",
            "provider_id": provider_id,
            "account_label": null,
            "plan_label": null,
            "models": []
        }),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let channel = json_body(response).await;
    let channel_id = channel["asset"]["id"].as_str().expect("channel ID");

    let response = call(
        app,
        "PUT",
        &format!("/api/admin/v1/channels/{channel_id}"),
        Some(&token),
        Some(json!({
            "provider_id": provider_id,
            "account_label": null,
            "plan_label": null,
            "models": [{
                "provider_model_id": provider_model_id,
                "upstream_model": "upstream-chat",
                "disabled": false
            }]
        })),
        true,
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let updated = json_body(response).await;
    assert_eq!(updated["changed"], true);
    assert_eq!(
        updated["asset"]["definition"]["models"][0]["provider_model_id"],
        provider_model_id
    );
    assert!(
        updated["asset"]["definition"]["models"][0]["channel_model_id"]
            .as_str()
            .is_some_and(|id| !id.is_empty())
    );
    refresh_asset_snapshot(&state).await;
}

#[tokio::test]
async fn channel_update_atomically_registers_discovered_provider_models() {
    let (state, token) = authenticated_asset_state(&["platform_admin"]).await;
    let app = build_router(state.clone());
    let provider = create_provider(&app, &token, "deepseek").await;
    let provider_id = provider["asset"]["id"].as_str().expect("provider ID");
    let flash_provider_model_id = provider["asset"]["definition"]["models"][0]["provider_model_id"]
        .as_str()
        .expect("flash Provider model ID");
    let channel = create_channel(&app, &token, provider_id, flash_provider_model_id, "my").await;
    let channel_id = channel["asset"]["id"].as_str().expect("channel ID");
    let flash_channel_model_id = channel["asset"]["definition"]["models"][0]["channel_model_id"]
        .as_str()
        .expect("flash Channel model ID");
    let pro_provider_model_id = "0198f5d0-7d1a-7a59-9d1e-5e8e7f4a1002";

    let update = json!({
        "provider_id": provider_id,
        "account_label": "team-a",
        "plan_label": "coding-plan",
        "models": [
            {
                "channel_model_id": flash_channel_model_id,
                "provider_model_id": flash_provider_model_id,
                "upstream_model": "deepseek-flash",
                "disabled": false
            },
            {
                "provider_model_id": pro_provider_model_id,
                "upstream_model": "deepseek-v4-pro",
                "disabled": false
            }
        ],
        "provider_model_additions": [{
            "provider_model_id": pro_provider_model_id,
            "upstream_model": "deepseek-v4-pro",
            "display_name": "DeepSeek-V4-Pro",
            "max_context_tokens": "1M",
            "max_output_tokens": "384K",
            "input_modalities": ["text"],
            "reasoning": {
                "levels": [
                    {"level": "low", "api_value": "low"},
                    {"level": "high", "api_value": "high"},
                    {"level": "max", "api_value": "max"}
                ]
            }
        }]
    });
    let response = call(
        app.clone(),
        "PUT",
        &format!("/api/admin/v1/channels/{channel_id}"),
        Some(&token),
        Some(update.clone()),
        true,
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let updated = json_body(response).await;
    assert_eq!(updated["changed"], true);
    assert_eq!(
        updated["asset"]["definition"]["models"]
            .as_array()
            .map(Vec::len),
        Some(2)
    );
    assert_eq!(
        updated["asset"]["definition"]["models"][1]["provider_model_id"],
        pro_provider_model_id
    );

    let response = call(
        app.clone(),
        "PUT",
        &format!("/api/admin/v1/channels/{channel_id}"),
        Some(&token),
        Some(update),
        true,
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let unchanged = json_body(response).await;
    assert_eq!(unchanged["changed"], false);
    assert_eq!(
        unchanged["asset"]["definition"]["models"]
            .as_array()
            .map(Vec::len),
        Some(2)
    );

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
        provider["definition"]["models"].as_array().map(Vec::len),
        Some(2)
    );
    assert_eq!(
        provider["definition"]["models"][1]["upstream_model"],
        "deepseek-v4-pro"
    );
    assert_eq!(
        provider["definition"]["models"][1]["max_context_tokens"],
        1_048_576
    );
    assert_eq!(
        provider["definition"]["models"][1]["max_output_tokens"],
        393_216
    );
    assert_eq!(provider["definition"]["models"][1]["position"], 1);
    refresh_asset_snapshot(&state).await;
}

#[tokio::test]
async fn channel_update_rejects_unreferenced_provider_model_additions() {
    let (state, token) = authenticated_asset_state(&["platform_admin"]).await;
    let app = build_router(state.clone());
    let provider = create_provider(&app, &token, "deepseek").await;
    let provider_id = provider["asset"]["id"].as_str().expect("provider ID");
    let provider_model_id = provider["asset"]["definition"]["models"][0]["provider_model_id"]
        .as_str()
        .expect("provider model ID");
    let channel = create_channel(&app, &token, provider_id, provider_model_id, "my").await;
    let channel_id = channel["asset"]["id"].as_str().expect("channel ID");
    let mut update = channel_request(&channel["asset"]);
    update["provider_model_additions"] = json!([{
        "provider_model_id": "0198f5d0-7d1a-7a59-9d1e-5e8e7f4a1004",
        "upstream_model": "deepseek-v4-pro",
        "display_name": "DeepSeek-V4-Pro",
        "max_context_tokens": 1048576,
        "max_output_tokens": 393216,
        "input_modalities": ["text"],
        "reasoning": null
    }]);

    let response = call(
        app.clone(),
        "PUT",
        &format!("/api/admin/v1/channels/{channel_id}"),
        Some(&token),
        Some(update),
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
    let provider = json_body(response).await;
    assert_eq!(
        provider["definition"]["models"].as_array().map(Vec::len),
        Some(1)
    );
    refresh_asset_snapshot(&state).await;
}

#[tokio::test]
async fn channel_reference_failure_rolls_back_provider_model_additions() {
    let (state, token) = authenticated_asset_state(&["platform_admin"]).await;
    let app = build_router(state.clone());
    let provider = create_provider(&app, &token, "deepseek").await;
    let provider_id = provider["asset"]["id"].as_str().expect("provider ID");
    let provider_model_id = provider["asset"]["definition"]["models"][0]["provider_model_id"]
        .as_str()
        .expect("provider model ID");
    let channel = create_channel(&app, &token, provider_id, provider_model_id, "my").await;
    let channel_id = channel["asset"]["id"].as_str().expect("channel ID");
    let channel_model_id = channel["asset"]["definition"]["models"][0]["channel_model_id"]
        .as_str()
        .expect("channel model ID");
    let model = create_model(&app, &token, "chat", 32768).await;
    let model_id = model["asset"]["id"].as_str().expect("model ID");
    create_route(&app, &token, model_id, channel_id, channel_model_id, 100).await;
    let new_provider_model_id = "0198f5d0-7d1a-7a59-9d1e-5e8e7f4a1003";

    let response = call(
        app.clone(),
        "PUT",
        &format!("/api/admin/v1/channels/{channel_id}"),
        Some(&token),
        Some(json!({
            "provider_id": provider_id,
            "account_label": "team-a",
            "plan_label": "coding-plan",
            "models": [{
                "provider_model_id": new_provider_model_id,
                "upstream_model": "deepseek-v4-pro",
                "disabled": false
            }],
            "provider_model_additions": [{
                "provider_model_id": new_provider_model_id,
                "upstream_model": "deepseek-v4-pro",
                "display_name": "DeepSeek-V4-Pro",
                "max_context_tokens": 1048576,
                "max_output_tokens": 393216,
                "input_modalities": ["text"],
                "reasoning": null
            }]
        })),
        true,
    )
    .await;
    assert_eq!(response.status(), StatusCode::CONFLICT);
    let error = json_body(response).await;
    assert_eq!(error["error"]["code"], "channel_model_in_use");

    let response = call(
        app.clone(),
        "GET",
        &format!("/api/admin/v1/providers/{provider_id}"),
        Some(&token),
        None,
        false,
    )
    .await;
    let provider = json_body(response).await;
    assert_eq!(
        provider["definition"]["models"].as_array().map(Vec::len),
        Some(1)
    );

    let response = call(
        app,
        "GET",
        &format!("/api/admin/v1/channels/{channel_id}"),
        Some(&token),
        None,
        false,
    )
    .await;
    let channel = json_body(response).await;
    assert_eq!(
        channel["definition"]["models"].as_array().map(Vec::len),
        Some(1)
    );
    assert_eq!(
        channel["definition"]["models"][0]["channel_model_id"],
        channel_model_id
    );
    refresh_asset_snapshot(&state).await;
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
                "channel_id": "00000000-0000-0000-0000-000000000002",
                "channel_model_id": "00000000-0000-0000-0000-000000000004",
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
                "channel_id": "00000000-0000-0000-0000-000000000002",
                "channel_model_id": "00000000-0000-0000-0000-000000000003",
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
            "name": "chat-default",
            "max_context_tokens": 32000,
            "max_request_bytes": 1048576,
            "pricing": model_pricing()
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
    let provider = create_provider(&app, &token, "primary").await;
    let provider_id = provider["asset"]["id"].as_str().expect("provider ID");

    let response = call(
        app.clone(),
        "PUT",
        &format!("/api/admin/v1/models/{model_id}"),
        Some(&token),
        Some(json!({
            "version": 1,
            "source_state": "published",
            "name": "chat-default",
            "max_context_tokens": 64000,
            "max_request_bytes": 1048576,
            "pricing": model_pricing()
        })),
        true,
    )
    .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert_eq!(json_body(response).await["error"]["code"], "invalid_body");

    let response = call(
        app,
        "PUT",
        &format!("/api/admin/v1/providers/{provider_id}"),
        Some(&token),
        Some(json!({"display_name": "Missing Catalog"})),
        true,
    )
    .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert_eq!(json_body(response).await["error"]["code"], "invalid_body");
}

#[tokio::test]
async fn provider_protocol_uses_the_storage_and_domain_contract_spelling() {
    let (state, token) = authenticated_asset_state(&["platform_admin"]).await;
    let app = build_router(state);
    let response = mutate(
        app,
        "/api/admin/v1/providers",
        &token,
        json!({
            "name": "openai-provider",
            "display_name": "OpenAI Provider",
            "protocol": "openai_compatible",
            "base_url": "https://channel.example.com",
            "models": [{
                "upstream_model": "upstream-chat",
                "max_context_tokens": 32000,
                "max_output_tokens": 8000,
                "input_modalities": ["text"]
            }]
        }),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let provider = json_body(response).await;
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

    for resource in ["models", "providers", "channels", "routes"] {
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
    let provider = create_provider(&app, &token, "primary").await;
    let provider_id = provider["asset"]["id"].as_str().expect("provider ID");

    let response = mutate(
        app.clone(),
        "/api/admin/v1/providers",
        &token,
        json!({
            "name": "unsafe-create",
            "display_name": "Unsafe Provider",
            "protocol": "anthropic_messages",
            "base_url": "https://169.254.169.254/latest/meta-data",
            "models": []
        }),
    )
    .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert_eq!(json_body(response).await["error"]["code"], "invalid_asset");

    let mut unsafe_update = provider_request(&provider["asset"], "Primary Provider");
    unsafe_update["base_url"] = json!("https://169.254.169.254/latest/meta-data");
    let response = call(
        app.clone(),
        "PUT",
        &format!("/api/admin/v1/providers/{provider_id}"),
        Some(&token),
        Some(unsafe_update),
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
    let provider = json_body(response).await;
    assert_eq!(
        provider["definition"]["base_url"],
        "https://channel.example.com/"
    );
    assert!(provider.get("versions").is_none());
}

#[tokio::test]
async fn provider_switch_rebinds_models_without_changing_channel_model_identity() {
    let (state, token) = authenticated_asset_state(&["platform_admin"]).await;
    let app = build_router(state);
    let provider = create_provider(&app, &token, "primary").await;
    let provider_id = provider["asset"]["id"].as_str().expect("provider ID");
    let first_provider_model_id = provider["asset"]["definition"]["models"][0]["provider_model_id"]
        .as_str()
        .expect("provider model ID");
    let channel = create_channel(
        &app,
        &token,
        provider_id,
        first_provider_model_id,
        "primary-channel",
    )
    .await;
    let channel_id = channel["asset"]["id"].as_str().expect("channel ID");
    let channel_model_id = channel["asset"]["definition"]["models"][0]["channel_model_id"]
        .as_str()
        .expect("channel model ID");

    let mut add_model = provider_request(&provider["asset"], "Primary Provider");
    let second_provider_model = json!({
        "upstream_model": "second-model",
        "display_name": "Second Model",
        "max_context_tokens": 32000,
        "max_output_tokens": 8000,
        "input_modalities": ["text"]
    });
    add_model["models"]
        .as_array_mut()
        .expect("provider models")
        .push(second_provider_model);
    let response = call(
        app.clone(),
        "PUT",
        &format!("/api/admin/v1/providers/{provider_id}"),
        Some(&token),
        Some(add_model),
        true,
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let provider = json_body(response).await;
    let second_provider_model_id =
        provider["asset"]["definition"]["models"][1]["provider_model_id"]
            .as_str()
            .expect("second provider model ID");

    let mut changed_model = channel_request(&channel["asset"]);
    changed_model["models"][0]["provider_model_id"] = json!(second_provider_model_id);
    let response = call(
        app.clone(),
        "PUT",
        &format!("/api/admin/v1/channels/{channel_id}"),
        Some(&token),
        Some(changed_model),
        true,
    )
    .await;
    assert_eq!(response.status(), StatusCode::CONFLICT);
    assert_eq!(json_body(response).await["error"]["code"], "asset_conflict");

    let second_provider = create_provider(&app, &token, "secondary").await;
    let second_provider_id = second_provider["asset"]["id"]
        .as_str()
        .expect("second provider ID");
    let second_provider_model_id =
        second_provider["asset"]["definition"]["models"][0]["provider_model_id"]
            .as_str()
            .expect("second provider model ID");
    let mut changed_provider = channel_request(&channel["asset"]);
    changed_provider["provider_id"] = json!(second_provider_id);
    changed_provider["models"][0]["provider_model_id"] = json!(second_provider_model_id);
    let response = call(
        app.clone(),
        "PUT",
        &format!("/api/admin/v1/channels/{channel_id}"),
        Some(&token),
        Some(changed_provider),
        true,
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let changed = json_body(response).await;
    assert_eq!(
        changed["asset"]["definition"]["provider_id"],
        second_provider_id
    );
    assert_eq!(
        changed["asset"]["definition"]["models"][0]["channel_model_id"],
        channel_model_id
    );
    assert_eq!(
        changed["asset"]["definition"]["models"][0]["provider_model_id"],
        second_provider_model_id
    );

    let response = call(
        app,
        "GET",
        &format!("/api/admin/v1/channels/{channel_id}"),
        Some(&token),
        None,
        false,
    )
    .await;
    let unchanged = json_body(response).await;
    assert_eq!(unchanged["definition"]["provider_id"], second_provider_id);
    assert_eq!(
        unchanged["definition"]["models"][0]["channel_model_id"],
        channel_model_id
    );
    assert_eq!(
        unchanged["definition"]["models"][0]["provider_model_id"],
        second_provider_model_id
    );
}

#[tokio::test]
async fn model_rename_and_display_name_follow_the_admin_contract() {
    let (state, token) = authenticated_asset_state(&["platform_admin"]).await;
    let app = build_router(state);
    let model = create_model(&app, &token, "chat-default", 32000).await;
    let model_id = model["asset"]["id"].as_str().expect("model ID");
    assert!(model["asset"]["definition"].get("capabilities").is_none());
    let other = create_model(&app, &token, "chat-other", 32000).await;
    let other_id = other["asset"]["id"].as_str().expect("other model ID");
    let provider = create_provider(&app, &token, "primary").await;
    let provider_id = provider["asset"]["id"].as_str().expect("provider ID");
    let path = format!("/api/admin/v1/models/{model_id}");
    let renamed_body = json!({
        "name": "chat-renamed",
        "display_name": "默认对话",
        "max_context_tokens": 64000,
        "max_request_bytes": 1048576,
            "pricing": model_pricing()
    });

    let response = call(
        app.clone(),
        "PUT",
        &path,
        Some(&token),
        Some(renamed_body.clone()),
        true,
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let renamed = json_body(response).await;
    assert_eq!(renamed["changed"], true);
    assert_eq!(renamed["asset"]["name"], "chat-renamed");
    assert_eq!(renamed["asset"]["definition"]["display_name"], "默认对话");
    assert_eq!(renamed["asset"]["definition"]["max_context_tokens"], 64000);

    let response = call(app.clone(), "GET", &path, Some(&token), None, false).await;
    assert_eq!(response.status(), StatusCode::OK);
    let detail = json_body(response).await;
    assert_eq!(detail["name"], "chat-renamed");
    assert_eq!(detail["definition"]["display_name"], "默认对话");
    let definition = detail["definition"]
        .as_object()
        .expect("model definition object");
    assert_eq!(definition.len(), 4);
    assert!(definition.get("capabilities").is_none());
    assert_eq!(definition["pricing"]["currency"], "CNY");
    assert_eq!(
        definition["pricing"]["output_micros_per_million_tokens"],
        8000000
    );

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
    let list = json_body(response).await;
    let listed = list["items"]
        .as_array()
        .expect("model items")
        .iter()
        .find(|item| item["id"] == model_id)
        .expect("renamed model in list");
    assert_eq!(listed["name"], "chat-renamed");
    assert_eq!(listed["display_name"], "默认对话");

    let response = call(
        app.clone(),
        "PUT",
        &path,
        Some(&token),
        Some(renamed_body),
        true,
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(json_body(response).await["changed"], false);

    let response = call(
        app.clone(),
        "PUT",
        &path,
        Some(&token),
        Some(json!({
            "name": "chat-renamed",
            "display_name": null,
            "max_context_tokens": 64000,
            "max_request_bytes": 1048576,
            "pricing": model_pricing()
        })),
        true,
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let cleared = json_body(response).await;
    assert_eq!(cleared["changed"], true);
    assert!(cleared["asset"]["definition"]["display_name"].is_null());

    let response = call(
        app.clone(),
        "PUT",
        &path,
        Some(&token),
        Some(json!({
            "name": "chat-other",
            "max_context_tokens": 64000,
            "max_request_bytes": 1048576,
            "pricing": model_pricing()
        })),
        true,
    )
    .await;
    assert_eq!(response.status(), StatusCode::CONFLICT);
    assert_eq!(
        json_body(response).await["error"]["code"],
        "asset_name_conflict"
    );

    for body in [
        json!({
            "name": "Chat Renamed",
            "max_context_tokens": 64000,
            "max_request_bytes": 1048576,
            "pricing": model_pricing()
        }),
        json!({
            "name": "chat-renamed",
            "display_name": "x".repeat(101),
            "max_context_tokens": 64000,
            "max_request_bytes": 1048576,
            "pricing": model_pricing()
        }),
    ] {
        let response = call(app.clone(), "PUT", &path, Some(&token), Some(body), true).await;
        assert_eq!(response.status(), StatusCode::BAD_REQUEST);
        assert_eq!(json_body(response).await["error"]["code"], "invalid_asset");
    }

    for body in [
        json!({"max_context_tokens": 64000, "max_request_bytes": 1048576,
            "pricing": model_pricing()}),
        json!({
            "name": "chat-renamed",
            "capabilities": ["text_chat"],
            "max_context_tokens": 64000,
            "max_request_bytes": 1048576,
            "pricing": model_pricing()
        }),
    ] {
        let response = call(app.clone(), "PUT", &path, Some(&token), Some(body), true).await;
        assert_eq!(response.status(), StatusCode::BAD_REQUEST);
        assert_eq!(json_body(response).await["error"]["code"], "invalid_body");
    }

    let mut renamed_provider = provider_request(&provider["asset"], "Primary Provider");
    renamed_provider["name"] = json!("renamed-provider");
    let response = call(
        app.clone(),
        "PUT",
        &format!("/api/admin/v1/providers/{provider_id}"),
        Some(&token),
        Some(renamed_provider),
        true,
    )
    .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert_eq!(json_body(response).await["error"]["code"], "invalid_body");

    let (viewer_state, viewer_token) = authenticated_asset_state(&["viewer"]).await;
    let response = call(
        build_router(viewer_state),
        "PUT",
        &path,
        Some(&viewer_token),
        Some(json!({
            "name": "chat-viewer",
            "max_context_tokens": 64000,
            "max_request_bytes": 1048576,
            "pricing": model_pricing()
        })),
        true,
    )
    .await;
    assert_eq!(response.status(), StatusCode::FORBIDDEN);
    assert_eq!(json_body(response).await["error"]["code"], "forbidden");

    let response = call(
        app,
        "GET",
        &format!("/api/admin/v1/models/{other_id}"),
        Some(&token),
        None,
        false,
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(json_body(response).await["name"], "chat-other");
}

#[tokio::test]
async fn group_routes_enforce_scope_priority_and_legacy_update_boundaries() {
    let (state, token) = authenticated_asset_state(&["platform_admin"]).await;
    let app = build_router(state);
    let model = create_model(&app, &token, "chat-default", 32000).await;
    let model_id = model["asset"]["id"].as_str().expect("model ID");
    let provider = create_provider(&app, &token, "primary").await;
    let provider_id = provider["asset"]["id"].as_str().expect("provider ID");
    let provider_model_id = provider["asset"]["definition"]["models"][0]["provider_model_id"]
        .as_str()
        .expect("provider model ID");
    let channel = create_channel(&app, &token, provider_id, provider_model_id, "primary").await;
    let channel_id = channel["asset"]["id"].as_str().expect("channel ID");
    let channel_model_id = channel["asset"]["definition"]["models"][0]["channel_model_id"]
        .as_str()
        .expect("channel model ID");
    let default_route = create_route(&app, &token, model_id, channel_id, channel_model_id, 1).await;
    let default_route_id = default_route["asset"]["id"].as_str().expect("route ID");

    let response = call(
        app.clone(),
        "PUT",
        &format!("/api/admin/v1/routes/{default_route_id}"),
        Some(&token),
        Some(json!({
            "model_id": model_id,
            "priority": 10,
            "candidates": [{
                "channel_id": channel_id,
                "channel_model_id": channel_model_id,
                "weight": 2
            }]
        })),
        true,
    )
    .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert_eq!(json_body(response).await["error"]["code"], "invalid_asset");

    let group_a = MCP_TEST_GROUP_ID.to_string();
    let response = create_scoped_route(
        &app,
        &token,
        "group-a",
        model_id,
        &group_a,
        100,
        channel_id,
        channel_model_id,
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let group_route = json_body(response).await;
    assert_eq!(group_route["asset"]["definition"]["group_id"], group_a);
    assert_eq!(group_route["asset"]["definition"]["priority"], 100);
    let group_route_id = group_route["asset"]["id"].as_str().expect("route ID");

    let response = call(
        app.clone(),
        "GET",
        &format!("/api/admin/v1/routes/{group_route_id}"),
        Some(&token),
        None,
        false,
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(json_body(response).await["route_group_name"], "mcp-test");

    let response = create_scoped_route(
        &app,
        &token,
        "duplicate-group",
        model_id,
        &group_a,
        101,
        channel_id,
        channel_model_id,
    )
    .await;
    assert_eq!(response.status(), StatusCode::CONFLICT);
    assert_eq!(json_body(response).await["error"]["code"], "asset_conflict");

    let response = create_scoped_route(
        &app,
        &token,
        "duplicate-priority",
        model_id,
        &ROUTE_TEST_GROUP_ID.to_string(),
        100,
        channel_id,
        channel_model_id,
    )
    .await;
    assert_eq!(response.status(), StatusCode::CONFLICT);
    assert_eq!(json_body(response).await["error"]["code"], "asset_conflict");

    let response = create_scoped_route(
        &app,
        &token,
        "unknown-group",
        model_id,
        "00000000-0000-0000-0000-000000009999",
        200,
        channel_id,
        channel_model_id,
    )
    .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert_eq!(json_body(response).await["error"]["code"], "invalid_asset");

    let response = create_scoped_route(
        &app,
        &token,
        "invalid-priority",
        model_id,
        &ROUTE_TEST_GROUP_ID.to_string(),
        0,
        channel_id,
        channel_model_id,
    )
    .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert_eq!(json_body(response).await["error"]["code"], "invalid_asset");

    let response = call(
        app.clone(),
        "GET",
        &format!("/api/admin/v1/routes?group_id={group_a}"),
        Some(&token),
        None,
        false,
    )
    .await;
    let page = json_body(response).await;
    assert_eq!(page["total"], 1);
    assert_eq!(page["items"][0]["route_group_name"], "mcp-test");
    assert_eq!(page["items"][0]["route_priority"], 100);

    let response = call(
        app.clone(),
        "PUT",
        &format!("/api/admin/v1/routes/{group_route_id}"),
        Some(&token),
        Some(json!({
            "model_id": model_id,
            "candidates": [{
                "channel_id": channel_id,
                "channel_model_id": channel_model_id,
                "weight": 2
            }]
        })),
        true,
    )
    .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert_eq!(json_body(response).await["error"]["code"], "invalid_asset");

    let response = call(
        app.clone(),
        "PUT",
        &format!("/api/admin/v1/routes/{group_route_id}"),
        Some(&token),
        Some(json!({
            "model_id": model_id,
            "group_id": null,
            "priority": null,
            "candidates": [{
                "channel_id": channel_id,
                "channel_model_id": channel_model_id,
                "weight": 2
            }]
        })),
        true,
    )
    .await;
    assert_eq!(response.status(), StatusCode::CONFLICT);
    assert_eq!(json_body(response).await["error"]["code"], "asset_conflict");

    let response = call(
        app.clone(),
        "PUT",
        &format!("/api/admin/v1/routes/{group_route_id}"),
        Some(&token),
        Some(json!({
            "model_id": model_id,
            "group_id": group_a,
            "priority": 90,
            "candidates": [{
                "channel_id": channel_id,
                "channel_model_id": channel_model_id,
                "weight": 2
            }]
        })),
        true,
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let updated = json_body(response).await;
    assert_eq!(updated["asset"]["definition"]["priority"], 90);
    assert_eq!(updated["asset"]["definition"]["candidates"][0]["weight"], 2);
}
