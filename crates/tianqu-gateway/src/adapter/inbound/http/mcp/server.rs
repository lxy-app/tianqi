use std::{borrow::Cow, sync::Arc};

use rmcp::{
    RoleServer, ServerHandler,
    model::{
        CallToolRequestParams, CallToolResponse, CallToolResult, ContentBlock, ErrorCode,
        ErrorData, Implementation, ListToolsResult, PaginatedRequestParams, ServerCapabilities,
        ServerConfig, Tool, ToolAnnotations,
    },
    service::RequestContext,
};
use serde_json::Value;

use super::McpRequestContext;
use crate::{application::mcp::McpError, state::AppState};

#[derive(Clone)]
pub(crate) struct McpServer {
    state: AppState,
}

impl McpServer {
    pub(crate) fn new(state: AppState) -> Self {
        Self { state }
    }
}

impl ServerHandler for McpServer {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build())
            .with_server_info(Implementation::new(
                env!("CARGO_PKG_NAME"),
                env!("CARGO_PKG_VERSION"),
            ))
            .with_instructions(
                "The exposed tools and every invocation are authorized for the authenticated user.",
            )
    }

    async fn list_tools(
        &self,
        _request: Option<PaginatedRequestParams>,
        context: RequestContext<RoleServer>,
    ) -> Result<ListToolsResult, ErrorData> {
        let request = request_context(&context)?;
        let data_plane = self
            .state
            .mcp_data_plane()
            .map_err(|_| runtime_unavailable())?;
        let tools = data_plane
            .list_tools(&request.principal.user, &request.service_name)
            .await
            .map_err(map_protocol_error)?;
        let tools = tools
            .into_iter()
            .map(|tool| {
                let Value::Object(schema) = tool.input_schema else {
                    return Err(ErrorData::internal_error(
                        "The registered tool schema is invalid.",
                        None,
                    ));
                };
                let annotations = ToolAnnotations::from_raw(
                    None,
                    Some(tool.read_only),
                    Some(false),
                    Some(tool.read_only),
                    None,
                );
                Ok(Tool::new_with_raw(
                    tool.name,
                    tool.description.map(Cow::Owned),
                    Arc::new(schema),
                )
                .with_annotations(annotations))
            })
            .collect::<Result<Vec<_>, ErrorData>>()?;
        Ok(ListToolsResult::with_all_items(tools))
    }

    async fn call_tool(
        &self,
        request: CallToolRequestParams,
        context: RequestContext<RoleServer>,
    ) -> Result<CallToolResponse, ErrorData> {
        let request_context = request_context(&context)?;
        let data_plane = self
            .state
            .mcp_data_plane()
            .map_err(|_| runtime_unavailable())?;
        let arguments = request.arguments.unwrap_or_default();
        let result = data_plane
            .invoke(
                &request_context.principal,
                request_context.request_id.clone(),
                &request_context.service_name,
                request.name.as_ref(),
                &arguments,
            )
            .await
            .map_err(map_protocol_error)?;
        let content = vec![ContentBlock::text(result.content)];
        let result = if result.is_error {
            match result.structured_content {
                Some(value) => CallToolResult::structured_error(value),
                None => CallToolResult::error(content),
            }
        } else {
            match result.structured_content {
                Some(value) => CallToolResult::structured(value),
                None => CallToolResult::success(content),
            }
        };
        Ok(CallToolResponse::Complete(result))
    }
}

fn request_context(context: &RequestContext<RoleServer>) -> Result<&McpRequestContext, ErrorData> {
    context
        .extensions
        .get::<axum::http::request::Parts>()
        .and_then(|parts| parts.extensions.get::<McpRequestContext>())
        .ok_or_else(|| {
            ErrorData::internal_error(
                "The authenticated MCP request context is unavailable.",
                None,
            )
        })
}

fn map_protocol_error(error: McpError) -> ErrorData {
    match error {
        McpError::InvalidArguments => {
            ErrorData::invalid_params("The tool arguments are invalid.", None)
        }
        McpError::ToolUnavailable | McpError::Denied => ErrorData::new(
            ErrorCode::METHOD_NOT_FOUND,
            "The requested tool is not available.",
            None,
        ),
        McpError::SnapshotUnavailable
        | McpError::SnapshotStale
        | McpError::StoreUnavailable
        | McpError::TargetUnavailable => runtime_unavailable(),
        McpError::InvalidInput
        | McpError::InvalidDefinition(_)
        | McpError::InvalidPolicy(_)
        | McpError::Forbidden
        | McpError::NotFound
        | McpError::NameConflict
        | McpError::Conflict
        | McpError::Unsupported
        | McpError::TargetRejected => {
            ErrorData::internal_error("The MCP request could not be completed.", None)
        }
    }
}

fn runtime_unavailable() -> ErrorData {
    ErrorData::internal_error("The MCP runtime is temporarily unavailable.", None)
}
