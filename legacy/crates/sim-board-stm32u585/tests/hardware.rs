//! The binary `u585-hardware` as a process: its stdout, stderr and exit status (the process binding of
//! [`sim_board_stm32u585::listing::hardware`], which the unit tests in `listing.rs` cover on every arm).

use std::process::Command;

use sim_board_stm32u585::listing;

#[test]
fn the_binary_prints_the_listing_of_every_assembly() {
    let out = Command::new(env!("CARGO_BIN_EXE_u585-hardware"))
        .output()
        .unwrap();
    let expected = listing::text(&listing::assemblies().unwrap());
    assert_eq!(
        (
            out.status.code(),
            String::from_utf8(out.stdout).unwrap(),
            out.stderr
        ),
        (Some(0), expected, Vec::new())
    );
}

#[test]
fn the_binary_refuses_arguments() {
    let out = Command::new(env!("CARGO_BIN_EXE_u585-hardware"))
        .arg("x")
        .output()
        .unwrap();
    assert_eq!(
        (
            out.status.code(),
            out.stdout,
            String::from_utf8(out.stderr).unwrap()
        ),
        (
            Some(2),
            Vec::new(),
            "u585-hardware: takes no arguments\n".to_owned()
        )
    );
}
