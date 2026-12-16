use axum::{Router, body::Body, http::Request, response::Response};
use tianqu_gateway::{
    router::build_router, state::AppState, test_support::authenticated_asset_state,
};
use tower::ServiceExt;

async fn get(app: Router, uri: &str) -> Response {
    app.oneshot(
        Request::builder()
            .uri(uri)
            .body(Body::empty())
            .expect("request should be valid"),
    )
    .await
    .expect("router should not fail")
}

#[tokio::test]
async fn service_info_identifies_the_engineering_baseline() {
    let response = get(build_router(AppState::new()), "/").await;

    assert_eq!(response.status(), 200);
    let body = axum::body::to_bytes(response.into_body(), 4096)
        .await
        .expect("response body should be readable");
    let value: serde_json::Value = serde_json::from_slice(&body).expect("response should be JSON");
    assert_eq!(value["service"], "tianqu-gateway");
    assert_eq!(value["status"], "engineering-baseline");
}

#[tokio::test]
async fn liveness_returns_ok() {
    let response = get(build_router(AppState::new()), "/healthz").await;

    assert_eq!(response.status(), 200);
    let body = axum::body::to_bytes(response.into_body(), 4096)
        .await
        .expect("response body should be readable");
    let value: serde_json::Value = serde_json::from_slice(&body).expect("response should be JSON");
    assert_eq!(value["status"], "ok");
}

#[tokio::test]
async fn readiness_requires_a_snapshot_and_tracks_shutdown() {
    let response = get(build_router(AppState::new()), "/readyz").await;
    assert_eq!(response.status(), 503, "no snapshot must fail closed");

    let (state, _) = authenticated_asset_state(&["viewer"]).await;
    let app = build_router(state.clone());
    let response = get(app, "/readyz").await;
    assert_eq!(response.status(), 200, "an empty complete release is valid");

    state.begin_shutdown();
    let response = get(build_router(state), "/readyz").await;
    assert_eq!(response.status(), 503);
    let body = axum::body::to_bytes(response.into_body(), 4096)
        .await
        .expect("response body should be readable");
    let value: serde_json::Value = serde_json::from_slice(&body).expect("response should be JSON");
    assert_eq!(value["status"], "not_ready");
}

#[tokio::test]
async fn responses_propagate_a_request_id() {
    let response = get(build_router(AppState::new()), "/healthz").await;
    let request_id = response
        .headers()
        .get("x-request-id")
        .expect("request ID should be present")
        .to_str()
        .expect("request ID should be visible ASCII");

    assert!(!request_id.is_empty());
}

#[tokio::test]
async fn unregistered_routes_are_not_proxied() {
    let response = get(build_router(AppState::new()), "/v1/chat/completions").await;

    assert_eq!(response.status(), 404);
}
