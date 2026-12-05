//! The binary `sim-vectors`, run (specs/planned/vectors-and-speed/vector-generator.md "The gate").

// The unit tests' watchdog: 300 ms of CPU and 30 s of wall time per test (sim-test-support).
use sim_test_support as _;

use std::process::Command;

#[test]
fn the_binary_lists_the_classes_and_exits_with_the_commands_code() {
    let list = Command::new(env!("CARGO_BIN_EXE_sim-vectors"))
        .arg("list")
        .output()
        .unwrap();
    assert_eq!(list.status.code(), Some(0));
    let out = String::from_utf8(list.stdout).unwrap();
    assert!(
        out.lines().any(|l| l.starts_with("add-immediate: ")),
        "{out}"
    );
    let usage = Command::new(env!("CARGO_BIN_EXE_sim-vectors"))
        .output()
        .unwrap();
    assert_eq!(usage.status.code(), Some(2));
}

/// The tool's oracles start `qemu-system-arm` from PATH: without it, a host error names it.
#[test]
fn without_qemu_on_path_the_oracles_dont_start() {
    let conformance = Command::new(env!("CARGO_BIN_EXE_sim-vectors"))
        .arg("conformance")
        .env("PATH", "/nonexistent")
        .output()
        .unwrap();
    assert_eq!(conformance.status.code(), Some(2));
    let out = String::from_utf8(conformance.stdout).unwrap();
    assert!(out.contains("qemu-system-arm: "), "{out}");
}
