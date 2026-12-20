use crate::domain::{mcp::McpAssetError, policy::McpPolicyError};

#[derive(Clone, Copy, Debug, Eq, PartialEq, thiserror::Error)]
pub(crate) enum McpError {
    #[error("the management role is missing")]
    Forbidden,
    #[error("the MCP asset was not found")]
    NotFound,
    #[error("the MCP request is invalid")]
    InvalidInput,
    #[error("the MCP definition is invalid: {0}")]
    InvalidDefinition(McpAssetError),
    #[error("the MCP policy is invalid: {0}")]
    InvalidPolicy(McpPolicyError),
    #[error("the MCP asset name is already registered")]
    NameConflict,
    #[error("the MCP asset or its references changed")]
    Conflict,
    #[error("the MCP capability is not supported in this phase")]
    Unsupported,
    #[error("the MCP REST target was rejected")]
    TargetRejected,
    #[error("the MCP REST target could not be validated")]
    TargetUnavailable,
    #[error("MCP storage is unavailable")]
    StoreUnavailable,
    #[error("the MCP execution was denied")]
    Denied,
    #[error("the MCP tool is unavailable")]
    ToolUnavailable,
    #[error("the MCP snapshot is unavailable")]
    SnapshotUnavailable,
    #[error("the MCP snapshot is stale")]
    SnapshotStale,
    #[error("the MCP tool arguments are invalid")]
    InvalidArguments,
}
