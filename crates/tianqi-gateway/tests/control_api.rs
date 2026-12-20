use axum::{
    Router,
    body::Body,
    http::{Request, StatusCode, header},
    response::Response,
};
use tianqi_gateway::{
    router::build_router,
    state::AppState,
    test_support::{authenticated_asset_state, authenticated_state},
};
use tower::ServiceExt;

async fn request(app: Router, method: &str, uri: &str, cookie: Option<&str>) -> Response {
    let mut request = Request::builder().method(method).uri(uri);
    if let Some(cookie) = cookie {
        request = request.header(header::COOKIE, format!("tianqi_session={cookie}"));
    }
    if method == "PUT" || method == "POST" {
        request = request
            .header(header::ORIGIN, "http://127.0.0.1:8080")
            .header(header::CONTENT_TYPE, "application/json");
    }
    let body = if method == "PUT" && uri.ends_with("/roles") {
        Body::from(r#"{"roles":[]}"#)
    } else if method == "PUT" {
        Body::from(r#"{"status":"disabled"}"#)
    } else {
        Body::empty()
    };
    app.oneshot(request.body(body).expect("request should be valid"))
        .await
        .expect("router should not fail")
}

async fn get(app: Router, uri: &str, cookie: Option<&str>) -> Response {
    request(app, "GET", uri, cookie).await
}

async fn get_with_cookie_header(app: Router, uri: &str, cookie: Option<&str>) -> Response {
    let mut request = Request::builder().uri(uri);
    if let Some(cookie) = cookie {
        request = request.header(header::COOKIE, cookie);
    }
    app.oneshot(
        request
            .body(Body::empty())
            .expect("request should be valid"),
    )
    .await
    .expect("router should not fail")
}

fn cookie_pair(response: &Response, name: &str) -> String {
    response
        .headers()
        .get_all(header::SET_COOKIE)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .filter_map(|value| value.split(';').next())
        .find(|pair| pair.starts_with(&format!("{name}=")))
        .expect("expected cookie should be present")
        .to_owned()
}

async fn json_body(response: Response) -> serde_json::Value {
    let body = axum::body::to_bytes(response.into_body(), 64 * 1024)
        .await
        .expect("response body should be readable");
    serde_json::from_slice(&body).expect("response should be JSON")
}

#[tokio::test]
async fn overview_requires_an_authenticated_management_role() {
    let response = get(
        build_router(AppState::new()),
        "/api/admin/v1/overview",
        None,
    )
    .await;
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
    assert_eq!(
        json_body(response).await["error"]["code"],
        "unauthenticated"
    );

    let (state, token) = authenticated_state(&[]);
    let response = get(build_router(state), "/api/admin/v1/overview", Some(&token)).await;
    assert_eq!(response.status(), StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn overview_returns_real_service_information_and_readiness() {
    let (state, token) = authenticated_asset_state(&["viewer"]).await;
    let response = get(
        build_router(state.clone()),
        "/api/admin/v1/overview",
        Some(&token),
    )
    .await;

    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(response.headers()[header::CACHE_CONTROL], "no-store");
    let value = json_body(response).await;
    assert_eq!(value["service"], "tianqi-gateway");
    assert_eq!(value["version"], env!("CARGO_PKG_VERSION"));
    assert_eq!(value["status"], "engineering-baseline");
    assert_eq!(value["ready"], true);

    state.begin_shutdown();
    let response = get(build_router(state), "/api/admin/v1/overview", Some(&token)).await;
    let value = json_body(response).await;
    assert_eq!(value["ready"], false);
}

#[tokio::test]
async fn unknown_control_routes_require_auth_before_returning_not_found() {
    let (state, token) = authenticated_state(&["viewer"]);
    let response = get(
        build_router(state),
        "/api/admin/v1/does-not-exist",
        Some(&token),
    )
    .await;

    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    assert!(!response.headers()["x-request-id"].is_empty());
    let value = json_body(response).await;
    assert_eq!(value["error"]["code"], "not_found");
}

#[tokio::test]
async fn user_administration_requires_platform_admin() {
    let (state, token) = authenticated_state(&["viewer"]);
    let response = get(build_router(state), "/api/admin/v1/users", Some(&token)).await;

    assert_eq!(response.status(), StatusCode::FORBIDDEN);
    assert_eq!(json_body(response).await["error"]["code"], "forbidden");
}

#[tokio::test]
async fn platform_admin_can_list_and_view_users() {
    let (state, token) = authenticated_state(&["platform_admin"]);
    let response = get(
        build_router(state),
        "/api/admin/v1/users?page=1&page_size=20&status=active",
        Some(&token),
    )
    .await;

    assert_eq!(response.status(), StatusCode::OK);
    let value = json_body(response).await;
    assert_eq!(value["total"], 1);
    assert_eq!(value["items"][0]["subject"], "test-subject");
    assert_eq!(value["items"][0]["roles"][0], "platform_admin");
}

#[tokio::test]
async fn last_platform_admin_cannot_be_demoted() {
    let (state, token) = authenticated_state(&["platform_admin"]);
    let response = request(
        build_router(state),
        "PUT",
        "/api/admin/v1/users/00000000-0000-0000-0000-000000001000/roles",
        Some(&token),
    )
    .await;

    assert_eq!(response.status(), StatusCode::CONFLICT);
    assert_eq!(
        json_body(response).await["error"]["code"],
        "last_platform_admin"
    );
}

#[tokio::test]
async fn cookie_authenticated_writes_require_verified_same_origin() {
    let (state, token) = authenticated_state(&["platform_admin"]);
    let app = build_router(state);
    let response = app
        .oneshot(
            Request::builder()
                .method("PUT")
                .uri("/api/admin/v1/users/00000000-0000-0000-0000-000000001000/roles")
                .header(header::COOKIE, format!("tianqi_session={token}"))
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from("{}"))
                .expect("request should be valid"),
        )
        .await
        .expect("router should not fail");

    assert_eq!(response.status(), StatusCode::FORBIDDEN);
    assert_eq!(json_body(response).await["error"]["code"], "csrf_rejected");
}

#[tokio::test]
async fn logout_revokes_the_server_side_session_and_clears_cookie() {
    let (state, token) = authenticated_state(&["platform_admin"]);
    let app = build_router(state);
    let response = request(app.clone(), "POST", "/auth/logout", Some(&token)).await;

    assert_eq!(response.status(), StatusCode::NO_CONTENT);
    let cookie = response.headers()[header::SET_COOKIE]
        .to_str()
        .expect("cookie should be visible ASCII");
    assert!(cookie.contains("HttpOnly"));
    assert!(cookie.contains("SameSite=Lax"));
    assert!(cookie.contains("Max-Age=0"));

    let response = get(app, "/api/admin/v1/overview", Some(&token)).await;
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn legacy_session_cookie_is_accepted_and_cleared_during_logout() {
    let (state, token) = authenticated_state(&["platform_admin"]);
    let app = build_router(state);
    let legacy_cookie = format!("tianqu_session={token}");
    let response = get_with_cookie_header(app.clone(), "/auth/session", Some(&legacy_cookie)).await;
    assert_eq!(response.status(), StatusCode::OK);

    let response = app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/auth/logout")
                .header(header::COOKIE, legacy_cookie)
                .header(header::ORIGIN, "http://127.0.0.1:8080")
                .body(Body::empty())
                .expect("request should be valid"),
        )
        .await
        .expect("router should not fail");
    assert_eq!(response.status(), StatusCode::NO_CONTENT);
    let cleared = response
        .headers()
        .get_all(header::SET_COOKIE)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .map(|value| value.split(';').next().expect("cookie pair"))
        .collect::<Vec<_>>();
    assert_eq!(cleared, ["tianqi_session=", "tianqu_session="]);
}

#[tokio::test]
async fn login_callback_is_bound_to_the_browser_that_started_it() {
    let (state, _) = authenticated_state(&["platform_admin"]);
    let app = build_router(state);
    let login = get(app.clone(), "/auth/login", None).await;
    assert_eq!(login.status(), StatusCode::TEMPORARY_REDIRECT);
    assert!(
        login.headers()[header::LOCATION]
            .to_str()
            .expect("location should be visible ASCII")
            .starts_with("https://dex.example.test/")
    );
    let login_cookie = cookie_pair(&login, "tianqi_login");

    let attacker_callback = get_with_cookie_header(
        app.clone(),
        "/auth/callback?code=valid-code&state=test-state-1",
        Some(&format!("tianqi_login={}", "b".repeat(43))),
    )
    .await;
    assert_eq!(attacker_callback.status(), StatusCode::UNAUTHORIZED);
    assert!(
        !attacker_callback
            .headers()
            .get_all(header::SET_COOKIE)
            .iter()
            .filter_map(|value| value.to_str().ok())
            .any(|value| value.starts_with("tianqi_session="))
    );

    let callback = get_with_cookie_header(
        app.clone(),
        "/auth/callback?code=valid-code&state=test-state-1",
        Some(&login_cookie),
    )
    .await;
    assert_eq!(callback.status(), StatusCode::SEE_OTHER);
    assert!(
        !callback
            .headers()
            .get_all(header::SET_COOKIE)
            .iter()
            .filter_map(|value| value.to_str().ok())
            .any(|value| value.starts_with("tianqi_login="))
    );
    let session_cookie = cookie_pair(&callback, "tianqi_session");
    let session = get_with_cookie_header(app, "/auth/session", Some(&session_cookie)).await;
    assert_eq!(session.status(), StatusCode::OK);
    assert_eq!(json_body(session).await["user"]["subject"], "test-subject");
}

#[tokio::test]
async fn concurrent_login_tabs_share_browser_binding_without_cancelling_each_other() {
    let (state, _) = authenticated_state(&["platform_admin"]);
    let app = build_router(state);
    let first_login = get(app.clone(), "/auth/login", None).await;
    let browser_cookie = cookie_pair(&first_login, "tianqi_login");
    let second_login =
        get_with_cookie_header(app.clone(), "/auth/login", Some(&browser_cookie)).await;
    assert_eq!(cookie_pair(&second_login, "tianqi_login"), browser_cookie);

    for state_value in ["test-state-1", "test-state-2"] {
        let callback = get_with_cookie_header(
            app.clone(),
            &format!("/auth/callback?code=valid-code&state={state_value}"),
            Some(&browser_cookie),
        )
        .await;
        assert_eq!(callback.status(), StatusCode::SEE_OTHER);
    }
}

#[tokio::test]
async fn non_ascii_return_targets_are_rejected_before_creating_a_session() {
    let (state, _) = authenticated_state(&["platform_admin"]);
    let response = get(
        build_router(state),
        "/auth/login?return_to=%2Fadmin%2Foverview%3Fquery%3D%E6%B5%8B%E8%AF%95",
        None,
    )
    .await;

    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
    assert!(response.headers().get(header::SET_COOKIE).is_none());
}

#[tokio::test]
async fn console_return_target_survives_the_oidc_callback() {
    let (state, _) = authenticated_state(&["platform_admin"]);
    let app = build_router(state);
    let login = get(
        app.clone(),
        "/auth/login?return_to=%2Fconsole%3Ftab%3Dmodels",
        None,
    )
    .await;
    assert_eq!(login.status(), StatusCode::TEMPORARY_REDIRECT);
    let login_cookie = cookie_pair(&login, "tianqi_login");

    let callback = get_with_cookie_header(
        app,
        "/auth/callback?code=valid-code&state=test-state-1",
        Some(&login_cookie),
    )
    .await;
    assert_eq!(callback.status(), StatusCode::SEE_OTHER);
    assert_eq!(callback.headers()[header::LOCATION], "/console?tab=models");
}

#[tokio::test]
async fn root_return_target_survives_the_oidc_callback() {
    let (state, _) = authenticated_state(&["platform_admin"]);
    let app = build_router(state);
    let login = get(app.clone(), "/auth/login?return_to=%2F", None).await;
    assert_eq!(login.status(), StatusCode::TEMPORARY_REDIRECT);
    let login_cookie = cookie_pair(&login, "tianqi_login");

    let callback = get_with_cookie_header(
        app,
        "/auth/callback?code=valid-code&state=test-state-1",
        Some(&login_cookie),
    )
    .await;
    assert_eq!(callback.status(), StatusCode::SEE_OTHER);
    assert_eq!(callback.headers()[header::LOCATION], "/");
}

#[tokio::test]
async fn logout_storage_failure_retains_cookie_for_retry() {
    let response = request(
        build_router(AppState::new()),
        "POST",
        "/auth/logout",
        Some(&"a".repeat(43)),
    )
    .await;

    assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
    assert!(response.headers().get(header::SET_COOKIE).is_none());
}

#[tokio::test]
async fn role_changes_revoke_existing_sessions() {
    let (state, token) = authenticated_state(&["platform_admin", "auditor"]);
    let app = build_router(state);
    let response = app
        .clone()
        .oneshot(
            Request::builder()
                .method("PUT")
                .uri("/api/admin/v1/users/00000000-0000-0000-0000-000000001000/roles")
                .header(header::COOKIE, format!("tianqi_session={token}"))
                .header(header::ORIGIN, "http://127.0.0.1:8080")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(r#"{"roles":["platform_admin"]}"#))
                .expect("request should be valid"),
        )
        .await
        .expect("router should not fail");
    assert_eq!(response.status(), StatusCode::OK);

    let response = get(app, "/api/admin/v1/overview", Some(&token)).await;
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn malformed_user_ids_and_extreme_pages_return_structured_bad_requests() {
    let (state, token) = authenticated_state(&["platform_admin"]);
    let app = build_router(state);
    let response = get(app.clone(), "/api/admin/v1/users/not-a-uuid", Some(&token)).await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert_eq!(json_body(response).await["error"]["code"], "invalid_path");

    let response = get(
        app,
        &format!("/api/admin/v1/users?page={}", u64::MAX),
        Some(&token),
    )
    .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert_eq!(json_body(response).await["error"]["code"], "invalid_query");
}

#[tokio::test]
async fn session_cookie_is_not_accepted_from_a_malformed_value() {
    let (state, _) = authenticated_state(&["platform_admin"]);
    let response = get(build_router(state), "/auth/session", Some("short")).await;

    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
}
