use std::process::{Command, Output};

fn run(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_tq"))
        .args(args)
        .output()
        .expect("tq binary should run")
}

#[test]
fn help_lists_the_command_groups() {
    let output = run(&["--help"]);

    assert!(output.status.success());
    let stdout = String::from_utf8(output.stdout).expect("help should be UTF-8");
    assert!(stdout.contains("Usage: tq"));
    assert!(stdout.contains("quota"));
    assert!(stdout.contains("admin"));
}

#[test]
fn version_uses_the_short_binary_name() {
    let output = run(&["--version"]);

    assert!(output.status.success());
    let stdout = String::from_utf8(output.stdout).expect("version should be UTF-8");
    assert!(stdout.starts_with("tq "));
}

#[test]
fn quota_show_requires_a_user_id() {
    let output = run(&["quota", "show"]);

    assert!(!output.status.success());
    let stderr = String::from_utf8(output.stderr).expect("error should be UTF-8");
    assert!(stderr.contains("--user-id"));
}

#[test]
fn placeholder_commands_never_report_success() {
    let cases = [
        (
            &["quota", "show", "--user-id", "user-1"][..],
            "tq quota show",
        ),
        (
            &["admin", "recharge", "--user-id", "user-1", "--amount", "10"][..],
            "tq admin recharge",
        ),
    ];

    for (args, operation) in cases {
        let output = run(args);

        assert_eq!(output.status.code(), Some(1));
        let stderr = String::from_utf8(output.stderr).expect("error should be UTF-8");
        assert!(stderr.contains(operation));
        assert!(stderr.contains("not implemented"));
    }
}
