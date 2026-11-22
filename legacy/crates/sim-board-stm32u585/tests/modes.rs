//! Execution modes (specs/architecture/execution.md "Concepts"): every firmware of the board tests
//! (`tests/firmware/*.elf`) runs the same on the bench machine in every mode. Compared: the run's exits, time
//! and CPU cycles, the machine counters, the guest's semihosting output, the core registers, all of SRAM, and the
//! tier-independent JIT counters (blocks entered, with exact block statistics, and helper calls). Not compared:
//! the tier-dependent ones (translations, chained transitions, slow-path loads and stores, flushes).

use sim_board_stm32u585::{Assembly, Bench, CpuOnly, cli};
use sim_machine::EngineConfig;

mod modes_common;
use modes_common::{Observed, SUBSET, observe as observe_with};

/// Every firmware image of the board tests.
const FIRMWARE: [(&str, &[u8]); 24] = [
    ("probe", include_bytes!("firmware/probe.elf")),
    ("s2-const", include_bytes!("firmware/s2-const.elf")),
    (
        "s2-const-endless",
        include_bytes!("firmware/s2-const-endless.elf"),
    ),
    ("s2-ptr", include_bytes!("firmware/s2-ptr.elf")),
    ("s3-dma", include_bytes!("firmware/s3-dma.elf")),
    ("s3-timdma", include_bytes!("firmware/s3-timdma.elf")),
    ("s3-timer", include_bytes!("firmware/s3-timer.elf")),
    (
        "s3-multitimer",
        include_bytes!("firmware/s3-multitimer.elf"),
    ),
    ("s4", include_bytes!("firmware/s4.elf")),
    ("split-160mhz", include_bytes!("firmware/split-160mhz.elf")),
    ("frac-48mhz", include_bytes!("firmware/frac-48mhz.elf")),
    (
        "tim-dma-bases",
        include_bytes!("firmware/tim-dma-bases.elf"),
    ),
    ("tim-dma-bus", include_bytes!("firmware/tim-dma-bus.elf")),
    (
        "tim-dma-gated",
        include_bytes!("firmware/tim-dma-gated.elf"),
    ),
    ("tim-dma-irqs", include_bytes!("firmware/tim-dma-irqs.elf")),
    (
        "tim-dma-rearm",
        include_bytes!("firmware/tim-dma-rearm.elf"),
    ),
    (
        "tim-dma-reset",
        include_bytes!("firmware/tim-dma-reset.elf"),
    ),
    ("tim-dma-t0", include_bytes!("firmware/tim-dma-t0.elf")),
    ("tim-dma-t1", include_bytes!("firmware/tim-dma-t1.elf")),
    ("tim-dma-t2", include_bytes!("firmware/tim-dma-t2.elf")),
    (
        "tim-dma-usart",
        include_bytes!("firmware/tim-dma-usart.elf"),
    ),
    (
        "usart-traffic",
        include_bytes!("firmware/usart-traffic.elf"),
    ),
    ("probe (cpu only)", include_bytes!("firmware/probe.elf")),
    ("s4 (cpu only)", include_bytes!("firmware/s4.elf")),
];

/// Runs `elf` on a board of assembly `A` in `mode`.
fn observe<A: Assembly>(elf: &[u8], mode: EngineConfig) -> Observed {
    observe_with::<A>(elf, mode).0
}

#[test]
fn the_subset_of_the_settings_tests_is_part_of_the_firmware() {
    for entry in SUBSET {
        assert!(FIRMWARE.contains(&entry), "{} is in the list", entry.0);
    }
}

#[test]
fn every_board_firmware_runs_the_same_in_every_mode() {
    for (name, elf) in FIRMWARE {
        let observe = if name.ends_with("(cpu only)") {
            observe::<CpuOnly>
        } else {
            observe::<Bench>
        };
        let jit = observe(elf, EngineConfig::compile_first());
        assert!(jit.cpu_cycles > 0, "{name} ran");
        for mode in [EngineConfig::interpret_only(), EngineConfig::production()] {
            assert_eq!(observe(elf, mode), jit, "{name}: {mode:?} vs jit");
        }
    }
}

/// The command line selects the tiering (`--interpreter=`, `--threshold=`, `--workers=`; default production); output,
/// exit status and the tier-independent counters of `--stats` are the same in every tiering. A bad value is an error.
#[test]
fn the_command_line_selects_the_execution_mode() {
    const S4: &[u8] = include_bytes!("firmware/s4.elf");
    let run = |args: &[&str]| {
        let args: Vec<String> = args.iter().map(|a| (*a).to_owned()).collect();
        cli::<Bench, _>(&args, |_| Ok::<_, String>(S4.to_vec()))
    };
    let jit = run(&["--stats", "--interpreter=off", "s4.elf"]);
    let interpreted = run(&["--threshold=never", "--stats", "s4.elf"]);
    let hybrid = run(&[
        "--stats",
        "--interpreter=on",
        "--threshold=1",
        "--workers=1",
        "s4.elf",
    ]);
    let default = run(&["--stats", "s4.elf"]);
    assert_eq!((jit.code, &jit.stdout), (0, &default.stdout));
    assert_eq!((interpreted.code, &interpreted.stdout), (0, &jit.stdout));
    assert_eq!((hybrid.code, &hybrid.stdout), (0, &jit.stdout));
    let independent = |stderr: &[u8]| {
        let line = String::from_utf8(stderr.to_vec()).unwrap();
        line.split_whitespace()
            .filter(|kv| {
                [
                    "sim_ps=",
                    "cpu_cycles=",
                    "blocks=",
                    "helper_calls=",
                    "mmio=",
                ]
                .iter()
                .any(|k| kv.starts_with(k))
            })
            .map(str::to_owned)
            .collect::<Vec<_>>()
    };
    assert_eq!(independent(&interpreted.stderr), independent(&jit.stderr));
    assert_eq!(independent(&hybrid.stderr), independent(&jit.stderr));
    assert_eq!(independent(&default.stderr), independent(&jit.stderr));
    assert_eq!(independent(&jit.stderr).len(), 5);
    let unknown = run(&["--threshold=fast", "s4.elf"]);
    assert_eq!(
        (unknown.code, String::from_utf8(unknown.stderr).unwrap()),
        (
            2,
            "u585-bench: --threshold=fast: expected a whole number in range\n".to_owned()
        )
    );
}
