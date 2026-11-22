//! The `--for=` simulated-time budget of the board command lines and the `u585-full` binary.

use std::process::Command;

use sim_board_stm32u585::{CpuOnly, Full, cli};
use sim_loader::test_elf::{EM_ARM, ElfBuilder, Ph};

const FLASH: u32 = 0x0800_0000;
// b . (a program that never exits)
const SPIN: &[u8] = &[0xfe, 0xe7];
// movs r0,#0x18; ldr r1,=0x20026 (ADP_Stopped_ApplicationExit); bkpt 0xab; literal pool
const EXIT: &[u8] = &[
    0x18, 0x20, 0x01, 0x49, 0xab, 0xbe, 0x00, 0x00, 0x26, 0x00, 0x02, 0x00,
];
// udf #0, also as the HardFault handler: a fault in HardFault locks up
const UDF: &[u8] = &[0x00, 0xde];

/// An ELF with a vector table (reset, NMI and `HardFault` at the program) and `prog` at `0x0800_0010`.
fn elf(prog: &[u8]) -> Vec<u8> {
    let entry = FLASH + 0x10 + 1;
    let mut flash: Vec<u8> = [0x200C_0000, entry, entry, entry]
        .iter()
        .flat_map(|w: &u32| w.to_le_bytes())
        .collect();
    flash.extend_from_slice(prog);
    let mut b = ElfBuilder::new(EM_ARM);
    b.phs = vec![Ph::load(FLASH, FLASH, &flash, 0x40)];
    b.build()
}

fn args(a: &[&str]) -> Vec<String> {
    a.iter().map(|s| (*s).to_owned()).collect()
}

#[test]
fn a_run_that_uses_up_its_budget_ends_with_status_0() {
    // 250 ms is two full 100 ms slices and a 50 ms one.
    let o = cli::<CpuOnly, String>(&args(&["--for=250ms", "fw.elf"]), |_| Ok(elf(SPIN)));
    assert_eq!((o.code, o.stdout, o.stderr), (0, vec![], vec![]));
    let o = cli::<Full, String>(&args(&["--for=1ms", "--stats", "fw.elf"]), |_| {
        Ok(elf(SPIN))
    });
    assert_eq!(o.code, 0);
    assert!(
        String::from_utf8(o.stderr)
            .unwrap()
            .contains("sim_ps=1000000000 ")
    );
    // An unreadable file is the same failure on this assembly's instantiation of the command line.
    let o = cli::<Full, String>(&args(&["--for=1ms", "fw.elf"]), |p| {
        Err(format!("cannot read {p}"))
    });
    assert_eq!(o.code, 2);
}

#[test]
fn a_guest_that_ends_inside_the_budget_keeps_its_outcome() {
    let o = cli::<CpuOnly, String>(&args(&["--for=1s", "fw.elf"]), |_| Ok(elf(EXIT)));
    assert_eq!(o.code, 0);
    let o = cli::<CpuOnly, String>(&args(&["--for=1s", "fw.elf"]), |_| Ok(elf(UDF)));
    assert_eq!(o.code, 2);
}

#[test]
fn a_bad_budget_or_a_budget_with_a_debugger_is_a_usage_error() {
    for bad in [
        "--for=5",
        "--for=1h",
        "--for=0s",
        "--for=18446744073709551615s",
        "--for=18446744073709551ms",
    ] {
        let o = cli::<CpuOnly, String>(&args(&[bad, "fw.elf"]), |_| Ok(elf(SPIN)));
        let message = String::from_utf8(o.stderr).unwrap();
        assert!(message.contains(": bad duration"), "{bad}: {message}");
        assert_eq!(o.code, 2);
    }
    let o = cli::<CpuOnly, String>(&args(&["--for=1s", "--gdb=0", "fw.elf"]), |_| Ok(elf(SPIN)));
    let message = String::from_utf8(o.stderr).unwrap();
    assert!(
        message.contains("--for= and --gdb= exclude each other"),
        "{message}"
    );
}

#[test]
fn the_full_binary_runs_a_file_for_its_budget() {
    let path = std::path::PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("u585_full_spin.elf");
    std::fs::write(&path, elf(SPIN)).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_u585-full"))
        .arg("--for=2ms")
        .arg(&path)
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(0));
    assert!(out.stdout.is_empty() && out.stderr.is_empty());
}
