use std::process::ExitCode;

use clap::Subcommand;

#[derive(Debug, Subcommand)]
pub enum QuotaCommand {
    /// Show a user's quota.
    Show {
        /// Stable user identifier.
        #[arg(long, value_name = "USER_ID")]
        user_id: String,
    },
}

pub fn execute(command: QuotaCommand) -> ExitCode {
    match command {
        QuotaCommand::Show { .. } => super::not_implemented("quota show"),
    }
}
