use axum::{
    Router,
    body::Body,
    http::{Request, StatusCode, header},
    response::Response,
};
use tianqu_gateway::{router::build_router, test_support::authenticated_governance_state};
use tower::ServiceExt as _;

const TEST_USER_ID: &str = "00000000-0000-0000-0000-000000001000";

async fn get(app: Router, uri: &str, token: Option<&str>) -> Response {
    let mut request = Request::builder().uri(uri);
    if let Some(token) = token {
        request = request.header(header::COOKIE, format!("tianqu_session={token}"));
    }
    app.oneshot(request.body(Body::empty()).expect("request"))
        .await
        .expect("router")
}

async fn put_policy(app: Router, uri: &str, token: &str, enabled: bool) -> Response {
    app.oneshot(
        Request::builder()
            .method("PUT")
            .uri(uri)
            .header(header::COOKIE, format!("tianqu_session={token}"))
            .header(header::ORIGIN, "http://127.0.0.1:8080")
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(format!(r#"{{"enabled":{enabled}}}"#)))
            .expect("request"),
    )
    .await
    .expect("router")
}

async fn json_body(response: Response) -> serde_json::Value {
    let body = axum::body::to_bytes(response.into_body(), 64 * 1024)
        .await
        .expect("response body");
    serde_json::from_slice(&body).expect("JSON response")
}

#[tokio::test]
async fn ordinary_user_can_list_only_authorized_enabled_models() {
    let (state, token) = authenticated_governance_state(&[]);
    let app = build_router(state);

    let response = get(app.clone(), "/api/me/v1/models", Some(&token)).await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(response.headers()[header::CACHE_CONTROL], "no-store");
    let value = json_body(response).await;
    let items = value["items"].as_array().expect("model items");
    assert_eq!(items.len(), 2);
    assert_eq!(items[0]["name"], "alpha-chat");
    assert_eq!(items[0]["display_name"], "Alpha Chat");
    assert_eq!(items[0]["max_context_tokens"], 32_000);
    assert_eq!(items[0]["max_request_bytes"], 262_144);
    assert_eq!(items[1]["name"], "zeta-chat");
    assert!(items[1]["display_name"].is_null());
    assert_eq!(items[1]["max_context_tokens"], 64_000);
    assert_eq!(items[1]["max_request_bytes"], 1_048_576);
    for item in items {
        assert_eq!(item.as_object().expect("model object").len(), 5);
        assert_eq!(item["pricing"]["currency"], "CNY");
        for field in [
            "id",
            "provider",
            "channel",
            "route",
            "base_url",
            "credential",
        ] {
            assert!(item.get(field).is_none(), "sensitive field leaked: {field}");
        }
    }
    let serialized = value.to_string();
    for filtered in ["ungranted-chat", "disabled-chat"] {
        assert!(!serialized.contains(filtered));
    }

    let response = get(app.clone(), "/api/me/v1/api-key-policy", Some(&token)).await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(
        json_body(response).await,
        serde_json::json!({"enabled": false})
    );

    let response = get(app, "/api/me/v1/models", None).await;
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn own_policy_is_tenant_or_user_while_admin_reads_raw_user_policy() {
    let (state, token) = authenticated_governance_state(&["platform_admin"]);
    let app = build_router(state);
    let own_path = "/api/me/v1/api-key-policy";
    let tenant_path = "/api/admin/v1/tenant/api-key-policy";
    let user_path = format!("/api/admin/v1/users/{TEST_USER_ID}/api-key-policy");

    let response = put_policy(app.clone(), tenant_path, &token, true).await;
    assert_eq!(response.status(), StatusCode::OK);
    let response = get(app.clone(), own_path, Some(&token)).await;
    assert_eq!(json_body(response).await["enabled"], true);
    let response = get(app.clone(), &user_path, Some(&token)).await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(json_body(response).await["enabled"], false);

    let response = put_policy(app.clone(), &user_path, &token, true).await;
    assert_eq!(response.status(), StatusCode::OK);
    let response = get(app.clone(), &user_path, Some(&token)).await;
    assert_eq!(json_body(response).await["enabled"], true);
    let response = put_policy(app.clone(), tenant_path, &token, false).await;
    assert_eq!(response.status(), StatusCode::OK);
    let response = get(app.clone(), own_path, Some(&token)).await;
    assert_eq!(json_body(response).await["enabled"], true);

    let response = put_policy(app, &user_path, &token, false).await;
    assert_eq!(response.status(), StatusCode::OK);
}

#[tokio::test]
async fn admin_user_policy_requires_platform_admin_and_unknown_user_is_not_found() {
    let admin_path = format!("/api/admin/v1/users/{TEST_USER_ID}/api-key-policy");
    let (state, token) = authenticated_governance_state(&[]);
    let response = get(build_router(state), &admin_path, Some(&token)).await;
    assert_eq!(response.status(), StatusCode::FORBIDDEN);

    let (state, token) = authenticated_governance_state(&["viewer"]);
    let response = get(build_router(state), &admin_path, Some(&token)).await;
    assert_eq!(response.status(), StatusCode::FORBIDDEN);

    let (state, token) = authenticated_governance_state(&["platform_admin"]);
    let app = build_router(state);
    let response = get(app.clone(), &admin_path, Some(&token)).await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(json_body(response).await["enabled"], false);

    let response = get(
        app.clone(),
        "/api/admin/v1/users/00000000-0000-0000-0000-000000000000/api-key-policy",
        Some(&token),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    assert_eq!(
        json_body(response).await["error"]["code"],
        "resource_not_found"
    );

    let response = get(
        app,
        "/api/admin/v1/users/not-a-uuid/api-key-policy",
        Some(&token),
    )
    .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert_eq!(json_body(response).await["error"]["code"], "invalid_path");
}
