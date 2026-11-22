//! The U585 bench machine (`Bench`) with the benchmark firmware's own startup, output and u585 platform
//! layer: `tests/firmware/*.elf`, built by `tests/firmware/gen.py` (benchmark S2 with 1000 iterations, and
//! `probe.c`).
#![expect(
    clippy::unwrap_used,
    reason = "test helpers outside #[test] fns; a failed unwrap is a test failure"
)]

use std::process::Command;

use sim_board_stm32u585::{Bench, Board, CpuOnly, RCC_IRQ, USART1_IRQ, cli};
use sim_loader::Image;
use sim_machine::{EngineConfig, Exit, Recorder};
use sim_profile::Counter;
use sim_semihost::MemConsole;
use sim_types::SimDuration;

const PROBE: &[u8] = include_bytes!("firmware/probe.elf");
const S2_CONST: &[u8] = include_bytes!("firmware/s2-const.elf");
const S2_PTR: &[u8] = include_bytes!("firmware/s2-ptr.elf");
const S4: &[u8] = include_bytes!("firmware/s4.elf");

/// The S2 iteration count of the test builds (gen.py `S2_ITERS`).
const S2_ITERS: u32 = 1000;

/// The S4 test build's function count (gen.py `S4_FUNCS`) and the value its `s4_run` returns for the seed
/// `0x1234_5678`: `matrix.s4_result(40, 0x12345678)` of `tools/bench/matrix.py`, the Python reference
/// implementation of the generated functions (the three competitors' runs of the full image agree with it).
const S4_FUNCS: u32 = 40;
const S4_RESULT: u32 = 0xf60e_c7f0;

/// What every USART1 ISR read returns in the S2 loop: the reset value (TCBGT, TXFE, TC, TXE;
/// USART-007-isr-reset-usart) plus TEACK (bit 21), which `CR1 = TE | UE` sets in the write instant
/// (USART-042-teack-mirror). The loop writes no TDR and leaves RE = 0.
const S2_ISR: u32 = 0x0280_00C0 | 1 << 21;

/// Runs `elf` on a fresh bench board until the guest exits; the exit code and the board.
fn run(elf: &[u8]) -> (i32, Board<MemConsole>) {
    let jit = EngineConfig::default();
    let mut board =
        Board::with_recorder(Bench::new(), MemConsole::new(), jit, Recorder::counting());
    board.load(&Image::from_elf(elf).unwrap()).unwrap();
    let slice = SimDuration::from_ps(1_000_000_000_000);
    for _ in 0..10 {
        match board.machine().run_for(slice).unwrap() {
            Exit::ProbeExit(code) => return (code, board),
            Exit::TimeReached => {}
            other => panic!("stopped: {other:?}"),
        }
    }
    panic!("no exit within 10 s of simulated time");
}

fn stdout(board: &Board<MemConsole>) -> String {
    String::from_utf8(board.semihosting().console().stdout.clone()).unwrap()
}

/// `acc` of `s2_mmio.c`'s loop when every status read returns `status`: per iteration
/// `acc = rotl(acc + status + i, 5) ^ status`.
fn s2_acc(iters: u32, status: u32) -> u32 {
    (0..iters).fold(0, |acc, i| {
        acc.wrapping_add(status).wrapping_add(i).rotate_left(5) ^ status
    })
}

#[test]
fn every_input_a_model_needs_is_driven() {
    let mut board = Board::new(Bench::new(), MemConsole::new());
    let mut undriven: Vec<(&str, &str)> = board
        .machine()
        .unconnected()
        .iter()
        .map(|(m, p)| (m.as_str(), *p))
        .collect();
    undriven.sort_unstable();
    assert_eq!(
        undriven,
        [
            ("core.cpu", "Eppb"), // the bench has nothing on the core's external PPB (the DBGMCU is the Full's)
            ("core.cpu", "rxev"), // nothing on the U585 drives the core's RXEV input
            ("core.vdd", "enable"), // the supply stays on
            // pins float: no `--gpio=` trace, so no net (one entry for the input `pin`)
            ("gpioa", "pin"),
            // RCC's BDCR.BDRST to it is not wired yet (backlog `A-rcc-backup-reset`)
            ("pwr", "backup_reset"),
            ("rcc", "dbp"), // driven by PWR on the Full board (PWR-026-dbp-output, RCC-090-bdcr-dbp-gate)
            ("rcc", "lse"), // board crystal: stub (RCC-071-usartsel-decode)
            ("usart1", "rx"), // no pin model or host input is its partner
        ]
    );
    let mut cpu_only = Board::new(CpuOnly::new(), MemConsole::new());
    assert_eq!(
        cpu_only.machine().unconnected(),
        [
            ("core.cpu".to_owned(), "irq"),
            ("core.cpu".to_owned(), "rxev"),
            ("core.cpu".to_owned(), "Eppb"),
            ("core.vdd".to_owned(), "enable")
        ],
        "no peripheral models: no interrupt line is driven, nothing on the external PPB"
    );
}

/// The RCC, GPIOA and USART1 answer at their windows, with their bus clocks from the RCC enable bits (reads 0
/// while off), USART1's interrupt reaches NVIC line `USART1_IRQ` (probe.c writes its ICPR bit as a literal) and the
/// RCC's line `RCC_IRQ` stays low, and a system reset request resets the RCC and GPIOA.
#[test]
fn the_probe_sees_the_specified_wiring() {
    let (code, board) = run(PROBE);
    assert_eq!(code, 0, "{}", stdout(&board));
    assert!(
        RCC_IRQ < 32 && (32..64).contains(&USART1_IRQ),
        "ISPR0 / ISPR1"
    );
    let usart1_pending = 1_u32 << (USART1_IRQ - 32);
    let expected = format!(
        "gated gpioa_moder=0x00000000 usart1_isr=0x00000000\n\
         init gpioa_moder=0xabfff7ff gpioa_odr=0x00000000 usart1_cr1=0x00000009 usart1_isr={S2_ISR:#010x}\n\
         bsrr odr_set=0x00000020 odr_clr=0x00000000\n\
         irq ispr0=0x00000000 ispr1={usart1_pending:#010x} ispr1_cleared=0x00000000\n\
         reset rcc_ahb2enr1=0xc0000000 rcc_apb2enr=0x00000000 gpioa_moder=0xabffffff gpioa_odr=0x00000000\n\
         BENCH-END ok\n"
    );
    assert_eq!(stdout(&board), expected);
}

#[test]
fn s2_runs_with_the_expected_acc() {
    for (elf, variant) in [(S2_CONST, "S2-const"), (S2_PTR, "S2-ptr")] {
        let (code, mut board) = run(elf);
        let acc = s2_acc(S2_ITERS, S2_ISR);
        assert_eq!(
            stdout(&board),
            format!(
                "BENCH scenario={variant} target=u585 iters={S2_ITERS} mmio={} acc={acc:#010x}\nBENCH-END ok\n",
                S2_ITERS * 9
            )
        );
        assert_eq!(code, 0);
        // Every S2 access reaches a model but the reads the register image serves: the two `USART1_CR1` reads of
        // each read-modify-write after the first, which learns the place and the word's load kind, and the two
        // `USART1_ISR` reads (USART1 has every field of `ISR` its parameters may rule out; absence is per instance)
        // but the first, which learns the place, the 31 routed reads that make its view, and the 31 that make it
        // again after the end of TE's idle frame clears it: 4N - 64. `mmio` also counts the accesses of `plat_init` and
        // of the semihosting probe, which this test does not derive, so it is a lower bound; the exact counts are the
        // recorder's fixtures (`IMAGE_SERVED` of src/recorder_tests.rs) and the per-register sum of
        // tests/props/slow_reasons.rs.
        let mmio = board.machine().profiler().counts()[Counter::Mmio];
        let served = 4 * u64::from(S2_ITERS) - 64;
        let routed = u64::from(S2_ITERS) * 9 - served;
        assert!(
            mmio >= routed,
            "{variant}: every S2 access but the image's reaches a model: expected mmio >= {routed}, got {mmio}"
        );
    }
}

#[test]
fn the_s2_acc_depends_on_every_read_value_and_the_loop_count() {
    assert_ne!(
        s2_acc(S2_ITERS, S2_ISR),
        0,
        "the former `acc += s; acc ^= s` was 0"
    );
    assert_ne!(
        s2_acc(S2_ITERS, S2_ISR),
        s2_acc(S2_ITERS, S2_ISR ^ 1),
        "one status bit"
    );
    assert_ne!(s2_acc(S2_ITERS, 0), s2_acc(S2_ITERS + 1, 0), "loop count");
    assert_eq!(s2_acc(1, 1), 33, "rotl(1, 5) ^ 1");
    assert_eq!(s2_acc(0, 7), 0);
}

#[test]
fn s4_runs_every_generated_function() {
    let (code, board) = run(S4);
    assert_eq!(
        stdout(&board),
        format!(
            "BENCH scenario=S4-startup target=u585 funcs={S4_FUNCS} result={S4_RESULT:#010x}\nBENCH-END ok\n"
        )
    );
    assert_eq!(code, 0);
}

#[test]
fn the_bench_command_line_names_its_binary() {
    let o = cli::<Bench, _>(&[], |_| Err::<Vec<u8>, _>("unused"));
    assert_eq!(
        (o.code, String::from_utf8(o.stderr).unwrap()),
        (2, "usage: u585-bench [--stats] <firmware.elf>\n".to_owned())
    );
    let o = cli::<Bench, _>(&["fw.elf".to_owned()], |_| {
        Ok::<_, String>(b"not an elf".to_vec())
    });
    assert!(
        String::from_utf8(o.stderr)
            .unwrap()
            .starts_with("u585-bench: fw.elf: malformed ELF32 file")
    );
}

#[test]
fn the_bench_binary_runs_s2() {
    let path =
        std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/firmware/s2-ptr.elf");
    let out = Command::new(env!("CARGO_BIN_EXE_u585-bench"))
        .arg("--stats")
        .arg(&path)
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(0));
    let stdout = String::from_utf8(out.stdout).unwrap();
    let acc = s2_acc(S2_ITERS, S2_ISR);
    assert!(stdout.contains(&format!(" acc={acc:#010x}\n")), "{stdout}");
    let stderr = String::from_utf8(out.stderr).unwrap();
    assert!(stderr.starts_with("SIM-STATS sim_ps="), "{stderr}");
}
