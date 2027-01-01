//! The events of each sigbench kernel's ELF, checked by the pattern's whole runs (pattern.rs, check 1): one call gives
//! feature 2b's events per call (bench/firmware/sigbench/README.md, "One call of each kernel";
//! specs/architecture/benchmarks.md, "The checks"), and the gate's build makes `MEMBENCH_CALLS`
//! calls (tools/bench/build.py's `SIGBENCH`, `MEMBENCH_SCALE` 1). Every other benchmark's models count nothing: no
//! other ELF starts a timer or a conversion. The mix, a sequence of the kernels, is the kernels' lines' business.
//!
//! And what `BenchDma` and the `BenchFifo`s did in the window of each dmabench kernel's ELF
//! (specs/architecture/benchmarks.md, "dmabench"): the counts per call that the data fixes, as the C model of the bench board counted them on QEMU with
//! `-icount` and on Renode, alike (specs/planned/dma/dmabench-report.md at `70e57ea9b`); none comes from a run of sim.

use sim::time::Instant;
use sim_model_bench::{BenchMachine, BoardEvents};

use crate::harness::PS_PER_CYCLE;

/// Each kernel's ELF: its calls in the gate's build and its events per call, every kind the models count, in the C
/// model's order (`BoardEvents::kinds`): the timers' wraps, their matches, their captures, the codes, the switches, the
/// UARTs' bytes.
const PER_CALL: [(&str, u64, [u64; 16]); 6] = [
    // 9 wraps of TIM0.
    (
        "sigbench-periodic",
        1,
        [9, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
    ),
    // 21 matches, 15 of TIM0 and 6 of TIM3, each captured (CAPSEL 1); 1 wrap of TIM0.
    (
        "sigbench-deadline",
        5,
        [1, 0, 0, 0, 15, 0, 0, 6, 15, 0, 0, 6, 0, 0, 0, 0],
    ),
    // 359 bytes: 48 at UART0 and 311 at UART1; TIM0, which times its gaps, never wraps.
    (
        "sigbench-serial",
        1,
        [0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 48, 311],
    ),
    // 117 codes; 48 wraps of TIM0, the trigger.
    (
        "sigbench-sampling",
        1,
        [48, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 117, 0, 0, 0],
    ),
    // 96 captures of TIM2 and 8 wraps of TIM3; 3 wraps of TIM0 and 48 of TIM1, with its 48 matches.
    (
        "sigbench-chain",
        2,
        [3, 48, 0, 8, 0, 48, 0, 0, 0, 0, 96, 0, 0, 0, 0, 0],
    ),
    // 4 switches, 21 wraps of TIM0, 4 of TIM3.
    (
        "sigbench-clocks",
        1,
        [21, 0, 0, 4, 0, 0, 0, 0, 0, 0, 0, 0, 0, 4, 0, 0],
    ),
];

/// Checks the events of the benchmark `name`'s whole run: a kernel's calls times its events per call; none for a
/// benchmark outside sigbench; the mix unchecked here.
pub(crate) fn check(name: &str, events: BoardEvents) {
    if name == "sigbench" {
        return;
    }
    let expected = PER_CALL
        .iter()
        .find(|&&(kernel, ..)| kernel == name)
        .map_or([0; 16], |&(_, calls, per_call)| per_call.map(|n| n * calls));
    assert_eq!(
        events.kinds(),
        expected,
        "{name}: the events, and its calls times its events per call"
    );
}

/// Counts in the C model's order (`DmaEvents::kinds`): the beats of all channels, their bytes, the pixels, their bytes,
/// the blocks, the halves, the marks, the idle events, and the beats of channels 0 to 7; `None` for one that depends on
/// when the core stops an endless channel.
type DmaCounts = [Option<u64>; 16];

/// Counts that the data fixes, every one.
const fn all(counts: [u64; 16]) -> DmaCounts {
    let (mut fixed, mut k) = ([None; 16], 0);
    while k < counts.len() {
        fixed[k] = Some(counts[k]);
        k += 1;
    }
    fixed
}

/// Each dmabench kernel's ELF: its calls in the gate's build (tools/bench/build.py's `DMABENCH`) and the C model's counts
/// per call.
#[rustfmt::skip]
const DMA_PER_CALL: [(&str, u64, DmaCounts); 10] = [
    ("dmabench-copy", 114, all([8_224, 32_896, 0, 0, 5, 5, 0, 0, 8_224, 0, 0, 0, 0, 0, 0, 0])),
    ("dmabench-message-irq", 8, all([8_544, 8_928, 0, 0, 92, 92, 0, 44, 4_528, 4_016, 0, 0, 0, 0, 0, 0])),
    ("dmabench-message-poll", 31, all([3_928, 3_928, 0, 0, 6, 6, 0, 3, 1_964, 1_964, 0, 0, 0, 0, 0, 0])),
    ("dmabench-ring-in", 1, all([2_016, 4_992, 0, 0, 37, 37, 0, 4, 512, 512, 992, 0, 0, 0, 0, 0])),
    ("dmabench-ring-out", 1, all([10_240, 24_576, 0, 0, 6, 6, 0, 0, 4_096, 5_120, 1_024, 0, 0, 0, 0, 0])),
    // The frames' channel; the two tables run on until main stops them.
    (
        "dmabench-periph",
        42,
        [
            None, None, Some(0), Some(0), None, None, Some(0), Some(0),
            Some(880), None, None, None, None, None, None, None,
        ],
    ),
    // The frames that main takes; the ring runs on until main stops it.
    (
        "dmabench-list",
        8,
        [
            None, None, Some(0), Some(0), Some(24), None, Some(0), Some(0),
            None, None, None, None, None, None, None, None,
        ],
    ),
    ("dmabench-2d-poll", 50, all([0, 0, 24_960, 52_480, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0])),
    ("dmabench-2d-irq", 50, all([0, 0, 13_056, 26_112, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0])),
    ("dmabench-head", 21, all([148, 148, 0, 0, 8, 8, 4, 4, 74, 74, 0, 0, 0, 0, 0, 0])),
];

/// Checks what the DMA of `machine` did up to `cycle`, the end of the window of the benchmark `name`: a dmabench kernel's
/// calls times its counts per call, those that the data fixes. The mix and every other benchmark are unchecked.
pub(crate) fn check_dma(name: &str, machine: &BenchMachine, cycle: u64) {
    let Some(&(_, calls, per_call)) = DMA_PER_CALL.iter().find(|&&(kernel, ..)| kernel == name)
    else {
        return;
    };
    let counted = machine
        .dma_events(Instant::from_ps(cycle * PS_PER_CYCLE))
        .kinds();
    let fixed: Vec<Option<u64>> = per_call
        .iter()
        .zip(counted)
        .map(|(count, seen)| count.map(|_| seen))
        .collect();
    let expected = per_call.map(|count| count.map(|n| n * calls));
    assert_eq!(
        fixed, expected,
        "{name}: the DMA's counts, and its calls times the C model's per call"
    );
}
