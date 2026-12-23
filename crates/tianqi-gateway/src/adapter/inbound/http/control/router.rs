use axum::{
    Router, middleware,
    routing::{delete, get, post, put},
};

use super::{assets, error::ApiError, governance, handler, mcp, tenants};
use crate::{adapter::inbound::http::auth::middleware::authenticate_admin, state::AppState};

pub fn router(state: AppState) -> Router<AppState> {
    Router::new()
        .route("/overview", get(handler::get_overview))
        .route(
            "/tenants",
            get(tenants::list_tenants).post(tenants::create_tenant),
        )
        .route(
            "/tenants/{id}",
            get(tenants::get_tenant).put(tenants::update_tenant),
        )
        .route("/tenants/{id}/disable", post(tenants::disable_tenant))
        .route("/tenants/{id}/enable", post(tenants::enable_tenant))
        .route(
            "/tenants/{id}/api-key-policy",
            get(governance::get_scoped_tenant_api_key_policy)
                .put(governance::set_scoped_tenant_api_key_policy),
        )
        .route(
            "/tenants/{id}/identity-bindings",
            get(tenants::list_identity_bindings).post(tenants::create_identity_binding),
        )
        .route(
            "/tenants/{id}/identity-bindings/{binding_id}",
            delete(tenants::delete_identity_binding),
        )
        .route("/users", get(handler::list_users))
        .route("/users/{id}", get(handler::get_user))
        .route("/users/{id}/status", put(handler::update_user_status))
        .route("/users/{id}/roles", put(handler::update_user_roles))
        .route(
            "/tenant/api-key-policy",
            get(governance::get_tenant_api_key_policy).put(governance::set_tenant_api_key_policy),
        )
        .route(
            "/users/{id}/api-key-policy",
            get(governance::get_user_api_key_policy).put(governance::set_user_api_key_policy),
        )
        .route(
            "/users/{id}/tenant-api-key-policy",
            get(governance::get_user_tenant_api_key_policy),
        )
        .route(
            "/groups",
            get(governance::list_groups).post(governance::create_group),
        )
        .route("/groups/{id}", put(governance::update_group))
        .route("/groups/{id}/delete", post(governance::delete_group))
        .route(
            "/groups/{id}/members",
            get(governance::list_group_members).put(governance::replace_group_members),
        )
        .route(
            "/groups/{id}/model-grants",
            put(governance::replace_group_models),
        )
        .route("/users/{id}/quota", get(governance::get_user_quota))
        .route(
            "/users/{id}/quota-adjustments",
            post(governance::adjust_user_quota),
        )
        .route("/users/{id}/usage", get(governance::list_user_usage))
        .route("/usage/summary", get(governance::get_admin_usage_summary))
        .route("/usage/breakdown", get(governance::get_usage_breakdown))
        .route("/audit-events", get(handler::list_audit_events))
        .route(
            "/models",
            get(assets::handler::list_models).post(assets::handler::create_model),
        )
        .route(
            "/models/{id}",
            get(assets::handler::get_model).put(assets::handler::update_model),
        )
        .route("/models/{id}/disable", post(assets::handler::disable_model))
        .route(
            "/providers",
            get(assets::handler::list_providers).post(assets::handler::create_provider),
        )
        .route(
            "/providers/{id}",
            get(assets::handler::get_provider).put(assets::handler::update_provider),
        )
        .route(
            "/providers/{id}/disable",
            post(assets::handler::disable_provider),
        )
        .route(
            "/channels",
            get(assets::handler::list_channels).post(assets::handler::create_channel),
        )
        .route(
            "/channels/{id}",
            get(assets::handler::get_channel).put(assets::handler::update_channel),
        )
        .route(
            "/channels/{id}/disable",
            post(assets::handler::disable_channel),
        )
        .route(
            "/channels/{id}/model-discovery",
            post(assets::handler::discover_channel_models),
        )
        .route(
            "/channels/{id}/credentials",
            get(assets::handler::list_channel_credentials)
                .post(assets::handler::create_channel_credential),
        )
        .route(
            "/channels/{id}/credentials/{credential_id}/rotate",
            post(assets::handler::rotate_channel_credential),
        )
        .route(
            "/channels/{id}/credentials/{credential_id}/disable",
            post(assets::handler::disable_channel_credential),
        )
        .route(
            "/routes",
            get(assets::handler::list_routes).post(assets::handler::create_route),
        )
        .route(
            "/routes/{id}",
            get(assets::handler::get_route).put(assets::handler::update_route),
        )
        .route("/routes/{id}/disable", post(assets::handler::disable_route))
        .route(
            "/mcp/rest-apis",
            get(mcp::handler::list_rest_apis).post(mcp::handler::create_rest_api),
        )
        .route(
            "/mcp/rest-apis/{id}/disable",
            post(mcp::handler::disable_rest_api),
        )
        .route(
            "/mcp/rest-apis/{id}/enable",
            post(mcp::handler::enable_rest_api),
        )
        .route(
            "/mcp/rest-apis/{id}/operations",
            post(mcp::handler::create_operation),
        )
        .route(
            "/mcp/tools",
            get(mcp::handler::list_tools).post(mcp::handler::create_tool),
        )
        .route(
            "/mcp/tools/{id}/versions",
            post(mcp::handler::create_tool_version),
        )
        .route(
            "/mcp/tools/{id}/versions/{version}/publish",
            post(mcp::handler::publish_tool_version),
        )
        .route("/mcp/tools/{id}/disable", post(mcp::handler::disable_tool))
        .route("/mcp/tools/{id}/enable", post(mcp::handler::enable_tool))
        .route(
            "/mcp/services",
            get(mcp::handler::list_services).post(mcp::handler::create_service),
        )
        .route(
            "/mcp/services/{id}/versions",
            post(mcp::handler::create_service_version),
        )
        .route(
            "/mcp/services/{id}/versions/{version}/publish",
            post(mcp::handler::publish_service_version),
        )
        .route(
            "/mcp/services/{id}/disable",
            post(mcp::handler::disable_service),
        )
        .route(
            "/mcp/services/{id}/enable",
            post(mcp::handler::enable_service),
        )
        .route(
            "/mcp/policies/current",
            get(mcp::handler::current_policy).put(mcp::handler::publish_policy),
        )
        .route("/asset-snapshot", get(assets::handler::get_asset_snapshot))
        .fallback(not_found)
        .layer(middleware::from_fn_with_state(state, authenticate_admin))
        .layer(middleware::from_fn(
            crate::adapter::inbound::http::auth::middleware::no_store,
        ))
}

async fn not_found() -> ApiError {
    ApiError::not_found()
}
