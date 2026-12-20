use std::process::ExitCode;

use clap::Args;

#[derive(Debug, Args)]
pub struct RechargeArgs {
    /// Stable user identifier.
    #[arg(long, value_name = "USER_ID")]
    pub user_id: String,
    /// Recharge amount; its unit and validation are defined by the future API contract.
    #[arg(long, value_name = "AMOUNT")]
    pub amount: String,
}

pub fn execute(_args: RechargeArgs) -> ExitCode {
    super::super::not_implemented("admin recharge")
}
