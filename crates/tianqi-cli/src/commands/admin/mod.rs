pub mod recharge;

use std::process::ExitCode;

use clap::Subcommand;

use self::recharge::RechargeArgs;

#[derive(Debug, Subcommand)]
pub enum AdminCommand {
    /// Recharge a user's quota.
    Recharge(RechargeArgs),
}

pub fn execute(command: AdminCommand) -> ExitCode {
    match command {
        AdminCommand::Recharge(args) => recharge::execute(args),
    }
}
