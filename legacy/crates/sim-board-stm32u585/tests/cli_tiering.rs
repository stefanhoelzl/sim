//! The tiering options of the command lines beyond their values (execution.md "Concepts", "Lockstep"):
//! contradictions, irrelevant settings, the removed `--mode=`, and every combination, `--lockstep=` included, running
//! a program to the same result as the default.

use sim_board_stm32u585::{CpuOnly, Outcome, cli};
use sim_loader::test_elf::{EM_ARM, ElfBuilder, Ph};

const FLASH: u32 = 0x0800_0000;

// ldr r2,=20000; 1: subs r2,#1; bne 1b; movs r0,#4 (SYS_WRITE0); adr r1,msg; bkpt 0xab;
// movs r0,#0x18 (SYS_EXIT); ldr r1,=0x20026; bkpt 0xab; msg: .asciz "ok\n"; literal pool
const LOOP_PROG: &[u8] = &[
    0x05, 0x4a, 0x01, 0x3a, 0xfd, 0xd1, 0x04, 0x20, 0x02, 0xa1, 0xab, 0xbe, 0x18, 0x20, 0x03, 0x49,
    0xab, 0xbe, 0x00, 0x00, b'o', b'k', b'\n', 0x00, 0x20, 0x4e, 0x00, 0x00, 0x26, 0x00, 0x02,
    0x00,
];

/// An ELF with the vector table and `LOOP_PROG` at `0x0800_0010`.
fn elf() -> Vec<u8> {
    let entry = FLASH + 0x10 + 1;
    let mut flash: Vec<u8> = [0x200C_0000, entry, entry, entry]
        .iter()
        .flat_map(|w: &u32| w.to_le_bytes())
        .collect();
    flash.extend_from_slice(LOOP_PROG);
    let mut b = ElfBuilder::new(EM_ARM);
    b.phs = vec![Ph::load(FLASH, FLASH, &flash, 0x40)];
    b.build()
}

fn run(args: &[&str]) -> Outcome {
    let args: Vec<String> = args.iter().map(|a| (*a).to_owned()).collect();
    cli::<CpuOnly, _>(&args, |p| {
        if p == "fw.elf" {
            Ok(elf())
        } else {
            Err(format!("cannot read {p}"))
        }
    })
}

fn stderr(o: &Outcome) -> String {
    String::from_utf8_lossy(&o.stderr).into_owned()
}

/// What the tiering does not change: exit status, output, simulated time, CPU cycles and blocks entered.
fn tier_independent(o: &Outcome) -> (u8, Vec<u8>, Vec<String>) {
    let stats = stderr(o);
    let counters = stats
        .split_whitespace()
        .filter(|kv| {
            ["sim_ps=", "cpu_cycles=", "blocks="]
                .iter()
                .any(|k| kv.starts_with(k))
        })
        .map(str::to_owned)
        .collect();
    (o.code, o.stdout.clone(), counters)
}

#[test]
fn a_contradiction_is_an_error_whatever_the_order() {
    let message =
        "u585-cpu-only: the interpreter is off and the threshold is never: no block could run\n";
    for args in [
        ["--interpreter=off", "--threshold=never", "fw.elf"],
        ["--threshold=never", "--interpreter=off", "fw.elf"],
    ] {
        let o = run(&args);
        assert_eq!((o.code, stderr(&o)), (2, message.to_owned()), "{args:?}");
    }
    // The last interpreter setting wins, so this is no contradiction.
    let o = run(&[
        "--interpreter=off",
        "--interpreter=on",
        "--threshold=never",
        "fw.elf",
    ]);
    assert_eq!((o.code, o.stdout.as_slice()), (0, b"ok\n".as_slice()));
}

#[test]
fn a_setting_the_others_make_irrelevant_is_ignored() {
    for args in [
        ["--interpreter=off", "--workers=0", "--lockstep=5", "fw.elf"],
        ["--threshold=never", "--workers=3", "--lockstep=0", "fw.elf"],
        ["--workers=0", "--lockstep=1", "--interpreter=on", "fw.elf"],
    ] {
        let o = run(&args);
        assert_eq!(
            (o.code, o.stdout.as_slice()),
            (0, b"ok\n".as_slice()),
            "{args:?}"
        );
    }
}

#[test]
fn the_removed_mode_option_and_other_unknown_options_are_errors() {
    for option in ["--mode=jit", "--mode", "--workers", "--lockstep", "--turbo"] {
        let o = run(&[option, "fw.elf"]);
        assert_eq!(
            (o.code, stderr(&o)),
            (2, format!("u585-cpu-only: unknown option {option}\n"))
        );
    }
}

/// Every combination of the options, lockstep with latency 0, 1 and 1024 among them, behaves as the default.
#[test]
fn every_tiering_runs_the_program_to_the_default_result() {
    let default = run(&["--stats", "fw.elf"]);
    assert_eq!(
        (default.code, default.stdout.as_slice()),
        (0, b"ok\n".as_slice())
    );
    let expected = tier_independent(&default);
    assert_eq!(expected.2.len(), 3);
    for args in [
        &["--interpreter=off"][..],
        &["--interpreter=off", "--threshold=never", "--interpreter=on"],
        &["--threshold=never"],
        &["--workers=0", "--threshold=1"],
        &["--workers=0", "--threshold=3"],
        &["--workers=2", "--threshold=2"],
        &["--lockstep=0"],
        &["--lockstep=1"],
        &["--lockstep=1024"],
        &["--workers=2", "--threshold=3", "--lockstep=1"],
    ] {
        let mut all = vec!["--stats"];
        all.extend_from_slice(args);
        all.push("fw.elf");
        assert_eq!(tier_independent(&run(&all)), expected, "{args:?}");
    }
}

/// `--lockstep=L` is repeatable: the same run twice gives the same counters including the tier-dependent ones
/// (translations, interpreted executions), which a free-running worker does not.
#[test]
fn lockstep_makes_the_tier_dependent_counters_repeatable() {
    let stat = |o: &Outcome, key: &str| -> u64 {
        stderr(o)
            .split_whitespace()
            .find_map(|kv| kv.strip_prefix(key)?.strip_prefix('='))
            .and_then(|v| v.parse().ok())
            .unwrap_or(u64::MAX)
    };
    for latency in ["--lockstep=0", "--lockstep=1", "--lockstep=1024"] {
        let (a, b) = (
            run(&["--stats", latency, "fw.elf"]),
            run(&["--stats", latency, "fw.elf"]),
        );
        assert_eq!(a.code, 0, "{latency}");
        for key in ["translations", "interpreted", "flushes", "chained"] {
            assert_eq!(stat(&a, key), stat(&b, key), "{latency} {key}");
            assert_ne!(stat(&a, key), u64::MAX, "{latency} {key} is reported");
        }
    }
    // L = 1024 on a 20 000-iteration loop of one block: the block is interpreted for the latency, then compiled.
    let late = run(&["--stats", "--lockstep=1024", "fw.elf"]);
    let early = run(&["--stats", "--lockstep=0", "fw.elf"]);
    assert!(stat(&late, "interpreted") > stat(&early, "interpreted"));
    assert!(stat(&late, "translations") > 0);
}
