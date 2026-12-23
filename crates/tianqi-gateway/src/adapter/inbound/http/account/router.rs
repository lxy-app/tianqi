use axum::{
    Router, middleware,
    routing::{get, post},
};

use super::handler;
use crate::{
    adapter::inbound::http::auth::middleware::{authenticate_user, no_store},
    state::AppState,
};

pub fn router(state: AppState) -> Router<AppState> {
    Router::new()
        .route("/models", get(handler::list_account_models))
        .route("/api-key-policy", get(handler::get_api_key_policy))
        .route(
            "/api-key-route-groups",
            get(handler::list_api_key_route_groups),
        )
        .route(
            "/api-keys",
            get(handler::list_api_keys).post(handler::create_api_key),
        )
        .route("/api-keys/{id}/revoke", post(handler::revoke_api_key))
        .route("/quota", get(handler::get_quota))
        .route("/usage", get(handler::list_usage))
        .route("/usage/summary", get(handler::get_account_usage_summary))
        .layer(middleware::from_fn_with_state(state, authenticate_user))
        .layer(middleware::from_fn(no_store))
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use async_trait::async_trait;
    use axum::{
        Router,
        body::Body,
        http::{HeaderMap, Request, StatusCode, header},
    };
    use time::OffsetDateTime;
    use tower::ServiceExt as _;
    use uuid::Uuid;

    use crate::{
        application::llm::{
            ApiKeyRouteGroupStatus, ApiKeyRouteGroupView, ApiKeyService, ApiKeyStore, ApiKeyView,
            LlmError, NewApiKey,
        },
        test_support::authenticated_governance_state,
    };

    const TEST_USER_ID: Uuid = Uuid::from_u128(0x1000);
    const TEST_ORIGIN: &str = "http://127.0.0.1:8080";

    #[derive(Default)]
    struct AccountApiKeyFake {
        groups: Vec<(ApiKeyRouteGroupView, ApiKeyRouteGroupStatus)>,
        listed: Vec<ApiKeyView>,
        route_group_queries: Mutex<Vec<Uuid>>,
        created: Mutex<Vec<NewApiKey>>,
    }

    #[async_trait]
    impl ApiKeyStore for AccountApiKeyFake {
        async fn list_api_keys(&self, user_id: Uuid) -> Result<Vec<ApiKeyView>, LlmError> {
            if user_id == TEST_USER_ID {
                Ok(self.listed.clone())
            } else {
                Ok(Vec::new())
            }
        }

        async fn available_route_groups(
            &self,
            user_id: Uuid,
        ) -> Result<Vec<ApiKeyRouteGroupView>, LlmError> {
            self.route_group_queries
                .lock()
                .expect("route group queries mutex")
                .push(user_id);
            if user_id == TEST_USER_ID {
                Ok(self.groups.iter().map(|(group, _)| group.clone()).collect())
            } else {
                Ok(Vec::new())
            }
        }

        async fn create_api_key(&self, key: NewApiKey) -> Result<ApiKeyView, LlmError> {
            self.created
                .lock()
                .expect("created keys mutex")
                .push(key.clone());
            let selected = match key.route_group_id {
                Some(group_id) => {
                    let Some((group, status)) =
                        self.groups.iter().find(|(group, _)| group.id == group_id)
                    else {
                        return Err(LlmError::Forbidden);
                    };
                    Some((group.clone(), *status))
                }
                None => None,
            };
            let (route_group, route_group_status) = selected
                .map(|(group, status)| (Some(group), Some(status)))
                .unwrap_or((None, None));
            Ok(ApiKeyView {
                id: Uuid::new_v4(),
                label: key.label,
                prefix: key.prefix,
                created_at: key.created_at,
                expires_at: key.expires_at,
                last_used_at: None,
                revoked_at: None,
                route_group,
                route_group_status,
            })
        }

        async fn revoke_api_key(&self, _: Uuid, _: Uuid, _: String) -> Result<bool, LlmError> {
            Ok(true)
        }
    }

    fn account_app(store: Arc<AccountApiKeyFake>) -> (Router, String) {
        let (state, token) = authenticated_governance_state(&[]);
        let mut services = state.llm().expect("llm services").clone();
        services.api_keys = ApiKeyService::new(store);
        let state = state.with_llm_services(services);
        (crate::router::build_router(state), token)
    }

    async fn get(app: &Router, uri: &str, token: Option<&str>) -> (StatusCode, HeaderMap, String) {
        let mut request = Request::builder().uri(uri);
        if let Some(token) = token {
            request = request.header(header::COOKIE, format!("tianqi_session={token}"));
        }
        let response = app
            .clone()
            .oneshot(request.body(Body::empty()).expect("GET request"))
            .await
            .expect("router response");
        let status = response.status();
        let headers = response.headers().clone();
        let body = axum::body::to_bytes(response.into_body(), 1024 * 1024)
            .await
            .expect("response body");
        (
            status,
            headers,
            String::from_utf8(body.to_vec()).expect("UTF-8 body"),
        )
    }

    async fn post(
        app: &Router,
        uri: &str,
        token: &str,
        body: &str,
        origin: bool,
        request_id: &str,
    ) -> (StatusCode, String) {
        let mut request = Request::builder()
            .method("POST")
            .uri(uri)
            .header(header::COOKIE, format!("tianqi_session={token}"))
            .header(header::CONTENT_TYPE, "application/json")
            .header("x-request-id", request_id);
        if origin {
            request = request.header(header::ORIGIN, TEST_ORIGIN);
        }
        let response = app
            .clone()
            .oneshot(
                request
                    .body(Body::from(body.to_owned()))
                    .expect("POST request"),
            )
            .await
            .expect("router response");
        let status = response.status();
        let body = axum::body::to_bytes(response.into_body(), 1024 * 1024)
            .await
            .expect("response body");
        (
            status,
            String::from_utf8(body.to_vec()).expect("UTF-8 body"),
        )
    }

    fn assert_no_hash_fields(value: &serde_json::Value) {
        match value {
            serde_json::Value::Object(map) => {
                assert!(map.get("hash").is_none(), "hash field leaked: {value}");
                assert!(
                    map.get("token_hash").is_none(),
                    "token_hash leaked: {value}"
                );
                for child in map.values() {
                    assert_no_hash_fields(child);
                }
            }
            serde_json::Value::Array(items) => {
                for item in items {
                    assert_no_hash_fields(item);
                }
            }
            _ => {}
        }
    }

    fn hex(bytes: &[u8]) -> String {
        bytes.iter().map(|byte| format!("{byte:02x}")).collect()
    }

    #[tokio::test]
    async fn route_groups_endpoint_requires_active_session_and_returns_current_groups() {
        let alpha_id = Uuid::from_u128(0x6101);
        let beta_id = Uuid::from_u128(0x6102);
        let store = Arc::new(AccountApiKeyFake {
            groups: vec![
                (
                    ApiKeyRouteGroupView {
                        id: alpha_id,
                        name: "Alpha 组".to_owned(),
                    },
                    ApiKeyRouteGroupStatus::Active,
                ),
                (
                    ApiKeyRouteGroupView {
                        id: beta_id,
                        name: "Beta 组".to_owned(),
                    },
                    ApiKeyRouteGroupStatus::NoModelGrants,
                ),
            ],
            ..AccountApiKeyFake::default()
        });
        let (app, token) = account_app(store.clone());

        let (status, headers, _) = get(&app, "/api/me/v1/api-key-route-groups", None).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
        assert_eq!(headers[header::CACHE_CONTROL], "no-store");

        let (status, headers, body) =
            get(&app, "/api/me/v1/api-key-route-groups", Some(&token)).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(headers[header::CACHE_CONTROL], "no-store");
        let value: serde_json::Value = serde_json::from_str(&body).expect("JSON body");
        assert_eq!(
            value,
            serde_json::json!({
                "items": [
                    {"id": alpha_id.to_string(), "name": "Alpha 组"},
                    {"id": beta_id.to_string(), "name": "Beta 组"}
                ]
            })
        );
        for item in value["items"].as_array().expect("items") {
            assert_eq!(item.as_object().expect("group item").len(), 2);
        }
        assert_eq!(
            *store
                .route_group_queries
                .lock()
                .expect("route group queries mutex"),
            vec![TEST_USER_ID]
        );
    }

    #[tokio::test]
    async fn create_and_list_api_keys_support_route_groups_without_leaking_secrets() {
        let alpha_id = Uuid::from_u128(0x6201);
        let no_grants_id = Uuid::from_u128(0x6202);
        let revoked_group_id = Uuid::from_u128(0x6299);
        let created_at = OffsetDateTime::now_utc();
        let listed = vec![
            ApiKeyView {
                id: Uuid::from_u128(0x7101),
                label: "unbound".to_owned(),
                prefix: "tq_sk_unbnd".to_owned(),
                created_at,
                expires_at: None,
                last_used_at: None,
                revoked_at: None,
                route_group: None,
                route_group_status: None,
            },
            ApiKeyView {
                id: Uuid::from_u128(0x7102),
                label: "active".to_owned(),
                prefix: "tq_sk_actve".to_owned(),
                created_at,
                expires_at: None,
                last_used_at: None,
                revoked_at: None,
                route_group: Some(ApiKeyRouteGroupView {
                    id: alpha_id,
                    name: "Alpha".to_owned(),
                }),
                route_group_status: Some(ApiKeyRouteGroupStatus::Active),
            },
            ApiKeyView {
                id: Uuid::from_u128(0x7103),
                label: "no grants".to_owned(),
                prefix: "tq_sk_nogrt".to_owned(),
                created_at,
                expires_at: None,
                last_used_at: None,
                revoked_at: None,
                route_group: Some(ApiKeyRouteGroupView {
                    id: no_grants_id,
                    name: "No Grants".to_owned(),
                }),
                route_group_status: Some(ApiKeyRouteGroupStatus::NoModelGrants),
            },
            ApiKeyView {
                id: Uuid::from_u128(0x7104),
                label: "revoked group".to_owned(),
                prefix: "tq_sk_revkd".to_owned(),
                created_at,
                expires_at: None,
                last_used_at: None,
                revoked_at: None,
                route_group: Some(ApiKeyRouteGroupView {
                    id: revoked_group_id,
                    name: "Former Group".to_owned(),
                }),
                route_group_status: Some(ApiKeyRouteGroupStatus::MembershipRevoked),
            },
        ];
        let store = Arc::new(AccountApiKeyFake {
            groups: vec![
                (
                    ApiKeyRouteGroupView {
                        id: alpha_id,
                        name: "Alpha".to_owned(),
                    },
                    ApiKeyRouteGroupStatus::Active,
                ),
                (
                    ApiKeyRouteGroupView {
                        id: no_grants_id,
                        name: "No Grants".to_owned(),
                    },
                    ApiKeyRouteGroupStatus::NoModelGrants,
                ),
            ],
            listed,
            ..AccountApiKeyFake::default()
        });
        let (app, token) = account_app(store.clone());

        let (status, legacy_body) = post(
            &app,
            "/api/me/v1/api-keys",
            &token,
            r#"{"label":"legacy key"}"#,
            true,
            "req-legacy",
        )
        .await;
        assert_eq!(status, StatusCode::OK, "body: {legacy_body}");
        let legacy: serde_json::Value =
            serde_json::from_str(&legacy_body).expect("legacy create JSON");
        assert!(legacy["api_key"]["route_group_id"].is_null());
        assert!(legacy["api_key"]["route_group_name"].is_null());
        assert!(legacy["api_key"]["route_group_status"].is_null());
        assert_no_hash_fields(&legacy);
        let legacy_secret = legacy["secret"].as_str().expect("legacy secret");
        assert!(legacy_secret.starts_with("tq_sk_"));
        assert_eq!(legacy_body.matches(legacy_secret).count(), 1);

        let (status, bound_body) = post(
            &app,
            "/api/me/v1/api-keys",
            &token,
            &format!(r#"{{"label":"bound","route_group_id":"{alpha_id}"}}"#),
            true,
            "req-bound-alpha",
        )
        .await;
        assert_eq!(status, StatusCode::OK, "body: {bound_body}");
        let bound: serde_json::Value =
            serde_json::from_str(&bound_body).expect("bound create JSON");
        assert_eq!(bound["api_key"]["route_group_id"], alpha_id.to_string());
        assert_eq!(bound["api_key"]["route_group_name"], "Alpha");
        assert_eq!(bound["api_key"]["route_group_status"], "active");
        assert_no_hash_fields(&bound);
        let bound_secret = bound["secret"].as_str().expect("bound secret");
        assert_ne!(bound_secret, legacy_secret);
        assert_eq!(bound_body.matches(bound_secret).count(), 1);

        let (status, no_grants_body) = post(
            &app,
            "/api/me/v1/api-keys",
            &token,
            &format!(r#"{{"label":"no grants","route_group_id":"{no_grants_id}"}}"#),
            true,
            "req-no-grants",
        )
        .await;
        assert_eq!(status, StatusCode::OK, "body: {no_grants_body}");
        let no_grants: serde_json::Value =
            serde_json::from_str(&no_grants_body).expect("no-grants JSON");
        assert_eq!(
            no_grants["api_key"]["route_group_status"],
            "no_model_grants"
        );
        let no_grants_secret = no_grants["secret"].as_str().expect("no-grants secret");

        let forbidden_before = store.created.lock().expect("created mutex").len();
        for (body, origin, expected_status) in [
            (
                format!(r#"{{"label":"foreign","route_group_id":"{revoked_group_id}"}}"#),
                true,
                StatusCode::FORBIDDEN,
            ),
            (
                r#"{"label":"nil","route_group_id":"00000000-0000-0000-0000-000000000000"}"#
                    .to_owned(),
                true,
                StatusCode::BAD_REQUEST,
            ),
            (
                r#"{"label":"bad","route_group_id":"not-a-uuid"}"#.to_owned(),
                true,
                StatusCode::BAD_REQUEST,
            ),
            (
                format!(r#"{{"label":"extra","group_id":"{alpha_id}"}}"#),
                true,
                StatusCode::BAD_REQUEST,
            ),
            (
                r#"{"label":"csrf"}"#.to_owned(),
                false,
                StatusCode::FORBIDDEN,
            ),
        ] {
            let (status, response_body) = post(
                &app,
                "/api/me/v1/api-keys",
                &token,
                &body,
                origin,
                "req-reject",
            )
            .await;
            assert_eq!(status, expected_status, "body: {response_body}");
            assert!(
                !response_body.contains("tq_sk_"),
                "secret leaked: {response_body}"
            );
            let value: serde_json::Value =
                serde_json::from_str(&response_body).expect("error JSON");
            assert_no_hash_fields(&value);
            assert!(value.get("secret").is_none());
        }
        assert_eq!(
            store.created.lock().expect("created mutex").len(),
            forbidden_before + 1,
            "only the membership failure should reach the store"
        );

        {
            let created = store.created.lock().expect("created mutex");
            assert_eq!(created[0].route_group_id, None);
            assert_eq!(created[1].route_group_id, Some(alpha_id));
            assert_eq!(created[1].request_id, "req-bound-alpha");
            assert_eq!(created[2].route_group_id, Some(no_grants_id));
        }
        let token_hashes: Vec<String> = store
            .created
            .lock()
            .expect("created mutex")
            .iter()
            .map(|key| hex(&key.token_hash))
            .collect();

        let (status, headers, list_body) = get(&app, "/api/me/v1/api-keys", Some(&token)).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(headers[header::CACHE_CONTROL], "no-store");
        let list: serde_json::Value = serde_json::from_str(&list_body).expect("list JSON");
        let items = list["items"].as_array().expect("list items");
        assert_eq!(items.len(), 4);
        assert!(items[0]["route_group_id"].is_null());
        assert!(items[0]["route_group_status"].is_null());
        assert_eq!(items[1]["route_group_status"], "active");
        assert_eq!(items[2]["route_group_status"], "no_model_grants");
        assert_eq!(items[3]["route_group_status"], "membership_revoked");
        assert_eq!(items[3]["route_group_name"], "Former Group");
        assert_no_hash_fields(&list);
        for secret in [legacy_secret, bound_secret, no_grants_secret] {
            assert!(!list_body.contains(secret), "secret repeated in list");
        }
        for hash in token_hashes {
            assert!(!list_body.contains(&hash), "token hash leaked in list");
            assert!(!legacy_body.contains(&hash) && !bound_body.contains(&hash));
        }
    }
}
