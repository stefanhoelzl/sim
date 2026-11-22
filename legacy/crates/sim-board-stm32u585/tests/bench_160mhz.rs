//! Benchmark scenarios S2 to S4 at 160 MHz (tools/bench/README.md "Scenarios"): the u585 platform layer's `plat_init` runs
//! SYSCLK from PLL1 (voltage range 1 with the booster, flash latency 4), the images of gen.py and `tests/firmware/mhz160/s3-timdma.elf` built by
//! `tests/firmware/gen_160.py`. Each scenario runs to completion on `Bench` with SYSCLK and HCLK at 160 MHz and prints
//! the result line it printed at the former 48 MHz (tests/bench.rs, tests/modes.rs): every result is a workload count, none
//! depends on the clock.
#![expect(
    clippy::unwrap_used,
    reason = "test helpers outside #[test] fns; a failed unwrap is a test failure"
)]

use sim_board_stm32u585::{Bench, Board};
use sim_loader::Image;
use sim_machine::Exit;
use sim_periph::Freq;
use sim_periph_stm32::rcc::Rcc;
use sim_semihost::MemConsole;
use sim_types::SimDuration;

const MHZ160: u64 = 160_000_000;

/// The scenario runs to completion on a fresh bench board with SYSCLK and HCLK at 160 MHz and prints `want`.
fn check(elf: &[u8], want: &str) {
    let mut board = Board::new(Bench::new(), MemConsole::new());
    board.load(&Image::from_elf(elf).unwrap()).unwrap();
    let slice = SimDuration::from_ps(1_000_000_000_000);
    let code = (0..10)
        .find_map(|_| match board.machine().run_for(slice).unwrap() {
            Exit::ProbeExit(code) => Some(code),
            Exit::TimeReached => None,
            other => panic!("stopped: {other:?}"),
        })
        .unwrap_or_else(|| panic!("no exit within 10 s of simulated time"));
    let out = String::from_utf8(board.semihosting().console().stdout.clone()).unwrap();
    assert_eq!(code, 0, "{out}");
    assert_eq!(out, format!("{want}BENCH-END ok\n"));
    let rcc = board.machine().find::<Rcc>("rcc").unwrap();
    let clocks = (
        board.machine().model(rcc).sysclk().freq(),
        board.machine().model(rcc).hclk().freq(),
    );
    let at_160 = Some(Freq::hz(MHZ160).unwrap());
    assert_eq!(clocks, (at_160, at_160), "SYSCLK and HCLK");
}

macro_rules! scenario {
    ($test:ident, $elf:literal, $line:literal) => {
        #[test]
        fn $test() {
            check(include_bytes!(concat!("firmware/", $elf)), $line);
        }
    };
}

scenario!(
    s2_const_runs_at_160_mhz,
    "s2-const.elf",
    "BENCH scenario=S2-const target=u585 iters=1000 mmio=9000 acc=0x32640ddc\n"
);
scenario!(
    s2_ptr_runs_at_160_mhz,
    "s2-ptr.elf",
    "BENCH scenario=S2-ptr target=u585 iters=1000 mmio=9000 acc=0x32640ddc\n"
);
scenario!(
    s3_dma_runs_at_160_mhz,
    "s3-dma.elf",
    "BENCH scenario=S3-dma target=u585 blocks=8 words=1024 irqs=8 data=ok\n"
);
scenario!(
    s3_timdma_runs_at_160_mhz,
    "mhz160/s3-timdma.elf",
    "BENCH scenario=S3-timdma target=u585 transfers=10000 irqs=10 sim_us=100000\n"
);
scenario!(
    s3_timer_runs_at_160_mhz,
    "s3-timer.elf",
    "BENCH scenario=S3-timer target=u585 irqs=1000 sim_us=10000\n"
);
scenario!(
    s3_multitimer_runs_at_160_mhz,
    "s3-multitimer.elf",
    "BENCH scenario=S3-multitimer target=u585 irqs=1000,400,160 sim_us=10000 parallel=ok\n"
);
scenario!(
    s4_runs_at_160_mhz,
    "s4.elf",
    "BENCH scenario=S4-startup target=u585 funcs=40 result=0xf60ec7f0\n"
);
