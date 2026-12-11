pub mod admin;
pub mod quota;

use std::process::ExitCode;

use crate::cli::Command;

pub fn execute(command: Command) -> ExitCode {
    match command {
        Command::Quota(command) => quota::execute(command),
        Command::Admin(command) => admin::execute(command),
    }
}

fn not_implemented(operation: &str) -> ExitCode {
    eprintln!("The command `tq {operation}` is not implemented yet.");
    ExitCode::FAILURE
}
