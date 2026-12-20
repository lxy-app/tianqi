use clap::{Parser, Subcommand};

use crate::commands::{admin::AdminCommand, quota::QuotaCommand};

#[derive(Debug, Parser)]
#[command(
    name = "tq",
    version,
    about = "Tianqi CLI for Harness operations",
    subcommand_required = true,
    arg_required_else_help = true
)]
pub struct Cli {
    #[command(subcommand)]
    pub command: Command,
}

#[derive(Debug, Subcommand)]
pub enum Command {
    /// Query user quota.
    #[command(subcommand)]
    Quota(QuotaCommand),
    /// Perform administrative operations.
    #[command(subcommand)]
    Admin(AdminCommand),
}

#[cfg(test)]
mod tests {
    use clap::CommandFactory;

    use super::*;

    #[test]
    fn command_definition_is_valid() {
        Cli::command().debug_assert();
    }
}
