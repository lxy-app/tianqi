mod middleware;
mod server;

use std::sync::Arc;

use axum::Router;
use rmcp::transport::streamable_http_server::{
    StreamableHttpServerConfig, StreamableHttpService, session::local::LocalSessionManager,
};
use url::Url;

use self::server::McpServer;
use crate::state::AppState;

pub(crate) use middleware::McpRequestContext;

const MAX_MCP_BODY_BYTES: usize = 1024 * 1024;

pub(crate) fn router(state: AppState) -> Router {
    let server_state = state.clone();
    let service = StreamableHttpService::new(
        move || Ok(McpServer::new(server_state.clone())),
        Arc::new(LocalSessionManager::default()),
        server_config(&state),
    );
    Router::new()
        .nest_service("/mcp", service)
        .layer(axum::middleware::from_fn_with_state(
            state.clone(),
            middleware::authenticate_mcp,
        ))
        .with_state(state)
}

fn server_config(state: &AppState) -> StreamableHttpServerConfig {
    let public_origin = Url::parse(&state.http_auth().public_origin).ok();
    let allowed_hosts = public_origin
        .as_ref()
        .and_then(Url::host_str)
        .map(|host| vec![host.to_owned()])
        .unwrap_or_else(|| {
            vec![
                "localhost".to_owned(),
                "127.0.0.1".to_owned(),
                "::1".to_owned(),
            ]
        });
    let allowed_origins = public_origin
        .iter()
        .map(|origin| origin.origin().ascii_serialization())
        .collect::<Vec<_>>();
    let mut config = StreamableHttpServerConfig::default()
        .with_allowed_hosts(allowed_hosts)
        .with_allowed_origins(allowed_origins)
        .with_legacy_session_mode(true)
        .with_json_response(true);
    config.max_request_body_bytes = MAX_MCP_BODY_BYTES;
    config
}
