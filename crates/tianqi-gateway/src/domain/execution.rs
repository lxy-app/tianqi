#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum McpExecutionStatus {
    Pending,
    Succeeded,
    Failed,
}

impl McpExecutionStatus {
    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Succeeded => "succeeded",
            Self::Failed => "failed",
        }
    }
}
