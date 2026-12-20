use axum::{
    Json,
    body::Body,
    extract::State,
    http::{HeaderValue, Request, StatusCode, header},
    middleware::Next,
    response::{IntoResponse, Response},
};
use serde_json::json;

use super::super::data_plane::credential;
use crate::{
    adapter::inbound::http::auth::middleware::request_id,
    application::{
        llm::{DataPlanePrincipal, LlmError},
        mcp::McpError,
    },
    domain::mcp::validate_mcp_name,
    state::AppState,
};

#[derive(Clone)]
pub(crate) struct McpRequestContext {
    pub(crate) principal: DataPlanePrincipal,
    pub(crate) service_name: String,
    pub(crate) request_id: String,
}

pub(crate) async fn authenticate_mcp(
    State(state): State<AppState>,
    mut request: Request<Body>,
    next: Next,
) -> Response {
    let Some(service_name) = service_name(request.uri().path()).map(str::to_owned) else {
        return error_response(
            StatusCode::NOT_FOUND,
            "mcp_service_not_found",
            "The requested MCP service endpoint does not exist.",
        );
    };
    let Some(credential) = credential(request.headers()) else {
        return error_response(
            StatusCode::UNAUTHORIZED,
            "unauthenticated",
            "A valid MCP data-plane credential is required.",
        );
    };
    let principal = match state.llm() {
        Ok(llm) => llm.authenticator.authenticate(credential).await,
        Err(_) => Err(LlmError::StoreUnavailable),
    };
    let principal = match principal {
        Ok(principal) => principal,
        Err(LlmError::Unauthenticated) => {
            return error_response(
                StatusCode::UNAUTHORIZED,
                "unauthenticated",
                "The MCP data-plane credential is invalid.",
            );
        }
        Err(_) => {
            return error_response(
                StatusCode::SERVICE_UNAVAILABLE,
                "mcp_unavailable",
                "MCP authentication storage is temporarily unavailable.",
            );
        }
    };
    let authorization = match state.mcp_data_plane() {
        Ok(data_plane) => {
            data_plane
                .authorize_service(&principal.user, &service_name)
                .await
        }
        Err(error) => Err(error),
    };
    if let Err(error) = authorization {
        return authorization_error(error);
    }
    let request_id = request_id(request.headers());
    request.extensions_mut().insert(McpRequestContext {
        principal,
        service_name,
        request_id,
    });
    let mut response = next.run(request).await;
    response
        .headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    response
}

fn service_name(path: &str) -> Option<&str> {
    let name = path.strip_prefix("/mcp/")?;
    if name.is_empty() || name.contains('/') || validate_mcp_name(name).is_err() {
        return None;
    }
    Some(name)
}

fn authorization_error(error: McpError) -> Response {
    match error {
        McpError::Denied => error_response(
            StatusCode::FORBIDDEN,
            "forbidden",
            "The authenticated user is not authorized for this MCP service.",
        ),
        McpError::ToolUnavailable => error_response(
            StatusCode::NOT_FOUND,
            "mcp_service_not_found",
            "The requested MCP service endpoint is not available.",
        ),
        McpError::SnapshotUnavailable
        | McpError::SnapshotStale
        | McpError::StoreUnavailable
        | McpError::TargetUnavailable => error_response(
            StatusCode::SERVICE_UNAVAILABLE,
            "mcp_unavailable",
            "The MCP runtime is temporarily unavailable.",
        ),
        _ => error_response(
            StatusCode::INTERNAL_SERVER_ERROR,
            "mcp_error",
            "The MCP request could not be processed.",
        ),
    }
}

fn error_response(status: StatusCode, code: &'static str, message: &'static str) -> Response {
    let mut response = (
        status,
        Json(json!({"error": {"code": code, "message": message}})),
    )
        .into_response();
    response
        .headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    if status == StatusCode::UNAUTHORIZED {
        response
            .headers_mut()
            .insert(header::WWW_AUTHENTICATE, HeaderValue::from_static("Bearer"));
    }
    response
}
