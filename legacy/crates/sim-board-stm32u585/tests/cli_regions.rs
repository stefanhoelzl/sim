//! The `--regions=on|off` option of the command lines (A-regions-switch): an engine setting that never changes the
//! guest behavior, and a bad value is an error.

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

/// What the option does not change: exit status, output, simulated time and CPU cycles.
fn behavior(o: &Outcome) -> (u8, Vec<u8>, Vec<String>) {
    let stats = String::from_utf8_lossy(&o.stderr).into_owned();
    let counters = stats
        .split_whitespace()
        .filter(|kv| ["sim_ps=", "cpu_cycles="].iter().any(|k| kv.starts_with(k)))
        .map(str::to_owned)
        .collect();
    (o.code, o.stdout.clone(), counters)
}

#[test]
fn regions_on_and_off_run_to_the_default_result() {
    let expected = behavior(&run(&["--stats", "fw.elf"]));
    assert_eq!(expected.2.len(), 2);
    for value in ["on", "off"] {
        let option = format!("--regions={value}");
        let o = run(&["--stats", &option, "fw.elf"]);
        assert_eq!(behavior(&o), expected, "{option}");
    }
}

#[test]
fn a_bad_regions_value_is_an_error() {
    let o = run(&["--regions=sometimes", "fw.elf"]);
    assert_eq!(
        (o.code, String::from_utf8_lossy(&o.stderr).into_owned()),
        (
            2,
            "u585-cpu-only: --regions=sometimes: expected on or off\n".to_owned()
        )
    );
}
