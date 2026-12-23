use axum::{
    Extension, Json,
    extract::{
        Path, Query, State,
        rejection::{JsonRejection, PathRejection, QueryRejection},
    },
    http::{HeaderMap, StatusCode},
};
use uuid::Uuid;

use super::{
    error::{ApiError, ErrorResponse},
    tenant_dto::{
        CreateIdentityBindingRequest, CreateTenantRequest, IdentityBindingListResponse,
        IdentityBindingResponse, ListTenantsParams, TenantListResponse, TenantMutationResponse,
        TenantResponse, UpdateTenantRequest,
    },
};
use crate::{
    adapter::inbound::http::auth::middleware::request_id,
    application::identity::tenant::{TenantApplicationError, TenantQuery},
    domain::identity::Principal,
    state::AppState,
};

#[utoipa::path(
    get,
    path = "/api/admin/v1/tenants",
    tag = "Tenants",
    params(ListTenantsParams),
    responses(
        (status = 200, description = "Tenants page with summary counts", body = TenantListResponse),
        (status = 400, description = "Invalid query", body = ErrorResponse),
        (status = 401, description = "No valid session", body = ErrorResponse),
        (status = 403, description = "Platform administrator required", body = ErrorResponse),
        (status = 503, description = "Tenant storage unavailable", body = ErrorResponse)
    )
)]
pub(crate) async fn list_tenants(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
    query: Result<Query<ListTenantsParams>, QueryRejection>,
) -> Result<Json<TenantListResponse>, ApiError> {
    let Query(params) = query.map_err(|_| TenantApplicationError::InvalidQuery)?;
    let query = TenantQuery::try_from(params)?;
    let page = state.tenants()?.list(&principal, query).await?;
    Ok(Json(page.into()))
}

#[utoipa::path(
    post,
    path = "/api/admin/v1/tenants",
    tag = "Tenants",
    request_body = CreateTenantRequest,
    responses(
        (status = 200, description = "Created tenant", body = TenantMutationResponse),
        (status = 400, description = "Invalid body or tenant definition", body = ErrorResponse),
        (status = 401, description = "No valid session", body = ErrorResponse),
        (status = 403, description = "Platform administrator required", body = ErrorResponse),
        (status = 409, description = "Tenant slug conflict", body = ErrorResponse),
        (status = 503, description = "Tenant storage unavailable", body = ErrorResponse)
    )
)]
pub(crate) async fn create_tenant(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
    headers: HeaderMap,
    request: Result<Json<CreateTenantRequest>, JsonRejection>,
) -> Result<Json<TenantMutationResponse>, ApiError> {
    let Json(request) = request.map_err(|_| ApiError::invalid_body())?;
    let definition = request
        .into_domain()
        .map_err(TenantApplicationError::from)?;
    let tenant = state
        .tenants()?
        .create(&principal, definition, request_id(&headers))
        .await?;
    Ok(Json(tenant.into()))
}

#[utoipa::path(
    get,
    path = "/api/admin/v1/tenants/{id}",
    tag = "Tenants",
    params(("id" = Uuid, Path, description = "Tenant ID")),
    responses(
        (status = 200, description = "Tenant detail with summary counts", body = TenantResponse),
        (status = 400, description = "Invalid tenant ID", body = ErrorResponse),
        (status = 401, description = "No valid session", body = ErrorResponse),
        (status = 403, description = "Platform administrator required", body = ErrorResponse),
        (status = 404, description = "Tenant not found", body = ErrorResponse),
        (status = 503, description = "Tenant storage unavailable", body = ErrorResponse)
    )
)]
pub(crate) async fn get_tenant(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
    tenant_id: Result<Path<Uuid>, PathRejection>,
) -> Result<Json<TenantResponse>, ApiError> {
    let Path(tenant_id) = tenant_id.map_err(|_| ApiError::invalid_path())?;
    let tenant = state.tenants()?.detail(&principal, tenant_id).await?;
    Ok(Json(tenant.into()))
}

#[utoipa::path(
    put,
    path = "/api/admin/v1/tenants/{id}",
    tag = "Tenants",
    params(("id" = Uuid, Path, description = "Tenant ID")),
    request_body = UpdateTenantRequest,
    responses(
        (status = 200, description = "Updated tenant", body = TenantMutationResponse),
        (status = 400, description = "Invalid body or tenant update", body = ErrorResponse),
        (status = 401, description = "No valid session", body = ErrorResponse),
        (status = 403, description = "Platform administrator required", body = ErrorResponse),
        (status = 404, description = "Tenant not found", body = ErrorResponse),
        (status = 503, description = "Tenant storage unavailable", body = ErrorResponse)
    )
)]
pub(crate) async fn update_tenant(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
    headers: HeaderMap,
    tenant_id: Result<Path<Uuid>, PathRejection>,
    request: Result<Json<UpdateTenantRequest>, JsonRejection>,
) -> Result<Json<TenantMutationResponse>, ApiError> {
    let Path(tenant_id) = tenant_id.map_err(|_| ApiError::invalid_path())?;
    let Json(request) = request.map_err(|_| ApiError::invalid_body())?;
    let update = request
        .into_domain()
        .map_err(TenantApplicationError::from)?;
    let tenant = state
        .tenants()?
        .update(&principal, tenant_id, update, request_id(&headers))
        .await?;
    Ok(Json(tenant.into()))
}

#[utoipa::path(
    post,
    path = "/api/admin/v1/tenants/{id}/disable",
    tag = "Tenants",
    params(("id" = Uuid, Path, description = "Tenant ID")),
    responses(
        (status = 200, description = "Disabled tenant; sessions revoked", body = TenantMutationResponse),
        (status = 400, description = "Invalid tenant ID", body = ErrorResponse),
        (status = 401, description = "No valid session", body = ErrorResponse),
        (status = 403, description = "Platform administrator required", body = ErrorResponse),
        (status = 404, description = "Tenant not found", body = ErrorResponse),
        (status = 409, description = "No active platform administrator left in other active tenants", body = ErrorResponse),
        (status = 503, description = "Tenant storage unavailable", body = ErrorResponse)
    )
)]
pub(crate) async fn disable_tenant(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
    headers: HeaderMap,
    tenant_id: Result<Path<Uuid>, PathRejection>,
) -> Result<Json<TenantMutationResponse>, ApiError> {
    let Path(tenant_id) = tenant_id.map_err(|_| ApiError::invalid_path())?;
    let tenant = state
        .tenants()?
        .disable(&principal, tenant_id, request_id(&headers))
        .await?;
    Ok(Json(tenant.into()))
}

#[utoipa::path(
    post,
    path = "/api/admin/v1/tenants/{id}/enable",
    tag = "Tenants",
    params(("id" = Uuid, Path, description = "Tenant ID")),
    responses(
        (status = 200, description = "Enabled tenant; revoked sessions are not restored", body = TenantMutationResponse),
        (status = 400, description = "Invalid tenant ID", body = ErrorResponse),
        (status = 401, description = "No valid session", body = ErrorResponse),
        (status = 403, description = "Platform administrator required", body = ErrorResponse),
        (status = 404, description = "Tenant not found", body = ErrorResponse),
        (status = 503, description = "Tenant storage unavailable", body = ErrorResponse)
    )
)]
pub(crate) async fn enable_tenant(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
    headers: HeaderMap,
    tenant_id: Result<Path<Uuid>, PathRejection>,
) -> Result<Json<TenantMutationResponse>, ApiError> {
    let Path(tenant_id) = tenant_id.map_err(|_| ApiError::invalid_path())?;
    let tenant = state
        .tenants()?
        .enable(&principal, tenant_id, request_id(&headers))
        .await?;
    Ok(Json(tenant.into()))
}

#[utoipa::path(
    get,
    path = "/api/admin/v1/tenants/{id}/identity-bindings",
    tag = "Tenants",
    params(("id" = Uuid, Path, description = "Tenant ID")),
    responses(
        (status = 200, description = "Identity pre-bindings for the tenant", body = IdentityBindingListResponse),
        (status = 400, description = "Invalid tenant ID", body = ErrorResponse),
        (status = 401, description = "No valid session", body = ErrorResponse),
        (status = 403, description = "Platform administrator required", body = ErrorResponse),
        (status = 404, description = "Tenant not found", body = ErrorResponse),
        (status = 503, description = "Tenant storage unavailable", body = ErrorResponse)
    )
)]
pub(crate) async fn list_identity_bindings(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
    tenant_id: Result<Path<Uuid>, PathRejection>,
) -> Result<Json<IdentityBindingListResponse>, ApiError> {
    let Path(tenant_id) = tenant_id.map_err(|_| ApiError::invalid_path())?;
    let bindings = state
        .tenants()?
        .list_identity_bindings(&principal, tenant_id)
        .await?;
    Ok(Json(bindings.into()))
}

#[utoipa::path(
    post,
    path = "/api/admin/v1/tenants/{id}/identity-bindings",
    tag = "Tenants",
    params(("id" = Uuid, Path, description = "Tenant ID")),
    request_body = CreateIdentityBindingRequest,
    responses(
        (status = 200, description = "Created identity pre-binding", body = IdentityBindingResponse),
        (status = 400, description = "Invalid issuer or subject", body = ErrorResponse),
        (status = 401, description = "No valid session", body = ErrorResponse),
        (status = 403, description = "Platform administrator required", body = ErrorResponse),
        (status = 404, description = "Tenant not found", body = ErrorResponse),
        (status = 409, description = "Identity already bound or user belongs to another tenant", body = ErrorResponse),
        (status = 503, description = "Tenant storage unavailable", body = ErrorResponse)
    )
)]
pub(crate) async fn create_identity_binding(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
    headers: HeaderMap,
    tenant_id: Result<Path<Uuid>, PathRejection>,
    request: Result<Json<CreateIdentityBindingRequest>, JsonRejection>,
) -> Result<Json<IdentityBindingResponse>, ApiError> {
    let Path(tenant_id) = tenant_id.map_err(|_| ApiError::invalid_path())?;
    let Json(request) = request.map_err(|_| ApiError::invalid_body())?;
    let binding = state
        .tenants()?
        .create_identity_binding(
            &principal,
            tenant_id,
            request.issuer,
            request.subject,
            request_id(&headers),
        )
        .await?;
    Ok(Json(binding.into()))
}

#[utoipa::path(
    delete,
    path = "/api/admin/v1/tenants/{id}/identity-bindings/{binding_id}",
    tag = "Tenants",
    params(
        ("id" = Uuid, Path, description = "Tenant ID"),
        ("binding_id" = Uuid, Path, description = "Identity binding ID")
    ),
    responses(
        (status = 204, description = "Identity binding deleted; existing users are unchanged"),
        (status = 400, description = "Invalid tenant or binding ID", body = ErrorResponse),
        (status = 401, description = "No valid session", body = ErrorResponse),
        (status = 403, description = "Platform administrator required", body = ErrorResponse),
        (status = 404, description = "Tenant or binding not found", body = ErrorResponse),
        (status = 503, description = "Tenant storage unavailable", body = ErrorResponse)
    )
)]
pub(crate) async fn delete_identity_binding(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
    headers: HeaderMap,
    path: Result<Path<(Uuid, Uuid)>, PathRejection>,
) -> Result<StatusCode, ApiError> {
    let Path((tenant_id, binding_id)) = path.map_err(|_| ApiError::invalid_path())?;
    state
        .tenants()?
        .delete_identity_binding(&principal, tenant_id, binding_id, request_id(&headers))
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use async_trait::async_trait;
    use axum::{
        Router,
        body::Body,
        http::{Method, Request, header},
    };
    use serde_json::{Value, json};
    use time::OffsetDateTime;
    use tower::ServiceExt;

    use super::*;
    use crate::{
        application::identity::tenant::{
            IdentityBinding, TenantPage, TenantQuery, TenantService, TenantStore, TenantSummary,
        },
        domain::tenant::{Tenant, TenantDefinition, TenantStatus, TenantUpdate},
        router::build_router,
    };

    struct FakeDb {
        tenants: Vec<TenantSummary>,
        bindings: Vec<IdentityBinding>,
        next_id: u128,
        last_admin_block: bool,
    }

    struct FakeDbStore {
        db: Mutex<FakeDb>,
    }

    impl FakeDbStore {
        fn new() -> Self {
            let now = OffsetDateTime::now_utc();
            Self {
                db: Mutex::new(FakeDb {
                    tenants: vec![TenantSummary {
                        tenant: Tenant {
                            id: Uuid::from_u128(1),
                            slug: "default".to_owned(),
                            name: "default".to_owned(),
                            description: None,
                            status: TenantStatus::Active,
                            api_keys_enabled: false,
                            created_at: now,
                            updated_at: now,
                            disabled_at: None,
                        },
                        user_count: 2,
                        active_user_count: 2,
                        model_count: 3,
                        channel_count: 1,
                        mcp_service_count: 0,
                    }],
                    bindings: Vec::new(),
                    next_id: 100,
                    last_admin_block: false,
                }),
            }
        }
    }

    #[async_trait]
    impl TenantStore for FakeDbStore {
        async fn list_tenants(
            &self,
            query: TenantQuery,
        ) -> Result<TenantPage, TenantApplicationError> {
            let db = self
                .db
                .lock()
                .map_err(|_| TenantApplicationError::StoreUnavailable)?;
            let matched: Vec<_> = db
                .tenants
                .iter()
                .filter(|summary| {
                    query
                        .status
                        .is_none_or(|status| summary.tenant.status == status)
                        && query.query.as_ref().is_none_or(|search| {
                            summary.tenant.slug.contains(search.as_str())
                                || summary.tenant.name.contains(search.as_str())
                        })
                })
                .cloned()
                .collect();
            let total = matched.len() as u64;
            Ok(TenantPage {
                items: matched,
                page: query.page,
                page_size: query.page_size,
                total,
            })
        }

        async fn create_tenant(
            &self,
            _actor: Uuid,
            definition: TenantDefinition,
            _request_id: String,
        ) -> Result<TenantSummary, TenantApplicationError> {
            let mut db = self
                .db
                .lock()
                .map_err(|_| TenantApplicationError::StoreUnavailable)?;
            if db.tenants.iter().any(|s| s.tenant.slug == definition.slug) {
                return Err(TenantApplicationError::SlugConflict);
            }
            let id = db.next_id;
            db.next_id += 1;
            let now = OffsetDateTime::now_utc();
            let summary = TenantSummary {
                tenant: Tenant {
                    id: Uuid::from_u128(id),
                    slug: definition.slug,
                    name: definition.name,
                    description: definition.description,
                    status: TenantStatus::Active,
                    api_keys_enabled: false,
                    created_at: now,
                    updated_at: now,
                    disabled_at: None,
                },
                user_count: 0,
                active_user_count: 0,
                model_count: 0,
                channel_count: 0,
                mcp_service_count: 0,
            };
            db.tenants.push(summary.clone());
            Ok(summary)
        }

        async fn tenant_detail(
            &self,
            tenant_id: Uuid,
        ) -> Result<Option<TenantSummary>, TenantApplicationError> {
            let db = self
                .db
                .lock()
                .map_err(|_| TenantApplicationError::StoreUnavailable)?;
            Ok(db
                .tenants
                .iter()
                .find(|s| s.tenant.id == tenant_id)
                .cloned())
        }

        async fn update_tenant(
            &self,
            _actor: Uuid,
            tenant_id: Uuid,
            update: TenantUpdate,
            _request_id: String,
        ) -> Result<Option<TenantSummary>, TenantApplicationError> {
            let mut db = self
                .db
                .lock()
                .map_err(|_| TenantApplicationError::StoreUnavailable)?;
            Ok(db
                .tenants
                .iter_mut()
                .find(|s| s.tenant.id == tenant_id)
                .map(|s| {
                    s.tenant.name = update.name;
                    s.tenant.description = update.description;
                    s.clone()
                }))
        }

        async fn disable_tenant(
            &self,
            _actor: Uuid,
            tenant_id: Uuid,
            _request_id: String,
        ) -> Result<Option<TenantSummary>, TenantApplicationError> {
            let mut db = self
                .db
                .lock()
                .map_err(|_| TenantApplicationError::StoreUnavailable)?;
            if db.last_admin_block {
                return Err(TenantApplicationError::LastPlatformAdministrator);
            }
            Ok(db
                .tenants
                .iter_mut()
                .find(|s| s.tenant.id == tenant_id)
                .map(|s| {
                    s.tenant.status = TenantStatus::Disabled;
                    s.tenant.disabled_at = Some(OffsetDateTime::now_utc());
                    s.clone()
                }))
        }

        async fn enable_tenant(
            &self,
            _actor: Uuid,
            tenant_id: Uuid,
            _request_id: String,
        ) -> Result<Option<TenantSummary>, TenantApplicationError> {
            let mut db = self
                .db
                .lock()
                .map_err(|_| TenantApplicationError::StoreUnavailable)?;
            Ok(db
                .tenants
                .iter_mut()
                .find(|s| s.tenant.id == tenant_id)
                .map(|s| {
                    s.tenant.status = TenantStatus::Active;
                    s.tenant.disabled_at = None;
                    s.clone()
                }))
        }

        async fn list_identity_bindings(
            &self,
            tenant_id: Uuid,
        ) -> Result<Option<Vec<IdentityBinding>>, TenantApplicationError> {
            let db = self
                .db
                .lock()
                .map_err(|_| TenantApplicationError::StoreUnavailable)?;
            if !db.tenants.iter().any(|s| s.tenant.id == tenant_id) {
                return Ok(None);
            }
            Ok(Some(
                db.bindings
                    .iter()
                    .filter(|b| b.tenant_id == tenant_id)
                    .cloned()
                    .collect(),
            ))
        }

        async fn create_identity_binding(
            &self,
            _actor: Uuid,
            tenant_id: Uuid,
            issuer: String,
            subject: String,
            _request_id: String,
        ) -> Result<Option<IdentityBinding>, TenantApplicationError> {
            let mut db = self
                .db
                .lock()
                .map_err(|_| TenantApplicationError::StoreUnavailable)?;
            if !db.tenants.iter().any(|s| s.tenant.id == tenant_id) {
                return Ok(None);
            }
            if db
                .bindings
                .iter()
                .any(|b| b.issuer == issuer && b.subject == subject)
            {
                return Err(TenantApplicationError::IdentityBindingConflict);
            }
            let id = db.next_id;
            db.next_id += 1;
            let binding = IdentityBinding {
                id: Uuid::from_u128(id),
                tenant_id,
                issuer,
                subject,
                created_at: OffsetDateTime::now_utc(),
            };
            db.bindings.push(binding.clone());
            Ok(Some(binding))
        }

        async fn delete_identity_binding(
            &self,
            _actor: Uuid,
            tenant_id: Uuid,
            binding_id: Uuid,
            _request_id: String,
        ) -> Result<bool, TenantApplicationError> {
            let mut db = self
                .db
                .lock()
                .map_err(|_| TenantApplicationError::StoreUnavailable)?;
            let before = db.bindings.len();
            db.bindings
                .retain(|b| !(b.id == binding_id && b.tenant_id == tenant_id));
            Ok(db.bindings.len() != before)
        }
    }

    fn app(roles: &[&str]) -> (Router, String, Arc<FakeDbStore>) {
        let store = Arc::new(FakeDbStore::new());
        let (state, token) = crate::test_support::authenticated_state(roles);
        let state = state.with_tenant_service(TenantService::new(store.clone()));
        (build_router(state), token, store)
    }

    async fn send(
        app: &Router,
        method: Method,
        uri: &str,
        token: Option<&str>,
        body: Option<Value>,
        origin: bool,
    ) -> (StatusCode, Vec<u8>) {
        let mut builder = Request::builder().method(method).uri(uri);
        if let Some(token) = token {
            builder = builder.header(header::COOKIE, format!("tianqi_session={token}"));
        }
        if origin {
            builder = builder.header(header::ORIGIN, "http://127.0.0.1:8080");
        }
        let body = if let Some(value) = body {
            builder = builder.header(header::CONTENT_TYPE, "application/json");
            Body::from(value.to_string())
        } else {
            Body::empty()
        };
        let response = app
            .clone()
            .oneshot(builder.body(body).expect("request builds"))
            .await
            .expect("router responds");
        let status = response.status();
        let bytes = axum::body::to_bytes(response.into_body(), 256 * 1024)
            .await
            .expect("body readable")
            .to_vec();
        (status, bytes)
    }

    fn as_json(bytes: &[u8]) -> Value {
        serde_json::from_slice(bytes).expect("valid json body")
    }

    #[tokio::test]
    async fn tenant_routes_enforce_auth_role_and_csrf() {
        let (app_admin, token_admin, _) = app(&["platform_admin"]);
        let (status, _) = send(
            &app_admin,
            Method::GET,
            "/api/admin/v1/tenants",
            None,
            None,
            false,
        )
        .await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);

        let (app_viewer, token_viewer, _) = app(&["viewer"]);
        let (status, body) = send(
            &app_viewer,
            Method::GET,
            "/api/admin/v1/tenants",
            Some(&token_viewer),
            None,
            false,
        )
        .await;
        assert_eq!(status, StatusCode::FORBIDDEN);
        assert_eq!(as_json(&body)["error"]["code"], "forbidden");

        let (app_auditor, token_auditor, _) = app(&["auditor"]);
        let (status, _) = send(
            &app_auditor,
            Method::POST,
            "/api/admin/v1/tenants",
            Some(&token_auditor),
            Some(json!({"slug": "tenant-a", "name": "Tenant A"})),
            true,
        )
        .await;
        assert_eq!(status, StatusCode::FORBIDDEN);

        let (status, body) = send(
            &app_admin,
            Method::POST,
            "/api/admin/v1/tenants",
            Some(&token_admin),
            Some(json!({"slug": "tenant-a", "name": "Tenant A"})),
            false,
        )
        .await;
        assert_eq!(status, StatusCode::FORBIDDEN);
        assert_eq!(as_json(&body)["error"]["code"], "csrf_rejected");
    }

    #[tokio::test]
    async fn tenant_lifecycle_http_shapes_and_errors() {
        let (app, token, store) = app(&["platform_admin"]);

        let (status, body) = send(
            &app,
            Method::GET,
            "/api/admin/v1/tenants?page=1&page_size=20&status=active&query=def",
            Some(&token),
            None,
            false,
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        let list = as_json(&body);
        assert_eq!(list["total"], 1);
        assert_eq!(list["page"], 1);
        assert_eq!(list["page_size"], 20);
        assert_eq!(list["items"][0]["slug"], "default");
        assert_eq!(list["items"][0]["counts"]["user_count"], 2);
        assert_eq!(list["items"][0]["counts"]["model_count"], 3);

        let (status, body) = send(
            &app,
            Method::POST,
            "/api/admin/v1/tenants",
            Some(&token),
            Some(json!({"slug": "tenant-a", "name": " Tenant A ", "description": "  desc  "})),
            true,
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        let created = as_json(&body);
        let tenant = &created["tenant"];
        let tenant_id = tenant["id"].as_str().expect("tenant id").to_owned();
        assert_eq!(tenant["slug"], "tenant-a");
        assert_eq!(tenant["name"], "Tenant A");
        assert_eq!(tenant["description"], "desc");
        assert_eq!(tenant["status"], "active");
        assert_eq!(tenant["api_keys_enabled"], false);
        assert_eq!(tenant["disabled_at"], Value::Null);

        let (status, body) = send(
            &app,
            Method::POST,
            "/api/admin/v1/tenants",
            Some(&token),
            Some(json!({"slug": "tenant-a", "name": "Other"})),
            true,
        )
        .await;
        assert_eq!(status, StatusCode::CONFLICT);
        assert_eq!(as_json(&body)["error"]["code"], "tenant_slug_conflict");

        let (status, _) = send(
            &app,
            Method::POST,
            "/api/admin/v1/tenants",
            Some(&token),
            Some(json!({"slug": "Bad_Slug", "name": "Other"})),
            true,
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        let (status, body) = send(
            &app,
            Method::POST,
            "/api/admin/v1/tenants",
            Some(&token),
            Some(json!({"slug": "tenant-b", "name": "B", "api_keys_enabled": true})),
            true,
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert_eq!(as_json(&body)["error"]["code"], "invalid_body");

        let detail_uri = format!("/api/admin/v1/tenants/{tenant_id}");
        let (status, body) = send(&app, Method::GET, &detail_uri, Some(&token), None, false).await;
        assert_eq!(status, StatusCode::OK);
        let detail = as_json(&body);
        assert_eq!(detail["id"], json!(tenant_id));
        assert_eq!(detail["slug"], "tenant-a");
        assert!(detail.get("tenant").is_none());

        let (status, body) = send(
            &app,
            Method::PUT,
            &detail_uri,
            Some(&token),
            Some(json!({"name": "Renamed", "description": "x"})),
            true,
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(as_json(&body)["tenant"]["description"], "x");

        let (status, body) = send(
            &app,
            Method::PUT,
            &detail_uri,
            Some(&token),
            Some(json!({"name": "Renamed Again"})),
            true,
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(as_json(&body)["tenant"]["description"], Value::Null);

        let (status, _) = send(
            &app,
            Method::PUT,
            &detail_uri,
            Some(&token),
            Some(json!({"name": "X", "slug": "new-slug"})),
            true,
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST);

        let disable_uri = format!("/api/admin/v1/tenants/{tenant_id}/disable");
        let (status, body) = send(&app, Method::POST, &disable_uri, Some(&token), None, true).await;
        assert_eq!(status, StatusCode::OK);
        let disabled = as_json(&body);
        assert_eq!(disabled["tenant"]["status"], "disabled");
        assert!(disabled["tenant"]["disabled_at"].is_string());

        let enable_uri = format!("/api/admin/v1/tenants/{tenant_id}/enable");
        let (status, body) = send(&app, Method::POST, &enable_uri, Some(&token), None, true).await;
        assert_eq!(status, StatusCode::OK);
        let enabled = as_json(&body);
        assert_eq!(enabled["tenant"]["status"], "active");
        assert_eq!(enabled["tenant"]["disabled_at"], Value::Null);

        store.db.lock().expect("lock").last_admin_block = true;
        let (status, body) = send(&app, Method::POST, &disable_uri, Some(&token), None, true).await;
        assert_eq!(status, StatusCode::CONFLICT);
        assert_eq!(as_json(&body)["error"]["code"], "last_platform_admin");

        let (status, body) = send(
            &app,
            Method::GET,
            "/api/admin/v1/tenants/00000000-0000-0000-0000-000000999999",
            Some(&token),
            None,
            false,
        )
        .await;
        assert_eq!(status, StatusCode::NOT_FOUND);
        assert_eq!(as_json(&body)["error"]["code"], "tenant_not_found");

        let (status, body) = send(
            &app,
            Method::GET,
            "/api/admin/v1/tenants/not-a-uuid",
            Some(&token),
            None,
            false,
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert_eq!(as_json(&body)["error"]["code"], "invalid_path");
    }

    #[tokio::test]
    async fn identity_binding_http_shapes_and_errors() {
        let (app, token, _) = app(&["platform_admin"]);
        let tenant_id = Uuid::from_u128(1).to_string();

        let list_uri = format!("/api/admin/v1/tenants/{tenant_id}/identity-bindings");
        let (status, body) = send(&app, Method::GET, &list_uri, Some(&token), None, false).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(as_json(&body)["items"].as_array().map(Vec::len), Some(0));

        let (status, body) = send(
            &app,
            Method::POST,
            &list_uri,
            Some(&token),
            Some(json!({"issuer": "  https://idp.example  ", "subject": " sub-1 "})),
            true,
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        let binding = as_json(&body);
        assert!(binding.get("binding").is_none());
        assert_eq!(binding["tenant_id"], json!(tenant_id));
        assert_eq!(binding["issuer"], "https://idp.example");
        assert_eq!(binding["subject"], "sub-1");
        let binding_id = binding["id"].as_str().expect("binding id").to_owned();

        for body in [
            json!({"issuer": "   ", "subject": "sub"}),
            json!({"issuer": "https://idp.example", "subject": "bad\nsub"}),
            json!({"issuer": "i".repeat(513), "subject": "sub"}),
        ] {
            let (status, body) = send(
                &app,
                Method::POST,
                &list_uri,
                Some(&token),
                Some(body),
                true,
            )
            .await;
            assert_eq!(status, StatusCode::BAD_REQUEST);
            assert_eq!(as_json(&body)["error"]["code"], "invalid_identity_binding");
        }

        let (status, _) = send(
            &app,
            Method::POST,
            &list_uri,
            Some(&token),
            Some(
                json!({"issuer": "https://idp2.example", "subject": "s2", "tenant_id": tenant_id}),
            ),
            true,
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST);

        let (status, body) = send(
            &app,
            Method::POST,
            &list_uri,
            Some(&token),
            Some(json!({"issuer": "https://idp.example", "subject": "sub-1"})),
            true,
        )
        .await;
        assert_eq!(status, StatusCode::CONFLICT);
        assert_eq!(as_json(&body)["error"]["code"], "identity_binding_conflict");

        let other_tenant = Uuid::from_u128(777).to_string();
        let wrong_uri =
            format!("/api/admin/v1/tenants/{other_tenant}/identity-bindings/{binding_id}");
        let (status, _) = send(&app, Method::DELETE, &wrong_uri, Some(&token), None, true).await;
        assert_eq!(status, StatusCode::NOT_FOUND);

        let delete_uri =
            format!("/api/admin/v1/tenants/{tenant_id}/identity-bindings/{binding_id}");
        let (status, body) =
            send(&app, Method::DELETE, &delete_uri, Some(&token), None, true).await;
        assert_eq!(status, StatusCode::NO_CONTENT);
        assert!(body.is_empty(), "204 response must have empty body");

        let (status, body) = send(&app, Method::GET, &list_uri, Some(&token), None, false).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(as_json(&body)["items"].as_array().map(Vec::len), Some(0));
    }

    #[test]
    fn openapi_document_exposes_all_tenant_routes_and_schemas() {
        let doc = serde_json::to_value(crate::openapi::document()).expect("serialize OpenAPI");
        for (path, methods) in [
            ("/api/admin/v1/tenants", &["get", "post"][..]),
            ("/api/admin/v1/tenants/{id}", &["get", "put"][..]),
            ("/api/admin/v1/tenants/{id}/disable", &["post"][..]),
            ("/api/admin/v1/tenants/{id}/enable", &["post"][..]),
            (
                "/api/admin/v1/tenants/{id}/identity-bindings",
                &["get", "post"][..],
            ),
            (
                "/api/admin/v1/tenants/{id}/identity-bindings/{binding_id}",
                &["delete"][..],
            ),
        ] {
            for method in methods {
                assert!(
                    !doc["paths"][path][method].is_null(),
                    "missing OpenAPI operation {method} {path}"
                );
            }
        }
        for schema in [
            "TenantStatusDto",
            "TenantCountsResponse",
            "TenantResponse",
            "TenantListResponse",
            "TenantMutationResponse",
            "CreateTenantRequest",
            "UpdateTenantRequest",
            "IdentityBindingResponse",
            "IdentityBindingListResponse",
            "CreateIdentityBindingRequest",
        ] {
            assert!(
                !doc["components"]["schemas"][schema].is_null(),
                "missing schema {schema}"
            );
        }
    }
}
