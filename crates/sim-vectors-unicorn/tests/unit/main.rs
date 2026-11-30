//! The binary `sim-vectors`, run (specs/planned/vectors-and-speed/vector-generator.md "The gate").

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
