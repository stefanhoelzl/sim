//! `--hclk=` of the CPU-only command line: the same guest work at another fixed core clock (benchmark S1 at
//! 160 MHz, tools/bench/README.md).

#![expect(
    clippy::unwrap_used,
    reason = "test helpers outside #[test] fns; a failed unwrap is a test failure"
)]

use sim_board_stm32u585::{Assembly, Bench, CpuOnly, Outcome, cli};
use sim_loader::test_elf::{EM_ARM, ElfBuilder, Ph};

const FLASH: u32 = 0x0800_0000;

// ldr r2,=200000; 1: subs r2,#1; bne 1b; movs r0,#0x18; ldr r1,=0x20026; bkpt 0xab; literal pool
const LOOP_PROG: &[u8] = &[
    0x02, 0x4a, 0x01, 0x3a, 0xfd, 0xd1, 0x18, 0x20, 0x01, 0x49, 0xab, 0xbe, 0x40, 0x0d, 0x03, 0x00,
    0x26, 0x00, 0x02, 0x00,
];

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

fn run<A: Assembly>(args: &[&str]) -> Outcome {
    let args: Vec<String> = args.iter().map(|a| (*a).to_owned()).collect();
    cli::<A, _>(&args, |p| {
        if p == "fw.elf" {
            Ok(elf())
        } else {
            Err(format!("cannot read {p}"))
        }
    })
}

fn stat(o: &Outcome, key: &str) -> u64 {
    String::from_utf8_lossy(&o.stderr)
        .split_whitespace()
        .find_map(|kv| kv.strip_prefix(key)?.strip_prefix('='))
        .and_then(|v| v.parse().ok())
        .unwrap()
}

fn message(o: &Outcome) -> String {
    String::from_utf8_lossy(&o.stderr).into_owned()
}

#[test]
fn a_faster_core_clock_runs_the_same_cycles_in_proportionally_less_time() {
    let base = run::<CpuOnly>(&["--stats", "fw.elf"]);
    for (option, factor) in [
        ("--hclk=160MHz", 40),
        ("--hclk=16000kHz", 4),
        ("--hclk=8000000Hz", 2),
        ("--hclk=4MHz", 1),
    ] {
        let fast = run::<CpuOnly>(&["--stats", option, "fw.elf"]);
        assert_eq!(fast.code, 0, "{option}: {}", message(&fast));
        assert_eq!(
            stat(&fast, "cpu_cycles"),
            stat(&base, "cpu_cycles"),
            "{option}"
        );
        assert_eq!(
            stat(&fast, "sim_ps") * factor,
            stat(&base, "sim_ps"),
            "{option}"
        );
    }
}

#[test]
fn bad_frequencies_and_machines_without_a_fixed_clock_are_reported() {
    for bad in [
        "--hclk=",
        "--hclk=160",
        "--hclk=MHz",
        "--hclk=0MHz",
        "--hclk=1GHz",
        "--hclk=1.5MHz",
        "--hclk=99999999999999MHz",
    ] {
        let o = run::<CpuOnly>(&[bad, "fw.elf"]);
        assert_eq!(o.code, 2, "{bad}");
        assert!(
            message(&o).starts_with("u585-cpu-only: bad frequency "),
            "{bad}: {}",
            message(&o)
        );
    }
    let o = run::<Bench>(&["--hclk=160MHz", "fw.elf"]);
    assert_eq!(o.code, 2);
    assert_eq!(
        message(&o),
        "u585-bench: --hclk=: the RCC model clocks this machine\n"
    );
}
