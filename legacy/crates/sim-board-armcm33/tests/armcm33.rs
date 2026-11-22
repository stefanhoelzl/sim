//! The generic `ARMCM33` machine and its `armcm33` binary: ROM0 at 0, vector table at VTOR 0,
//! RAM0 at `0x2000_0000`, exit through semihosting.

use std::process::Command;

use sim_board::cli;
use sim_board_armcm33::Armcm33;
use sim_loader::test_elf::{EM_ARM, ElfBuilder, Ph};

// movs r0,#0x18; ldr r1,=0x20026 (ADP_Stopped_ApplicationExit); bkpt 0xab; literal pool
const EXIT: &[u8] = &[
    0x18, 0x20, 0x01, 0x49, 0xab, 0xbe, 0x00, 0x00, 0x26, 0x00, 0x02, 0x00,
];

/// An ELF with a vector table at 0 (initial SP at the end of RAM0, reset at the program) and `EXIT` at 0x10.
fn elf() -> Vec<u8> {
    let mut rom: Vec<u8> = [0x2002_0000, 0x11]
        .iter()
        .flat_map(|w: &u32| w.to_le_bytes())
        .collect();
    rom.resize(0x10, 0);
    rom.extend_from_slice(EXIT);
    let mut b = ElfBuilder::new(EM_ARM);
    b.phs = vec![Ph::load(0, 0, &rom, 0x40)];
    b.build()
}

/// A reader that finds the ELF of `elf` at every path.
#[expect(
    clippy::unnecessary_wraps,
    reason = "the reader type of `cli`, which never fails here"
)]
fn read_elf(_: &str) -> Result<Vec<u8>, String> {
    Ok(elf())
}

#[test]
fn the_machine_boots_from_the_vector_table_at_zero_and_exits_through_semihosting() {
    let o = cli::<Armcm33, String>(&["fw.elf".to_owned()], read_elf);
    assert_eq!(o.code, 0, "{}", String::from_utf8_lossy(&o.stderr));
}

#[test]
fn the_binary_runs_a_file() {
    let path = std::path::PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("armcm33_exit.elf");
    std::fs::write(&path, elf()).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_armcm33"))
        .arg(&path)
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(0));
    assert!(out.stdout.is_empty() && out.stderr.is_empty());
}

#[test]
fn d89a_the_binary_prints_the_help_of_its_assembly() {
    let out = Command::new(env!("CARGO_BIN_EXE_armcm33"))
        .args(["--help", "fw.elf"])
        .output()
        .unwrap();
    let want = cli::<Armcm33, String>(&["--help".to_owned(), "fw.elf".to_owned()], read_elf);
    assert_eq!(want.code, 0);
    assert_eq!(
        (out.status.code(), out.stdout, out.stderr),
        (Some(0), want.stdout, want.stderr)
    );
}
