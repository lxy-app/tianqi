use axum::{
    Router,
    body::{Body, Bytes},
    http::{Request, StatusCode, header},
    response::Response,
};
use tianqu_gateway::{
    openapi::document,
    router::{build_router, build_router_with_docs},
    state::AppState,
    test_support::authenticated_state,
};
use tower::ServiceExt;

async fn get(app: Router, uri: &str) -> Response {
    get_with_cookie(app, uri, None).await
}

async fn get_with_cookie(app: Router, uri: &str, cookie: Option<&str>) -> Response {
    let mut request = Request::builder().uri(uri);
    if let Some(cookie) = cookie {
        request = request.header(header::COOKIE, format!("tianqu_session={cookie}"));
    }
    app.oneshot(
        request
            .body(Body::empty())
            .expect("request should be valid"),
    )
    .await
    .expect("router should not fail")
}

async fn body(response: Response) -> Bytes {
    axum::body::to_bytes(response.into_body(), 2 * 1024 * 1024)
        .await
        .expect("response body should be readable")
}

#[tokio::test]
async fn enabled_docs_serve_the_generated_openapi_document() {
    let (state, token) = authenticated_state(&["viewer"]);
    let app = build_router_with_docs(state, true);
    let response = get_with_cookie(app, "/api-docs/openapi.json", Some(&token)).await;

    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(response.headers()[header::CONTENT_TYPE], "application/json");
    let value: serde_json::Value =
        serde_json::from_slice(&body(response).await).expect("response should be JSON");
    let expected = serde_json::to_value(document()).expect("OpenAPI document should serialize");
    assert_eq!(value, expected);
}

#[tokio::test]
async fn enabled_docs_serve_swagger_ui() {
    let (state, token) = authenticated_state(&["viewer"]);
    let app = build_router_with_docs(state, true);

    let response = get_with_cookie(app.clone(), "/docs", Some(&token)).await;
    assert_eq!(response.status(), StatusCode::SEE_OTHER);
    assert_eq!(response.headers()[header::LOCATION], "/docs/");

    let response = get_with_cookie(app, "/docs/", Some(&token)).await;
    assert_eq!(response.status(), StatusCode::OK);
    let content_type = response.headers()[header::CONTENT_TYPE]
        .to_str()
        .expect("content type should be visible ASCII");
    assert!(content_type.starts_with("text/html"));
    let body = body(response).await;
    assert!(String::from_utf8_lossy(&body).contains("Swagger UI"));
}

#[tokio::test]
async fn enabled_docs_reject_anonymous_access() {
    let app = build_router_with_docs(AppState::new(), true);

    let response = get(app, "/api-docs/openapi.json").await;
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn docs_routes_are_not_mounted_when_disabled() {
    let app = build_router(AppState::new());

    let response = get(app.clone(), "/api-docs/openapi.json").await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    let response = get(app, "/docs/").await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
}

#[test]
fn exported_document_matches_the_runtime_contract() {
    let exported: serde_json::Value =
        serde_json::from_str(include_str!("../../../web/openapi.json"))
            .expect("exported OpenAPI document should be valid JSON; run make api-generate");
    let runtime = serde_json::to_value(document()).expect("OpenAPI document should serialize");

    assert_eq!(
        exported, runtime,
        "web/openapi.json is stale; run make api-generate"
    );

    let operation = &exported["paths"]["/api/admin/v1/overview"]["get"];
    assert_eq!(
        operation["responses"]["200"]["description"],
        "Service overview and readiness"
    );
    assert_eq!(
        operation["responses"]["200"]["content"]["application/json"]["schema"]["$ref"],
        "#/components/schemas/OverviewResponse"
    );
}
