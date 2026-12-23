use axum::{
    Router,
    body::Body,
    http::{Method, Request, StatusCode, header},
    response::Response,
};
use serde_json::{Value, json};
use tianqi_gateway::{router::build_router, test_support::authenticated_tenant_state};
use tower::ServiceExt as _;

const DEFAULT_TENANT_ID: &str = "00000000-0000-0000-0000-000000000001";
const UNKNOWN_TENANT_ID: &str = "00000000-0000-0000-0000-000000099999";
const TEST_ORIGIN: &str = "http://127.0.0.1:8080";

async fn get(app: Router, uri: &str, token: Option<&str>) -> Response {
    let mut builder = Request::builder().method(Method::GET).uri(uri);
    if let Some(token) = token {
        builder = builder.header(header::COOKIE, format!("tianqi_session={token}"));
    }
    app.oneshot(builder.body(Body::empty()).expect("request"))
        .await
        .expect("router")
}

async fn send(
    app: Router,
    method: Method,
    uri: &str,
    token: Option<&str>,
    body: Option<Value>,
) -> Response {
    let is_write = method != Method::GET && method != Method::HEAD;
    let mut builder = Request::builder().method(method).uri(uri);
    if let Some(token) = token {
        builder = builder.header(header::COOKIE, format!("tianqi_session={token}"));
    }
    if is_write {
        builder = builder.header(header::ORIGIN, TEST_ORIGIN);
    }
    let payload = match body {
        Some(value) => {
            builder = builder.header(header::CONTENT_TYPE, "application/json");
            Body::from(value.to_string())
        }
        None => Body::empty(),
    };
    app.oneshot(builder.body(payload).expect("request"))
        .await
        .expect("router")
}

async fn json_body(response: Response) -> Value {
    let bytes = axum::body::to_bytes(response.into_body(), 64 * 1024)
        .await
        .expect("response body");
    serde_json::from_slice(&bytes).expect("JSON response")
}

fn admin_app(roles: &[&str]) -> (Router, String) {
    let (state, token) = authenticated_tenant_state(roles);
    (build_router(state), token)
}

async fn create_tenant(app: Router, token: &str, slug: &str, name: &str) -> Value {
    let response = send(
        app,
        Method::POST,
        "/api/admin/v1/tenants",
        Some(token),
        Some(json!({"slug": slug, "name": name})),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let value = json_body(response).await;
    value["tenant"].clone()
}

async fn assert_error(response: Response, status: StatusCode, code: &str) {
    assert_eq!(response.status(), status);
    let value = json_body(response).await;
    assert_eq!(value["error"]["code"], json!(code));
}

#[tokio::test]
async fn anonymous_requests_get_401_and_viewer_auditor_get_403() {
    let (app, _token) = admin_app(&["platform_admin"]);
    assert_error(
        get(app.clone(), "/api/admin/v1/tenants", None).await,
        StatusCode::UNAUTHORIZED,
        "unauthenticated",
    )
    .await;
    assert_error(
        get(
            app.clone(),
            &format!("/api/admin/v1/tenants/{DEFAULT_TENANT_ID}"),
            None,
        )
        .await,
        StatusCode::UNAUTHORIZED,
        "unauthenticated",
    )
    .await;
    assert_error(
        send(
            app,
            Method::POST,
            "/api/admin/v1/tenants",
            None,
            Some(json!({"slug": "anon-tenant", "name": "Anonymous"})),
        )
        .await,
        StatusCode::UNAUTHORIZED,
        "unauthenticated",
    )
    .await;

    for role in ["viewer", "auditor"] {
        let (app, token) = admin_app(&[role]);
        assert_error(
            get(app.clone(), "/api/admin/v1/tenants", Some(&token)).await,
            StatusCode::FORBIDDEN,
            "forbidden",
        )
        .await;
        assert_error(
            get(
                app.clone(),
                &format!("/api/admin/v1/tenants/{DEFAULT_TENANT_ID}"),
                Some(&token),
            )
            .await,
            StatusCode::FORBIDDEN,
            "forbidden",
        )
        .await;
        assert_error(
            send(
                app.clone(),
                Method::POST,
                "/api/admin/v1/tenants",
                Some(&token),
                Some(json!({"slug": "forbidden-tenant", "name": "Forbidden"})),
            )
            .await,
            StatusCode::FORBIDDEN,
            "forbidden",
        )
        .await;
        assert_error(
            send(
                app,
                Method::POST,
                &format!("/api/admin/v1/tenants/{DEFAULT_TENANT_ID}/disable"),
                Some(&token),
                None,
            )
            .await,
            StatusCode::FORBIDDEN,
            "forbidden",
        )
        .await;
    }
}

#[tokio::test]
async fn write_without_same_origin_is_rejected_as_csrf() {
    let (app, token) = admin_app(&["platform_admin"]);
    let response = app
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/admin/v1/tenants")
                .header(header::COOKIE, format!("tianqi_session={token}"))
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    json!({"slug": "csrf-tenant", "name": "CSRF"}).to_string(),
                ))
                .expect("request"),
        )
        .await
        .expect("router");
    assert_error(response, StatusCode::FORBIDDEN, "csrf_rejected").await;
}

#[tokio::test]
async fn initial_list_and_detail_return_default_tenant_shape() {
    let (app, token) = admin_app(&["platform_admin"]);
    let response = get(app.clone(), "/api/admin/v1/tenants", Some(&token)).await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(response.headers()[header::CACHE_CONTROL], "no-store");
    let value = json_body(response).await;
    assert_eq!(value["page"], json!(1));
    assert_eq!(value["page_size"], json!(20));
    assert_eq!(value["total"], json!(1));
    let items = value["items"].as_array().expect("tenant items");
    assert_eq!(items.len(), 1);
    assert_default_tenant(&items[0]);

    let response = get(
        app,
        &format!("/api/admin/v1/tenants/{DEFAULT_TENANT_ID}"),
        Some(&token),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let detail = json_body(response).await;
    assert_default_tenant(&detail);
}

fn assert_default_tenant(value: &Value) {
    assert!(
        value.get("tenant").is_none(),
        "detail must be a bare tenant"
    );
    assert_eq!(value["id"], json!(DEFAULT_TENANT_ID));
    assert_eq!(value["slug"], "default");
    assert_eq!(value["name"], "default");
    assert!(value["description"].is_null());
    assert_eq!(value["status"], "active");
    assert_eq!(value["api_keys_enabled"], json!(false));
    assert_eq!(value["counts"]["user_count"], json!(1));
    assert_eq!(value["counts"]["active_user_count"], json!(1));
    assert!(value.get("user_count").is_none());
    assert!(value.get("created_at").is_some());
    assert!(value.get("updated_at").is_some());
    assert!(value["disabled_at"].is_null());
}

#[tokio::test]
async fn create_tenant_returns_200_checks_slug_conflict_and_invalid_tenant() {
    let (app, token) = admin_app(&["platform_admin"]);
    let created = create_tenant(app.clone(), &token, "research", "Research Team").await;
    assert_eq!(created["slug"], "research");
    assert_eq!(created["name"], "Research Team");
    assert_eq!(created["status"], "active");
    assert_eq!(created["api_keys_enabled"], json!(false));
    assert_eq!(created["counts"]["user_count"], json!(0));
    assert_eq!(created["counts"]["active_user_count"], json!(0));
    let created_id = created["id"].as_str().expect("tenant id string");
    assert_ne!(created_id, DEFAULT_TENANT_ID);

    assert_error(
        send(
            app.clone(),
            Method::POST,
            "/api/admin/v1/tenants",
            Some(&token),
            Some(json!({"slug": "research", "name": "Duplicate"})),
        )
        .await,
        StatusCode::CONFLICT,
        "tenant_slug_conflict",
    )
    .await;

    assert_error(
        send(
            app.clone(),
            Method::POST,
            "/api/admin/v1/tenants",
            Some(&token),
            Some(json!({"slug": "default", "name": "Duplicate Default"})),
        )
        .await,
        StatusCode::CONFLICT,
        "tenant_slug_conflict",
    )
    .await;

    for invalid in [
        json!({"slug": "INVALID_SLUG", "name": "Bad Slug"}),
        json!({"slug": "a", "name": "Too Short"}),
        json!({"slug": "valid-slug", "name": "   "}),
        json!({"slug": "bad\nslug", "name": "Control"}),
    ] {
        assert_error(
            send(
                app.clone(),
                Method::POST,
                "/api/admin/v1/tenants",
                Some(&token),
                Some(invalid),
            )
            .await,
            StatusCode::BAD_REQUEST,
            "invalid_tenant",
        )
        .await;
    }

    let response = get(app, "/api/admin/v1/tenants?query=research", Some(&token)).await;
    assert_eq!(response.status(), StatusCode::OK);
    let value = json_body(response).await;
    assert_eq!(value["total"], json!(1));
    assert_eq!(value["items"][0]["slug"], "research");
}

#[tokio::test]
async fn get_and_update_tenant_detail_use_confirmed_response_shapes() {
    let (app, token) = admin_app(&["platform_admin"]);
    let created = create_tenant(app.clone(), &token, "team-a", "Team A").await;
    let id = created["id"].as_str().expect("tenant id");

    let response = get(
        app.clone(),
        &format!("/api/admin/v1/tenants/{id}"),
        Some(&token),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let detail = json_body(response).await;
    assert!(detail.get("tenant").is_none());
    assert_eq!(detail["slug"], "team-a");
    assert_eq!(detail["name"], "Team A");

    let response = send(
        app.clone(),
        Method::PUT,
        &format!("/api/admin/v1/tenants/{id}"),
        Some(&token),
        Some(json!({"name": "  Team A Updated  ", "description": "updated description"})),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let updated = json_body(response).await;
    assert_eq!(updated["tenant"]["name"], "Team A Updated");
    assert_eq!(updated["tenant"]["description"], "updated description");
    assert_eq!(updated["tenant"]["slug"], "team-a");

    let response = get(
        app.clone(),
        &format!("/api/admin/v1/tenants/{id}"),
        Some(&token),
    )
    .await;
    assert_eq!(json_body(response).await["name"], "Team A Updated");

    assert_error(
        send(
            app.clone(),
            Method::PUT,
            &format!("/api/admin/v1/tenants/{id}"),
            Some(&token),
            Some(json!({"name": "   "})),
        )
        .await,
        StatusCode::BAD_REQUEST,
        "invalid_tenant",
    )
    .await;

    assert_error(
        send(
            app,
            Method::PUT,
            &format!("/api/admin/v1/tenants/{UNKNOWN_TENANT_ID}"),
            Some(&token),
            Some(json!({"name": "Unknown"})),
        )
        .await,
        StatusCode::NOT_FOUND,
        "tenant_not_found",
    )
    .await;
}

#[tokio::test]
async fn identity_bindings_lifecycle_duplicates_conflicts_and_delete_204() {
    let (app, token) = admin_app(&["platform_admin"]);
    let acme = create_tenant(app.clone(), &token, "acme", "Acme").await;
    let acme_id = acme["id"].as_str().expect("acme id");
    let bindings_path = format!("/api/admin/v1/tenants/{acme_id}/identity-bindings");

    let response = get(app.clone(), &bindings_path, Some(&token)).await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(json_body(response).await, json!({"items": []}));

    let response = send(
        app.clone(),
        Method::POST,
        &bindings_path,
        Some(&token),
        Some(json!({"issuer": "https://idp.example.test", "subject": "user-1"})),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let binding = json_body(response).await;
    assert!(binding.get("binding").is_none(), "binding must be bare");
    assert_eq!(binding["tenant_id"], json!(acme_id));
    assert_eq!(binding["issuer"], "https://idp.example.test");
    assert_eq!(binding["subject"], "user-1");
    let binding_id = binding["id"].as_str().expect("binding id").to_owned();

    let response = get(app.clone(), &bindings_path, Some(&token)).await;
    assert_eq!(response.status(), StatusCode::OK);
    let list = json_body(response).await;
    assert_eq!(list["items"].as_array().expect("binding items").len(), 1);
    assert_eq!(list["items"][0]["id"], json!(binding_id));

    assert_error(
        send(
            app.clone(),
            Method::POST,
            &bindings_path,
            Some(&token),
            Some(json!({"issuer": "https://idp.example.test", "subject": "user-1"})),
        )
        .await,
        StatusCode::CONFLICT,
        "identity_binding_conflict",
    )
    .await;

    // A user already belonging to `default` cannot be bound to another tenant.
    assert_error(
        send(
            app.clone(),
            Method::POST,
            &bindings_path,
            Some(&token),
            Some(json!({"issuer": "https://dex.example.test", "subject": "test-subject"})),
        )
        .await,
        StatusCode::CONFLICT,
        "identity_binding_conflict",
    )
    .await;

    assert_error(
        send(
            app.clone(),
            Method::POST,
            &bindings_path,
            Some(&token),
            Some(json!({"issuer": "   ", "subject": "user-2"})),
        )
        .await,
        StatusCode::BAD_REQUEST,
        "invalid_identity_binding",
    )
    .await;

    let delete_path = format!("{bindings_path}/{binding_id}");
    let response = send(
        app.clone(),
        Method::DELETE,
        &delete_path,
        Some(&token),
        None,
    )
    .await;
    assert_eq!(response.status(), StatusCode::NO_CONTENT);

    let response = get(app.clone(), &bindings_path, Some(&token)).await;
    assert_eq!(json_body(response).await, json!({"items": []}));

    let response = send(app, Method::DELETE, &delete_path, Some(&token), None).await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn empty_tenant_can_disable_and_enable_while_default_last_admin_is_protected() {
    let (app, token) = admin_app(&["platform_admin"]);
    let empty = create_tenant(app.clone(), &token, "sandbox", "Sandbox").await;
    let empty_id = empty["id"].as_str().expect("sandbox id");

    let response = send(
        app.clone(),
        Method::POST,
        &format!("/api/admin/v1/tenants/{empty_id}/disable"),
        Some(&token),
        None,
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let disabled = json_body(response).await;
    assert_eq!(disabled["tenant"]["status"], "disabled");
    assert!(disabled["tenant"]["disabled_at"].is_string());

    let response = send(
        app.clone(),
        Method::POST,
        &format!("/api/admin/v1/tenants/{empty_id}/enable"),
        Some(&token),
        None,
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let enabled = json_body(response).await;
    assert_eq!(enabled["tenant"]["status"], "active");
    assert!(enabled["tenant"]["disabled_at"].is_null());

    assert_error(
        send(
            app.clone(),
            Method::POST,
            &format!("/api/admin/v1/tenants/{DEFAULT_TENANT_ID}/disable"),
            Some(&token),
            None,
        )
        .await,
        StatusCode::CONFLICT,
        "last_platform_admin",
    )
    .await;

    // Failed last-admin disable must leave default active and the admin session usable.
    let response = get(
        app,
        &format!("/api/admin/v1/tenants/{DEFAULT_TENANT_ID}"),
        Some(&token),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(json_body(response).await["status"], "active");
}

#[tokio::test]
async fn unknown_tenant_operations_return_404() {
    let (app, token) = admin_app(&["platform_admin"]);
    let base = format!("/api/admin/v1/tenants/{UNKNOWN_TENANT_ID}");

    let response = get(app.clone(), &base, Some(&token)).await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);

    let response = send(
        app.clone(),
        Method::PUT,
        &base,
        Some(&token),
        Some(json!({"name": "Missing"})),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);

    for action in ["disable", "enable"] {
        let response = send(
            app.clone(),
            Method::POST,
            &format!("{base}/{action}"),
            Some(&token),
            None,
        )
        .await;
        assert_eq!(response.status(), StatusCode::NOT_FOUND);
    }

    let response = get(
        app.clone(),
        &format!("{base}/identity-bindings"),
        Some(&token),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);

    let response = send(
        app.clone(),
        Method::POST,
        &format!("{base}/identity-bindings"),
        Some(&token),
        Some(json!({"issuer": "https://idp.example.test", "subject": "missing-user"})),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);

    let response = send(
        app,
        Method::DELETE,
        &format!("{base}/identity-bindings/00000000-0000-0000-0000-00000000b001"),
        Some(&token),
        None,
    )
    .await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
}
