//! The binary `sim-vectors`, run: its commands' exit codes.

// The unit tests' watchdog: 300 ms of CPU and 30 s of wall time per test (sim-test-support).
use sim_test_support as _;

use std::process::Command;

/// `list` names the classes and exits 0; no command is a usage error, 2.
#[test]
fn the_binary_lists_the_classes_and_exits_with_the_commands_code() {
    let list = Command::new(env!("CARGO_BIN_EXE_sim-vectors"))
        .arg("list")
        .output()
        .expect("the binary runs");
    assert_eq!(list.status.code(), Some(0));
    let out = String::from_utf8(list.stdout).expect("the output is utf-8");
    assert!(
        out.lines().any(|l| l.starts_with("add-immediate: ")),
        "{out}"
    );
    let usage = Command::new(env!("CARGO_BIN_EXE_sim-vectors"))
        .output()
        .expect("the binary runs");
    assert_eq!(usage.status.code(), Some(2));
}
