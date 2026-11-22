//! The tiering options of the command lines (specs/architecture/execution.md "Concepts"): `--workers=N`,
//! `--interpreter=on|off`, `--threshold=K|never` and `--lockstep=L`. Every value is accepted (the run then fails at
//! reading the file, after the options were parsed), a bad one is an error naming it, a contradiction is an error,
//! and the last one given wins.

use sim_board_stm32u585::{CpuOnly, cli};

/// The outcome of `u585-cpu-only` with `args` when no file can be read.
fn run(args: &[&str]) -> (u8, String) {
    let args: Vec<String> = args.iter().map(|a| (*a).to_owned()).collect();
    let out = cli::<CpuOnly, _>(&args, |p| Err::<Vec<u8>, _>(format!("cannot read {p}")));
    (out.code, String::from_utf8_lossy(&out.stderr).into_owned())
}

#[test]
fn each_option_value_is_accepted() {
    for option in [
        "--interpreter=on",
        "--interpreter=off",
        "--threshold=1",
        "--threshold=4294967295",
        "--threshold=never",
        "--workers=0",
        "--workers=2",
        "--workers=65535",
        "--lockstep=0",
        "--lockstep=1024",
    ] {
        assert_eq!(
            run(&[option, "fw.elf"]),
            (2, "u585-cpu-only: fw.elf: cannot read fw.elf\n".to_owned()),
            "{option}"
        );
    }
}

#[test]
fn a_bad_value_is_an_error_naming_it_even_after_a_valid_one() {
    for (valid, bad, message) in [
        (
            "--interpreter=on",
            "--interpreter=maybe",
            "--interpreter=maybe: expected on or off",
        ),
        (
            "--threshold=never",
            "--threshold=0",
            "--threshold=0: expected a whole number in range",
        ),
        (
            "--threshold=2",
            "--threshold=fast",
            "--threshold=fast: expected a whole number in range",
        ),
        (
            "--workers=1",
            "--workers=65536",
            "--workers=65536: expected a whole number in range",
        ),
        (
            "--lockstep=1",
            "--lockstep=-1",
            "--lockstep=-1: expected a whole number in range",
        ),
    ] {
        assert_eq!(
            run(&[valid, bad, "fw.elf"]),
            (2, format!("u585-cpu-only: {message}\n"))
        );
    }
}
