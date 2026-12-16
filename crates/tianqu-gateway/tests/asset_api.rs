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

async fn transition(app: Router, resource: &str, id: &str, action: &str, token: &str) -> Response {
    transition_version(app, resource, id, action, token, 1).await
}

async fn transition_version(
    app: Router,
    resource: &str,
    id: &str,
    action: &str,
    token: &str,
    version: u64,
) -> Response {
    mutate(
        app,
        &format!("/api/admin/v1/{resource}/{id}/{action}"),
        token,
        json!({"version": version}),
    )
    .await
}

fn assert_directly_published(mutation: &Value, version: usize, release_version: u64) {
    assert_eq!(mutation["asset"]["current_version"], version as u64);
    assert_eq!(
        mutation["asset"]["versions"][version - 1]["state"],
        "published"
    );
    assert_eq!(mutation["release_version"], release_version);
    assert_eq!(mutation["changed"], true);

    let published = &mutation["asset"]["versions"][version - 1];
    assert!(published["published_by"].is_string());
    assert!(published["published_at"].is_string());
    assert_eq!(published["submitted_by"], Value::Null);
    assert_eq!(published["submitted_at"], Value::Null);
    assert_eq!(published["reviewed_by"], Value::Null);
    assert_eq!(published["reviewed_at"], Value::Null);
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
async fn provider_model_discovery_is_admin_only_versioned_and_read_only() {
    let (viewer_state, viewer_token) = authenticated_asset_state(&["viewer"]).await;
    let response = mutate(
        build_router(viewer_state),
        &format!(
            "/api/admin/v1/providers/{}/model-discovery",
            uuid::Uuid::new_v4()
        ),
        &viewer_token,
        json!({"connection_version": 1}),
    )
    .await;
    assert_eq!(response.status(), StatusCode::FORBIDDEN);

    let (state, token) = authenticated_asset_state(&["platform_admin"]).await;
    let app = build_router(state);
    let response = mutate(
        app.clone(),
        "/api/admin/v1/providers",
        &token,
        json!({
            "name": "primary",
            "protocol": "openai_compatible",
            "base_url": "https://provider.example.com",
            "credential_ref": "providers/primary",
            "models": []
        }),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let provider = json_body(response).await;
    let provider_id = provider["asset"]["id"].as_str().expect("provider ID");
    let discovery_path = format!("/api/admin/v1/providers/{provider_id}/model-discovery");

    let response = mutate(
        app.clone(),
        &discovery_path,
        &token,
        json!({
            "connection_version": 1,
            "base_url": "https://attacker.example.com",
            "api_key": "must-not-be-accepted"
        }),
    )
    .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert_eq!(json_body(response).await["error"]["code"], "invalid_body");

    let response = mutate(
        app.clone(),
        &discovery_path,
        &token,
        json!({"connection_version": 2}),
    )
    .await;
    assert_eq!(response.status(), StatusCode::CONFLICT);
    assert_eq!(
        json_body(response).await["error"]["code"],
        "provider_connection_changed"
    );

    let response = mutate(
        app.clone(),
        &discovery_path,
        &token,
        json!({"connection_version": 1}),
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
    assert_eq!(discovered["connection_version"], 1);
    assert_eq!(discovered["protocol"], "openai_compatible");
    assert_eq!(discovered["items"][0]["upstream_model"], "deepseek-flash");
    assert_eq!(discovered["items"][0]["display_name"], "DeepSeek Flash");
    assert_eq!(discovered["items"][0]["max_context_tokens"], 64000);
    assert_eq!(discovered["truncated"], false);
    assert!(discovered.get("credential").is_none());
    assert!(discovered.get("api_key").is_none());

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
    assert_eq!(unchanged["current_version"], 1);
    assert_eq!(unchanged["versions"].as_array().expect("versions").len(), 1);
    assert_eq!(
        unchanged["versions"][0]["definition"]["models"]
            .as_array()
            .expect("models")
            .len(),
        0
    );
}

#[tokio::test]
async fn created_model_provider_and_route_versions_reach_the_local_snapshot() {
    let (state, token) = authenticated_asset_state(&["platform_admin"]).await;
    let app = build_router(state.clone());
    let response = mutate(
        app.clone(),
        "/api/admin/v1/models",
        &token,
        json!({
            "name": "chat-default",
            "capabilities": ["text_chat"],
            "max_context_tokens": 32000,
            "max_request_bytes": 1048576
        }),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let model = json_body(response).await;
    let model_id = model["asset"]["id"].as_str().expect("model ID").to_owned();
    assert_directly_published(&model, 1, 1);

    let response = mutate(
        app.clone(),
        "/api/admin/v1/providers",
        &token,
        json!({
            "name": "primary",
            "display_name": "Primary Provider",
            "protocol": "anthropic_messages",
            "base_url": "https://provider.example.com",
            "credential_ref": "providers/primary",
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
    let provider = json_body(response).await;
    let provider_id = provider["asset"]["id"]
        .as_str()
        .expect("provider ID")
        .to_owned();
    let provider_model_id =
        provider["asset"]["versions"][0]["definition"]["models"][0]["provider_model_id"]
            .as_str()
            .expect("provider model ID")
            .to_owned();
    assert_directly_published(&provider, 1, 2);
    assert_eq!(
        provider["asset"]["versions"][0]["definition"]["display_name"],
        "Primary Provider"
    );
    assert!(
        provider["asset"]["versions"][0]["definition"]
            .get("credential")
            .is_none()
    );
    assert!(
        provider["asset"]["versions"][0]["definition"]["models"][0]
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
    assert_directly_published(&route, 1, 3);

    refresh_asset_snapshot(&state).await;
    let (selected, release) = snapshot_provider(&state, "chat-default").expect("active route");
    assert_eq!(selected.to_string(), provider_id);
    assert_eq!(release, 3);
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
    assert_eq!(snapshot["version"], 3);

    let response = call(
        app.clone(),
        "PUT",
        &format!("/api/admin/v1/models/{model_id}/draft"),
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
    assert_eq!(response.status(), StatusCode::OK);
    let updated = json_body(response).await;
    assert_directly_published(&updated, 2, 4);

    let response = call(
        app.clone(),
        "PUT",
        &format!("/api/admin/v1/providers/{provider_id}/draft"),
        Some(&token),
        Some(json!({
            "version": 1,
            "source_state": "published",
            "protocol": "anthropic_messages",
            "base_url": "https://provider.example.com",
            "credential_ref": "providers/secondary",
            "display_name": "Primary Provider v2",
            "models": [{
                "provider_model_id": provider_model_id,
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
        })),
        true,
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let updated = json_body(response).await;
    assert_directly_published(&updated, 2, 5);
    assert_eq!(updated["asset"]["versions"][0]["state"], "published");

    let response = call(
        app.clone(),
        "GET",
        &format!("/api/admin/v1/providers/{provider_id}/diff?from_version=1&to_version=2"),
        Some(&token),
        None,
        false,
    )
    .await;
    let diff = json_body(response).await;
    assert!(
        diff["changes"]
            .as_array()
            .expect("changes")
            .iter()
            .any(|change| {
                change["field"] == "credential_ref" && change["after"] == "providers/secondary"
            })
    );

    let response = call(
        app.clone(),
        "PUT",
        &format!("/api/admin/v1/routes/{route_id}/draft"),
        Some(&token),
        Some(json!({
            "version": 1,
            "source_state": "published",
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
    assert_directly_published(&updated, 2, 6);
    assert_eq!(
        updated["asset"]["versions"][1]["definition"]["candidates"][0]["weight"],
        3
    );

    let response =
        transition_version(app.clone(), "providers", &provider_id, "publish", &token, 2).await;
    assert_eq!(response.status(), StatusCode::OK);
    let repeated = json_body(response).await;
    assert_eq!(repeated["asset"]["current_version"], 2);
    assert_eq!(repeated["changed"], false);
    assert_eq!(repeated["release_version"], Value::Null);

    refresh_asset_snapshot(&state).await;
    let (selected, release) = snapshot_provider(&state, "chat-default").expect("updated route");
    assert_eq!(selected.to_string(), provider_id);
    assert_eq!(release, 6, "idempotent publish must not advance release");

    let response = call(
        app,
        "GET",
        "/api/admin/v1/providers?status=published",
        Some(&token),
        None,
        false,
    )
    .await;
    let providers = json_body(response).await;
    assert_eq!(providers["total"], 1);
    assert_eq!(providers["items"][0]["current_version"], 2);
    assert_eq!(providers["items"][0]["open_version"], Value::Null);
    assert_eq!(providers["items"][0]["open_state"], Value::Null);
    assert_eq!(providers["items"][0]["status"], "published");
}

#[tokio::test]
async fn removing_a_route_bound_provider_model_is_rejected_during_update() {
    let (state, token) = authenticated_asset_state(&["platform_admin"]).await;
    let app = build_router(state.clone());
    let response = mutate(
        app.clone(),
        "/api/admin/v1/models",
        &token,
        json!({
            "name": "chat-default",
            "capabilities": ["text_chat"],
            "max_context_tokens": 32000,
            "max_request_bytes": 1048576
        }),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let model = json_body(response).await;
    let model_id = model["asset"]["id"].as_str().expect("model ID").to_owned();
    assert_directly_published(&model, 1, 1);

    let response = mutate(
        app.clone(),
        "/api/admin/v1/providers",
        &token,
        json!({
            "name": "primary",
            "display_name": "Primary Provider",
            "protocol": "anthropic_messages",
            "base_url": "https://provider.example.com",
            "credential_ref": "providers/primary",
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
    let provider_id = provider["asset"]["id"]
        .as_str()
        .expect("provider ID")
        .to_owned();
    let provider_model_id =
        provider["asset"]["versions"][0]["definition"]["models"][0]["provider_model_id"]
            .as_str()
            .expect("provider model ID")
            .to_owned();
    assert_directly_published(&provider, 1, 2);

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
    assert_directly_published(&route, 1, 3);

    let response = call(
        app.clone(),
        "PUT",
        &format!("/api/admin/v1/providers/{provider_id}/draft"),
        Some(&token),
        Some(json!({
            "version": 1,
            "source_state": "published",
            "protocol": "anthropic_messages",
            "base_url": "https://provider.example.com",
            "credential_ref": "providers/primary",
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
        &format!("/api/admin/v1/routes/{route_id}/draft"),
        Some(&token),
        Some(json!({
            "version": 1,
            "source_state": "published",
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
    assert_eq!(provider["current_version"], 1);
    assert_eq!(provider["versions"].as_array().expect("versions").len(), 1);
    assert_eq!(
        provider["versions"][0]["definition"]["models"]
            .as_array()
            .expect("provider models")
            .len(),
        1
    );

    let response = call(
        app,
        "GET",
        &format!("/api/admin/v1/routes/{route_id}"),
        Some(&token),
        None,
        false,
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let route = json_body(response).await;
    assert_eq!(route["current_version"], 1);
    assert_eq!(route["versions"].as_array().expect("versions").len(), 1);
    assert_eq!(
        route["versions"][0]["definition"]["candidates"][0]["provider_model_id"],
        provider_model_id
    );

    refresh_asset_snapshot(&state).await;
    let (selected, release) = snapshot_provider(&state, "chat-default").expect("unchanged route");
    assert_eq!(selected.to_string(), provider_id);
    assert_eq!(release, 3, "failed updates must not advance release");
}

#[tokio::test]
async fn invalid_weights_and_versions_never_report_publication_success() {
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

    let response = mutate(
        app.clone(),
        "/api/admin/v1/models/00000000-0000-0000-0000-000000000001/publish",
        &token,
        json!({"version": 0}),
    )
    .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert_eq!(json_body(response).await["error"]["code"], "invalid_query");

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
        "failed creates must not leave drafts behind"
    );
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
            "credential_ref": "providers/openai-primary"
        }),
    )
    .await;

    assert_eq!(response.status(), StatusCode::OK);
    let provider = json_body(response).await;
    assert_directly_published(&provider, 1, 1);
    assert_eq!(
        provider["asset"]["versions"][0]["definition"]["protocol"],
        "openai_compatible"
    );
}

#[tokio::test]
async fn two_clients_editing_published_v1_cannot_create_v3_or_advance_release() {
    let (state, token) = authenticated_asset_state(&["platform_admin"]).await;
    let app = build_router(state.clone());
    let response = mutate(
        app.clone(),
        "/api/admin/v1/models",
        &token,
        json!({
            "name": "chat-default",
            "capabilities": ["text_chat"],
            "max_context_tokens": 32000,
            "max_request_bytes": 1048576
        }),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let model = json_body(response).await;
    let model_id = model["asset"]["id"].as_str().expect("model ID").to_owned();
    assert_directly_published(&model, 1, 1);
    let update_path = format!("/api/admin/v1/models/{model_id}/draft");

    let response = call(
        app.clone(),
        "PUT",
        &update_path,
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
    assert_eq!(response.status(), StatusCode::OK);
    let first_update = json_body(response).await;
    assert_directly_published(&first_update, 2, 2);

    let response = call(
        app.clone(),
        "PUT",
        &update_path,
        Some(&token),
        Some(json!({
            "version": 1,
            "source_state": "published",
            "capabilities": ["text_chat"],
            "max_context_tokens": 128000,
            "max_request_bytes": 1048576
        })),
        true,
    )
    .await;
    assert_eq!(response.status(), StatusCode::CONFLICT);
    assert_eq!(
        json_body(response).await["error"]["code"],
        "asset_version_conflict"
    );

    let response = call(
        app.clone(),
        "GET",
        &format!("/api/admin/v1/models/{model_id}"),
        Some(&token),
        None,
        false,
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let model = json_body(response).await;
    assert_eq!(model["current_version"], 2);
    assert_eq!(model["versions"].as_array().expect("versions").len(), 2);
    assert_eq!(
        model["versions"][1]["definition"]["max_context_tokens"],
        64000
    );

    refresh_asset_snapshot(&state).await;
    let response = call(
        app,
        "GET",
        "/api/admin/v1/asset-snapshot",
        Some(&token),
        None,
        false,
    )
    .await;
    let snapshot = json_body(response).await;
    assert_eq!(
        snapshot["version"], 2,
        "stale source must not create release 3"
    );
}

#[tokio::test]
async fn draft_updates_require_source_version_and_source_state() {
    let (state, token) = authenticated_asset_state(&["platform_admin"]).await;
    let app = build_router(state);
    let id = "00000000-0000-0000-0000-000000000001";
    let updates = [
        (
            "models",
            json!({
                "version": 1,
                "source_state": "published",
                "capabilities": ["text_chat"],
                "max_context_tokens": 32000,
                "max_request_bytes": 1048576
            }),
        ),
        (
            "providers",
            json!({
                "version": 1,
                "source_state": "published",
                "protocol": "anthropic_messages",
                "base_url": "https://provider.example.com",
                "credential_ref": "providers/primary"
            }),
        ),
        (
            "routes",
            json!({
                "version": 1,
                "source_state": "published",
                "model_id": id,
                "candidates": [{
                    "provider_id": "00000000-0000-0000-0000-000000000002",
                    "provider_model_id": "00000000-0000-0000-0000-000000000003",
                    "weight": 1
                }]
            }),
        ),
    ];

    for (resource, body) in updates {
        let path = format!("/api/admin/v1/{resource}/{id}/draft");
        let mut missing_version = body.clone();
        missing_version
            .as_object_mut()
            .expect("update object")
            .remove("version");
        let response = call(
            app.clone(),
            "PUT",
            &path,
            Some(&token),
            Some(missing_version),
            true,
        )
        .await;
        assert_eq!(response.status(), StatusCode::BAD_REQUEST, "{resource}");
        assert_eq!(
            json_body(response).await["error"]["code"],
            "invalid_body",
            "{resource} missing version"
        );

        let mut missing_source_state = body.clone();
        missing_source_state
            .as_object_mut()
            .expect("update object")
            .remove("source_state");
        let response = call(
            app.clone(),
            "PUT",
            &path,
            Some(&token),
            Some(missing_source_state),
            true,
        )
        .await;
        assert_eq!(response.status(), StatusCode::BAD_REQUEST, "{resource}");
        assert_eq!(
            json_body(response).await["error"]["code"],
            "invalid_body",
            "{resource} missing source_state"
        );

        let mut zero_version = body;
        zero_version["version"] = json!(0);
        assert_eq!(zero_version["source_state"], "published");
        let response = call(
            app.clone(),
            "PUT",
            &path,
            Some(&token),
            Some(zero_version),
            true,
        )
        .await;
        assert_eq!(response.status(), StatusCode::BAD_REQUEST, "{resource}");
        assert_eq!(
            json_body(response).await["error"]["code"],
            "invalid_query",
            "{resource} zero version"
        );
    }
}

#[tokio::test]
async fn retired_review_routes_return_json_not_found_for_authenticated_admins() {
    let (state, token) = authenticated_asset_state(&["platform_admin"]).await;
    let app = build_router(state);
    let id = "00000000-0000-0000-0000-000000000001";

    for resource in ["models", "providers", "routes"] {
        for action in ["review", "approve", "reject"] {
            let response = transition(app.clone(), resource, id, action, &token).await;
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
            "credential_ref": "providers/unsafe-create"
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
            "credential_ref": "providers/primary"
        }),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let provider = json_body(response).await;
    let provider_id = provider["asset"]["id"]
        .as_str()
        .expect("provider ID")
        .to_owned();
    assert_directly_published(&provider, 1, 1);

    let response = call(
        app.clone(),
        "PUT",
        &format!("/api/admin/v1/providers/{provider_id}/draft"),
        Some(&token),
        Some(json!({
            "version": 1,
            "source_state": "published",
            "protocol": "anthropic_messages",
            "base_url": "https://169.254.169.254/latest/meta-data",
            "credential_ref": "providers/primary",
            "display_name": "Unsafe update"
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
    assert_eq!(provider["current_version"], 1);
    assert_eq!(provider["versions"].as_array().expect("versions").len(), 1);
    assert_eq!(
        provider["versions"][0]["definition"]["base_url"],
        "https://provider.example.com/"
    );
}
