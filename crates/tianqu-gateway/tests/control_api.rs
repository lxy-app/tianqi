use axum::{Router, body::Body, http::Request, response::Response};
use tianqu_gateway::{router::build_router, state::AppState};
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

async fn json_body(response: Response) -> serde_json::Value {
    let body = axum::body::to_bytes(response.into_body(), 4096)
        .await
        .expect("response body should be readable");
    serde_json::from_slice(&body).expect("response should be JSON")
}

#[tokio::test]
async fn overview_returns_real_service_information_and_readiness() {
    let state = AppState::new();
    let response = get(build_router(state.clone()), "/api/admin/v1/overview").await;

    assert_eq!(response.status(), 200);
    let value = json_body(response).await;
    assert_eq!(value["service"], "tianqu-gateway");
    assert_eq!(value["version"], env!("CARGO_PKG_VERSION"));
    assert_eq!(value["status"], "engineering-baseline");
    assert_eq!(value["ready"], true);

    state.begin_shutdown();
    let response = get(build_router(state), "/api/admin/v1/overview").await;
    let value = json_body(response).await;
    assert_eq!(value["ready"], false);
}

#[tokio::test]
async fn unknown_control_routes_return_a_structured_not_found_error() {
    let response = get(
        build_router(AppState::new()),
        "/api/admin/v1/does-not-exist",
    )
    .await;

    assert_eq!(response.status(), 404);
    assert!(!response.headers()["x-request-id"].is_empty());
    let value = json_body(response).await;
    assert_eq!(value["error"]["code"], "not_found");
    assert_eq!(
        value["error"]["message"],
        "The requested admin API endpoint does not exist."
    );
}
