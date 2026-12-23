use axum::{
    Router,
    body::Body,
    http::{Request, StatusCode, header},
    response::Response,
};
use tianqi_gateway::{router::build_router, test_support::authenticated_governance_state};
use tower::ServiceExt as _;

const TEST_USER_ID: &str = "00000000-0000-0000-0000-000000001000";
const ALICE_ID: &str = "00000000-0000-0000-0000-000000001001";
const BOB_ID: &str = "00000000-0000-0000-0000-000000001002";
const IDP_GROUP_ID: &str = "00000000-0000-0000-0000-000000003001";
const LOCAL_MEMBER_GRANT_GROUP_ID: &str = "00000000-0000-0000-0000-000000003101";
const EMPTY_LOCAL_GROUP_ID: &str = "00000000-0000-0000-0000-000000003102";
const EXTERNAL_REF_GROUP_ID: &str = "00000000-0000-0000-0000-000000003103";
const UNKNOWN_GROUP_ID: &str = "00000000-0000-0000-0000-000000009999";
const ALPHA_MODEL_ID: &str = "00000000-0000-0000-0000-000000002001";
const ZETA_MODEL_ID: &str = "00000000-0000-0000-0000-000000002002";

async fn get(app: Router, uri: &str, token: Option<&str>) -> Response {
    let mut request = Request::builder().uri(uri);
    if let Some(token) = token {
        request = request.header(header::COOKIE, format!("tianqi_session={token}"));
    }
    app.oneshot(request.body(Body::empty()).expect("request"))
        .await
        .expect("router")
}

async fn send(
    app: Router,
    method: &str,
    uri: &str,
    token: Option<&str>,
    body: Option<serde_json::Value>,
) -> Response {
    let mut builder = Request::builder().method(method).uri(uri);
    if let Some(token) = token {
        builder = builder.header(header::COOKIE, format!("tianqi_session={token}"));
    }
    if method != "GET" {
        builder = builder.header(header::ORIGIN, "http://127.0.0.1:8080");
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

async fn put_policy(app: Router, uri: &str, token: &str, enabled: bool) -> Response {
    app.oneshot(
        Request::builder()
            .method("PUT")
            .uri(uri)
            .header(header::COOKIE, format!("tianqi_session={token}"))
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
async fn scoped_tenant_policy_uses_explicit_tenant_path_and_admin_role() {
    let tenant_path = "/api/admin/v1/tenants/00000000-0000-0000-0000-000000000002/api-key-policy";
    let (state, token) = authenticated_governance_state(&["viewer"]);
    let response = get(build_router(state), tenant_path, Some(&token)).await;
    assert_eq!(response.status(), StatusCode::FORBIDDEN);

    let (state, token) = authenticated_governance_state(&["platform_admin"]);
    let app = build_router(state);
    let response = get(app.clone(), tenant_path, Some(&token)).await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(json_body(response).await["enabled"], false);
    let response = put_policy(app.clone(), tenant_path, &token, true).await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(json_body(response).await["enabled"], true);

    let response = get(
        app,
        "/api/admin/v1/tenants/not-a-uuid/api-key-policy",
        Some(&token),
    )
    .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert_eq!(json_body(response).await["error"]["code"], "invalid_path");
}

#[tokio::test]
async fn group_list_and_create_accept_explicit_tenant_scope() {
    let (state, token) = authenticated_governance_state(&["platform_admin"]);
    let app = build_router(state);
    let tenant_id = "00000000-0000-0000-0000-000000000002";
    let response = get(
        app.clone(),
        &format!("/api/admin/v1/groups?tenant_id={tenant_id}"),
        Some(&token),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);

    let response = send(
        app,
        "POST",
        "/api/admin/v1/groups",
        Some(&token),
        Some(serde_json::json!({"name": "Scoped group", "tenant_id": tenant_id})),
    )
    .await;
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

#[tokio::test]
async fn usage_analytics_expose_utc8_buckets_and_enforce_reader_roles() {
    let (state, token) = authenticated_governance_state(&[]);
    let app = build_router(state);
    let range = "from=2026-12-01T00%3A00%3A00%2B08%3A00&to=2026-12-03T00%3A00%3A00%2B08%3A00";

    let response = get(
        app.clone(),
        &format!("/api/me/v1/usage/summary?{range}"),
        Some(&token),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let summary = json_body(response).await;
    assert_eq!(summary["range"]["timezone"], "Asia/Shanghai");
    assert_eq!(summary["range"]["from"], "2026-12-01T00:00:00+08:00");
    assert_eq!(summary["series"].as_array().expect("series").len(), 2);
    assert_eq!(summary["totals"]["calls"]["total"], 0);
    assert!(summary["totals"]["success_rate"].is_null());
    assert!(summary["by_model"].as_array().expect("models").is_empty());

    let response = get(
        app.clone(),
        "/api/me/v1/usage?status=not-a-status",
        Some(&token),
    )
    .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert_eq!(json_body(response).await["error"]["code"], "invalid_query");

    let response = get(
        app,
        "/api/me/v1/usage/summary?from=2026-12-01T00%3A00%3A00Z&to=2026-12-03T00%3A00%3A00Z",
        Some(&token),
    )
    .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert_eq!(json_body(response).await["error"]["code"], "invalid_query");

    let (state, token) = authenticated_governance_state(&["auditor"]);
    let app = build_router(state);
    let response = get(
        app.clone(),
        &format!("/api/admin/v1/usage/summary?{range}"),
        Some(&token),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let summary = json_body(response).await;
    assert!(summary.get("by_model").is_none());
    assert_eq!(summary["series"].as_array().expect("series").len(), 2);

    let response = get(
        app,
        &format!("/api/admin/v1/usage/breakdown?{range}&dimension=user&granularity=day"),
        Some(&token),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let breakdown = json_body(response).await;
    assert_eq!(breakdown["dimension"], "user");
    assert_eq!(breakdown["total"], 0);

    let (state, token) = authenticated_governance_state(&["viewer"]);
    let app = build_router(state);
    for path in [
        format!("/api/admin/v1/usage/summary?{range}"),
        format!("/api/admin/v1/usage/breakdown?{range}&dimension=model"),
    ] {
        let response = get(app.clone(), &path, Some(&token)).await;
        assert_eq!(response.status(), StatusCode::FORBIDDEN, "path: {path}");
    }
}

fn assert_group_shape(value: &serde_json::Value) {
    let object = value.as_object().expect("group object");
    assert_eq!(object.len(), 7, "unexpected group fields: {object:?}");
    for key in ["id", "name", "source", "created_at", "updated_at"] {
        assert!(value[key].is_string(), "missing string field {key}");
    }
    assert!(value["member_count"].is_u64());
    assert!(value["model_ids"].is_array());
}

#[tokio::test]
async fn group_list_and_model_grants_return_extended_fields_for_platform_admin_only() {
    let (state, token) = authenticated_governance_state(&["platform_admin"]);
    let app = build_router(state);

    let response = get(app.clone(), "/api/admin/v1/groups", Some(&token)).await;
    assert_eq!(response.status(), StatusCode::OK);
    let value = json_body(response).await;
    let items = value["items"].as_array().expect("group items");
    assert_eq!(items.len(), 5);
    for item in items {
        assert_group_shape(item);
    }
    let idp = items
        .iter()
        .find(|item| item["id"] == IDP_GROUP_ID)
        .expect("seeded IdP group");
    assert_eq!(idp["name"], "platform");
    assert_eq!(idp["source"], "idp");
    assert_eq!(idp["member_count"], 2);
    assert_eq!(idp["model_ids"], serde_json::json!([ALPHA_MODEL_ID]));

    let response = send(
        app.clone(),
        "PUT",
        &format!("/api/admin/v1/groups/{IDP_GROUP_ID}/model-grants"),
        Some(&token),
        Some(serde_json::json!({"model_ids": [ZETA_MODEL_ID, ALPHA_MODEL_ID, ALPHA_MODEL_ID]})),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let updated = json_body(response).await;
    assert_group_shape(&updated);
    assert_eq!(updated["source"], "idp");
    assert_eq!(updated["member_count"], 2);
    assert_eq!(
        updated["model_ids"],
        serde_json::json!([ALPHA_MODEL_ID, ZETA_MODEL_ID])
    );

    for roles in [&[][..], &["viewer"][..], &["auditor"][..]] {
        let (state, token) = authenticated_governance_state(roles);
        let app = build_router(state);
        assert_eq!(
            get(app.clone(), "/api/admin/v1/groups", Some(&token))
                .await
                .status(),
            StatusCode::FORBIDDEN
        );
        assert_eq!(
            send(
                app,
                "PUT",
                &format!("/api/admin/v1/groups/{IDP_GROUP_ID}/model-grants"),
                Some(&token),
                Some(serde_json::json!({"model_ids": []})),
            )
            .await
            .status(),
            StatusCode::FORBIDDEN
        );
    }
    assert_eq!(
        get(
            build_router((authenticated_governance_state(&["platform_admin"])).0),
            "/api/admin/v1/groups",
            None
        )
        .await
        .status(),
        StatusCode::UNAUTHORIZED
    );
}

#[tokio::test]
async fn local_group_create_rename_and_delete_enforce_source_and_reference_rules() {
    let (state, token) = authenticated_governance_state(&["platform_admin"]);
    let app = build_router(state);

    // Cross-source duplicate name is allowed (local vs IdP).
    let response = send(
        app.clone(),
        "POST",
        "/api/admin/v1/groups",
        Some(&token),
        Some(serde_json::json!({"name": "platform"})),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let cross_source = json_body(response).await;
    assert_group_shape(&cross_source);
    assert_eq!(cross_source["source"], "local");
    assert_ne!(cross_source["id"], IDP_GROUP_ID);

    // Same-source (local) duplicate name returns 409.
    let response = send(
        app.clone(),
        "POST",
        "/api/admin/v1/groups",
        Some(&token),
        Some(serde_json::json!({"name": "platform"})),
    )
    .await;
    assert_eq!(response.status(), StatusCode::CONFLICT);
    assert_eq!(
        json_body(response).await["error"]["code"],
        "resource_conflict"
    );

    for invalid_name in [
        "".to_owned(),
        "   ".to_owned(),
        "a".repeat(101),
        "研".repeat(34),
        "bad\nname".to_owned(),
        "bad\tname".to_owned(),
    ] {
        let response = send(
            app.clone(),
            "POST",
            "/api/admin/v1/groups",
            Some(&token),
            Some(serde_json::json!({"name": invalid_name})),
        )
        .await;
        assert_eq!(
            response.status(),
            StatusCode::BAD_REQUEST,
            "name: {invalid_name:?}"
        );
    }

    // Unknown body fields (such as a spoofed source) are rejected.
    let response = send(
        app.clone(),
        "POST",
        "/api/admin/v1/groups",
        Some(&token),
        Some(serde_json::json!({"name": "合法组名", "source": "idp"})),
    )
    .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);

    let response = send(
        app.clone(),
        "POST",
        "/api/admin/v1/groups",
        Some(&token),
        Some(serde_json::json!({"name": "  临时研发组  "})),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let created = json_body(response).await;
    assert_group_shape(&created);
    assert_eq!(created["name"], "临时研发组");
    assert_eq!(created["source"], "local");
    assert_eq!(created["member_count"], 0);
    assert_eq!(created["model_ids"], serde_json::json!([]));
    let group_id = created["id"].as_str().expect("group id").to_owned();
    let group_path = format!("/api/admin/v1/groups/{group_id}");

    let response = send(
        app.clone(),
        "PUT",
        &group_path,
        Some(&token),
        Some(serde_json::json!({"name": "  已改名研发组  "})),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let renamed = json_body(response).await;
    assert_group_shape(&renamed);
    assert_eq!(renamed["name"], "已改名研发组");
    assert_eq!(renamed["source"], "local");

    // Rename to an existing local name conflicts; rename to an IdP-only name is allowed.
    assert_eq!(
        send(
            app.clone(),
            "PUT",
            &group_path,
            Some(&token),
            Some(serde_json::json!({"name": "engineering"})),
        )
        .await
        .status(),
        StatusCode::OK
    );
    assert_eq!(
        send(
            app.clone(),
            "PUT",
            &group_path,
            Some(&token),
            Some(serde_json::json!({"name": "空本地组"})),
        )
        .await
        .status(),
        StatusCode::CONFLICT
    );
    assert_eq!(
        send(
            app.clone(),
            "PUT",
            &format!("/api/admin/v1/groups/{IDP_GROUP_ID}"),
            Some(&token),
            Some(serde_json::json!({"name": "不允许改 IdP 组"})),
        )
        .await
        .status(),
        StatusCode::CONFLICT
    );
    assert_eq!(
        send(
            app.clone(),
            "PUT",
            &format!("/api/admin/v1/groups/{UNKNOWN_GROUP_ID}"),
            Some(&token),
            Some(serde_json::json!({"name": "不存在"})),
        )
        .await
        .status(),
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        send(
            app.clone(),
            "PUT",
            "/api/admin/v1/groups/not-a-uuid",
            Some(&token),
            Some(serde_json::json!({"name": "无效 ID"})),
        )
        .await
        .status(),
        StatusCode::BAD_REQUEST
    );

    // IdP groups and referenced local groups cannot be deleted.
    for blocked_id in [
        IDP_GROUP_ID,
        LOCAL_MEMBER_GRANT_GROUP_ID,
        EXTERNAL_REF_GROUP_ID,
    ] {
        assert_eq!(
            send(
                app.clone(),
                "POST",
                &format!("/api/admin/v1/groups/{blocked_id}/delete"),
                Some(&token),
                None,
            )
            .await
            .status(),
            StatusCode::CONFLICT,
            "group: {blocked_id}"
        );
    }
    assert_eq!(
        send(
            app.clone(),
            "POST",
            &format!("/api/admin/v1/groups/{UNKNOWN_GROUP_ID}/delete"),
            Some(&token),
            None,
        )
        .await
        .status(),
        StatusCode::NOT_FOUND
    );

    // Empty local group deletes with 204, then reads as 404.
    let response = send(
        app.clone(),
        "POST",
        &format!("/api/admin/v1/groups/{group_id}/delete"),
        Some(&token),
        None,
    )
    .await;
    assert_eq!(response.status(), StatusCode::NO_CONTENT);
    assert_eq!(
        get(app.clone(), &format!("{group_path}/members"), Some(&token))
            .await
            .status(),
        StatusCode::NOT_FOUND
    );

    // Deletion still conflicts after clearing only members, until model grants are also cleared.
    assert_eq!(
        send(
            app.clone(),
            "PUT",
            &format!("/api/admin/v1/groups/{LOCAL_MEMBER_GRANT_GROUP_ID}/members"),
            Some(&token),
            Some(serde_json::json!({"user_ids": []})),
        )
        .await
        .status(),
        StatusCode::OK
    );
    assert_eq!(
        send(
            app.clone(),
            "POST",
            &format!("/api/admin/v1/groups/{LOCAL_MEMBER_GRANT_GROUP_ID}/delete"),
            Some(&token),
            None,
        )
        .await
        .status(),
        StatusCode::CONFLICT
    );
    assert_eq!(
        send(
            app.clone(),
            "PUT",
            &format!("/api/admin/v1/groups/{LOCAL_MEMBER_GRANT_GROUP_ID}/model-grants"),
            Some(&token),
            Some(serde_json::json!({"model_ids": []})),
        )
        .await
        .status(),
        StatusCode::OK
    );
    assert_eq!(
        send(
            app.clone(),
            "POST",
            &format!("/api/admin/v1/groups/{LOCAL_MEMBER_GRANT_GROUP_ID}/delete"),
            Some(&token),
            None,
        )
        .await
        .status(),
        StatusCode::NO_CONTENT
    );
}

#[tokio::test]
async fn group_members_support_pagination_search_and_local_full_replace() {
    let (state, token) = authenticated_governance_state(&["platform_admin"]);
    let app = build_router(state);

    // IdP members are readable.
    let response = get(
        app.clone(),
        &format!("/api/admin/v1/groups/{IDP_GROUP_ID}/members"),
        Some(&token),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let value = json_body(response).await;
    assert_eq!(value["page"], 1);
    assert_eq!(value["page_size"], 20);
    assert_eq!(value["total"], 2);
    let items = value["items"].as_array().expect("member items");
    assert_eq!(items.len(), 2);
    assert_eq!(items[0]["id"], ALICE_ID);
    assert_eq!(items[0]["display_name"], "Alice Chen");
    assert_eq!(items[0]["email"], "alice@example.test");
    assert_eq!(items[0]["status"], "active");
    assert_eq!(items[0].as_object().expect("member object").len(), 4);

    let response = get(
        app.clone(),
        &format!("/api/admin/v1/groups/{IDP_GROUP_ID}/members?query=alice"),
        Some(&token),
    )
    .await;
    assert_eq!(json_body(response).await["total"], 1);

    let response = get(
        app.clone(),
        &format!("/api/admin/v1/groups/{IDP_GROUP_ID}/members?page=2&page_size=1"),
        Some(&token),
    )
    .await;
    let value = json_body(response).await;
    assert_eq!(value["page"], 2);
    assert_eq!(value["page_size"], 1);
    assert_eq!(value["total"], 2);
    assert_eq!(value["items"].as_array().expect("items").len(), 1);
    assert_eq!(value["items"][0]["id"], TEST_USER_ID);

    for query in ["page=0", "page_size=0", "page_size=101", "page=abc"] {
        assert_eq!(
            get(
                app.clone(),
                &format!("/api/admin/v1/groups/{IDP_GROUP_ID}/members?{query}"),
                Some(&token),
            )
            .await
            .status(),
            StatusCode::BAD_REQUEST,
            "query: {query}"
        );
    }
    assert_eq!(
        get(
            app.clone(),
            &format!("/api/admin/v1/groups/{UNKNOWN_GROUP_ID}/members"),
            Some(&token),
        )
        .await
        .status(),
        StatusCode::NOT_FOUND
    );

    // Full replacement deduplicates user_ids and can include disabled users.
    let response = send(
        app.clone(),
        "PUT",
        &format!("/api/admin/v1/groups/{EMPTY_LOCAL_GROUP_ID}/members"),
        Some(&token),
        Some(serde_json::json!({"user_ids": [BOB_ID, ALICE_ID, BOB_ID]})),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let updated = json_body(response).await;
    assert_group_shape(&updated);
    assert_eq!(updated["member_count"], 2);

    let response = get(
        app.clone(),
        &format!("/api/admin/v1/groups/{EMPTY_LOCAL_GROUP_ID}/members"),
        Some(&token),
    )
    .await;
    let value = json_body(response).await;
    assert_eq!(value["total"], 2);
    assert_eq!(value["items"][0]["id"], ALICE_ID);
    assert_eq!(value["items"][1]["id"], BOB_ID);
    assert_eq!(value["items"][1]["status"], "disabled");

    // Clearing with an empty array succeeds.
    let response = send(
        app.clone(),
        "PUT",
        &format!("/api/admin/v1/groups/{EMPTY_LOCAL_GROUP_ID}/members"),
        Some(&token),
        Some(serde_json::json!({"user_ids": []})),
    )
    .await;
    assert_eq!(json_body(response).await["member_count"], 0);

    // IdP member writes conflict; unknown/nil/invalid/too many users return 400.
    assert_eq!(
        send(
            app.clone(),
            "PUT",
            &format!("/api/admin/v1/groups/{IDP_GROUP_ID}/members"),
            Some(&token),
            Some(serde_json::json!({"user_ids": [ALICE_ID]})),
        )
        .await
        .status(),
        StatusCode::CONFLICT
    );
    let over_limit = serde_json::Value::Array(
        (1..=1001)
            .map(|value| serde_json::json!(format!("00000000-0000-0000-0000-{value:012x}")))
            .collect(),
    );
    for body in [
        serde_json::json!({"user_ids": ["00000000-0000-0000-0000-00000000dead"]}),
        serde_json::json!({"user_ids": ["00000000-0000-0000-0000-000000000000"]}),
        serde_json::json!({"user_ids": ["not-a-uuid"]}),
        serde_json::json!({"user_ids": null}),
        serde_json::json!({}),
    ] {
        assert_eq!(
            send(
                app.clone(),
                "PUT",
                &format!("/api/admin/v1/groups/{EMPTY_LOCAL_GROUP_ID}/members"),
                Some(&token),
                Some(body),
            )
            .await
            .status(),
            StatusCode::BAD_REQUEST
        );
    }
    assert_eq!(
        send(
            app.clone(),
            "PUT",
            &format!("/api/admin/v1/groups/{EMPTY_LOCAL_GROUP_ID}/members"),
            Some(&token),
            Some(serde_json::json!({"user_ids": over_limit})),
        )
        .await
        .status(),
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        send(
            app.clone(),
            "PUT",
            &format!("/api/admin/v1/groups/{UNKNOWN_GROUP_ID}/members"),
            Some(&token),
            Some(serde_json::json!({"user_ids": [ALICE_ID]})),
        )
        .await
        .status(),
        StatusCode::NOT_FOUND
    );
}

#[tokio::test]
async fn group_management_endpoints_enforce_auth_roles_and_same_origin() {
    let local_members = format!("/api/admin/v1/groups/{EMPTY_LOCAL_GROUP_ID}/members");
    let local_path = format!("/api/admin/v1/groups/{EMPTY_LOCAL_GROUP_ID}");
    let local_delete = format!("/api/admin/v1/groups/{EMPTY_LOCAL_GROUP_ID}/delete");

    for (method, path, body) in [
        ("GET", "/api/admin/v1/groups".to_owned(), None),
        (
            "POST",
            "/api/admin/v1/groups".to_owned(),
            Some(serde_json::json!({"name": "鉴权测试组"})),
        ),
        (
            "PUT",
            local_path.clone(),
            Some(serde_json::json!({"name": "改名"})),
        ),
        ("POST", local_delete.clone(), None),
        ("GET", local_members.clone(), None),
        (
            "PUT",
            local_members.clone(),
            Some(serde_json::json!({"user_ids": [ALICE_ID]})),
        ),
    ] {
        // Unauthenticated callers receive 401 (with valid Origin on writes).
        assert_eq!(
            send(
                build_router(authenticated_governance_state(&["platform_admin"]).0),
                method,
                &path,
                None,
                body.clone(),
            )
            .await
            .status(),
            StatusCode::UNAUTHORIZED,
            "unauthenticated {method} {path}"
        );

        for roles in [&[][..], &["viewer"][..], &["auditor"][..]] {
            let (state, token) = authenticated_governance_state(roles);
            assert_eq!(
                send(
                    build_router(state),
                    method,
                    &path,
                    Some(&token),
                    body.clone()
                )
                .await
                .status(),
                StatusCode::FORBIDDEN,
                "role {roles:?} {method} {path}"
            );
        }
    }

    // Writes without exact same-origin Origin are rejected before touching groups.
    let (state, token) = authenticated_governance_state(&["platform_admin"]);
    let app = build_router(state);
    let no_origin = app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/admin/v1/groups")
                .header(header::COOKIE, format!("tianqi_session={token}"))
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(r#"{"name":"跨站请求"}"#))
                .expect("request"),
        )
        .await
        .expect("router");
    assert_eq!(no_origin.status(), StatusCode::FORBIDDEN);
    assert_eq!(json_body(no_origin).await["error"]["code"], "csrf_rejected");
}
