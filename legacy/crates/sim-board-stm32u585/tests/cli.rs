//! The `u585-cpu-only` command line (`sim_board_stm32u585::cli` and the binary): hand-assembled Thumb programs
//! after a vector table whose reset, NMI and `HardFault` vectors all point at the program.

use std::process::Command;

use sim_board_stm32u585::{CpuOnly, cli};
use sim_loader::test_elf::{EM_ARM, ElfBuilder, Ph};

const FLASH: u32 = 0x0800_0000;

// movs r0,#4 (SYS_WRITE0); adr r1,msg; bkpt 0xab; movs r0,#0x18 (SYS_EXIT); ldr r1,=0x20026; bkpt 0xab;
// msg: .asciz "ok\n"; literal pool
const OK_PROG: &[u8] = &[
    0x04, 0x20, 0x02, 0xa1, 0xab, 0xbe, 0x18, 0x20, 0x01, 0x49, 0xab, 0xbe, b'o', b'k', b'\n',
    0x00, 0x26, 0x00, 0x02, 0x00,
];
// ldr r2,=200000; 1: subs r2,#1; bne 1b (4 cycles per pass: 200 ms at 4 MHz, several run slices);
// movs r0,#0x18; ldr r1,=0x20026; bkpt 0xab; literal pool
const SLOW_PROG: &[u8] = &[
    0x02, 0x4a, 0x01, 0x3a, 0xfd, 0xd1, 0x18, 0x20, 0x01, 0x49, 0xab, 0xbe, 0x40, 0x0d, 0x03, 0x00,
    0x26, 0x00, 0x02, 0x00,
];
// movs r0,#0x18; ldr r1,=0x20023 (ADP_Stopped_RunTimeErrorUnknown); bkpt 0xab
const FAIL_PROG: &[u8] = &[
    0x18, 0x20, 0x01, 0x49, 0xab, 0xbe, 0x00, 0x00, 0x23, 0x00, 0x02, 0x00,
];
// movs r0,#4 (SYS_WRITE0); mov.w r1,#0x60000000 (no memory there); bkpt 0xab
const BAD_POINTER_PROG: &[u8] = &[0x04, 0x20, 0x4f, 0xf0, 0xc0, 0x41, 0xab, 0xbe];
// bkpt 0x01 (not a semihosting call: the probe leaves the core halted)
const BKPT1_PROG: &[u8] = &[0x01, 0xbe];
// udf #0, also as the HardFault handler: a fault in HardFault locks up
const UDF_PROG: &[u8] = &[0x00, 0xde];

/// An ELF with the vector table and `prog` at `0x0800_0010` (in a 64-byte segment).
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

fn run(args: &[&str], file: &[u8]) -> sim_board_stm32u585::Outcome {
    let args: Vec<String> = args.iter().map(|a| (*a).to_owned()).collect();
    cli::<CpuOnly, _>(&args, |p| {
        if p == "fw.elf" {
            Ok(file.to_vec())
        } else {
            Err(format!("cannot read {p}"))
        }
    })
}

fn stderr(o: &sim_board_stm32u585::Outcome) -> String {
    String::from_utf8_lossy(&o.stderr).into_owned()
}

#[test]
fn a_run_prints_the_guest_output_and_exits_with_its_status() {
    let o = run(&["fw.elf"], &elf(OK_PROG));
    assert_eq!((o.code, o.stdout.as_slice()), (0, b"ok\n".as_slice()));
    assert_eq!(stderr(&o), "");
    let o = run(&["fw.elf"], &elf(FAIL_PROG));
    assert_eq!(o.code, 1, "a stop reason other than ApplicationExit");
}

#[test]
fn a_run_goes_on_until_the_guest_exits() {
    let o = run(&["--stats", "fw.elf"], &elf(SLOW_PROG));
    assert_eq!(o.code, 0);
    let stats = stderr(&o);
    let sim_ps: u64 = stats
        .split_whitespace()
        .find_map(|kv| kv.strip_prefix("sim_ps="))
        .and_then(|v| v.parse().ok())
        .unwrap();
    assert!(sim_ps > 200_000_000_000, "200 ms of loop at 4 MHz: {stats}");
}

#[test]
fn stats_report_time_cycles_and_counters() {
    let o = run(&["--stats", "fw.elf"], &elf(OK_PROG));
    assert_eq!(o.code, 0);
    let line = stderr(&o);
    assert!(line.starts_with("SIM-STATS sim_ps="), "{line}");
    assert!(line.ends_with("SIM-CORE exception=0 lockup=0\n"), "{line}");
    for key in [
        " cpu_cycles=",
        " blocks=",
        " chained=",
        " translations=",
        " flushes=0",
        " slow_loads=",
        " slow_stores=",
        " helper_calls=",
        " deliveries=",
        " mmio=",
        " timers=",
        " commits=",
    ] {
        assert!(line.contains(key), "{key} in {line}");
    }
    assert!(line.ends_with('\n'));
}

#[test]
fn a_run_that_stops_without_an_exit_request_fails() {
    let o = run(&["fw.elf"], &elf(BKPT1_PROG));
    assert_eq!(o.code, 2);
    let msg = stderr(&o);
    assert!(
        msg.starts_with("u585-cpu-only: fw.elf: stopped: Ok(Halted) at pc 0x08000010"),
        "{msg}"
    );
    let o = run(&["fw.elf"], &elf(BAD_POINTER_PROG));
    assert_eq!(o.code, 2);
    assert!(stderr(&o).contains("(semihosting: "), "{}", stderr(&o));
    let o = run(&["fw.elf"], &elf(UDF_PROG));
    assert_eq!(o.code, 2);
    assert!(
        stderr(&o).contains(": stopped: Ok(Lockup) at pc "),
        "{}",
        stderr(&o)
    );
    let o = run(&["--stats", "fw.elf"], &elf(UDF_PROG));
    assert!(
        stderr(&o).ends_with("SIM-CORE exception=3 lockup=1\n"),
        "a locked-up run ends in HardFault: {}",
        stderr(&o)
    );
}

#[test]
fn bad_command_lines_and_files_are_reported() {
    let o = run(&[], &[]);
    assert_eq!(
        (o.code, stderr(&o)),
        (
            2,
            "usage: u585-cpu-only [--stats] <firmware.elf>\n".to_owned()
        )
    );
    assert_eq!(run(&["a.elf", "b.elf"], &[]).code, 2);
    let o = run(&["missing.elf"], &[]);
    assert_eq!(
        stderr(&o),
        "u585-cpu-only: missing.elf: cannot read missing.elf\n"
    );
    let o = run(&["fw.elf"], b"not an elf");
    assert!(
        stderr(&o).starts_with("u585-cpu-only: fw.elf: malformed ELF32 file"),
        "{}",
        stderr(&o)
    );
    let mut outside = ElfBuilder::new(EM_ARM);
    outside.phs = vec![Ph::load(0x6000_0000, 0x6000_0000, &[0; 4], 4)];
    let o = run(&["fw.elf"], &outside.build());
    assert_eq!(
        stderr(&o),
        "u585-cpu-only: fw.elf: segment at 0x60000000 (4 bytes) is outside the memory map\n"
    );
}

#[test]
fn the_binary_runs_a_file() {
    let path = std::path::PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("u585_ok.elf");
    std::fs::write(&path, elf(OK_PROG)).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_u585-cpu-only"))
        .arg(&path)
        .output()
        .unwrap();
    assert_eq!(
        (out.status.code(), out.stdout.as_slice()),
        (Some(0), b"ok\n".as_slice())
    );
}
