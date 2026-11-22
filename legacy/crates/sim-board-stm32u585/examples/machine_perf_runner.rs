//! Fixed-iteration runner of the machine workloads for the speed check of the gate (tools/bench/README.md),
//! next to the JIT runner `sim-engine/examples/perf_runner.rs`: firmware on the U585 boards, so the stage
//! covers the MMIO path (bus, access policies, peripheral models) that the JIT microbenchmarks do not reach.
//! One workload per benchmark scenario (tools/bench/README.md): S1, S2, S3 (timer, multitimer, DMA,
//! timer DMA) and S4, and one per pattern workload, P1 to P4 (tools/bench/README.md "The gate's speed check").
//!
//! One iteration runs a fixed slice of simulated time (S4: one whole start-up), so instruction counts under
//! callgrind depend only on the code. A slice workload measures steady state
//! (A-perf-steady-state): its set-up runs slices until the engine is quiet (`Quiet`: counters only, no wall time).
//! The counters come from a machine built with a counting recorder (profiling.md "Choosing the instantiation"); the
//! timed run builds its machine without one, as production runs: it warms up until quiet on a counting machine first
//! (no iteration, so a cost that the speed check's difference of two iteration counts leaves out) and replays that
//! warm-up slice count. `machine_perf_runner --counts <run options>` runs the set-up until quiet and the iterations on
//! a counting machine.
//! `machine_perf_runner --list` prints `<group>/<name>\t<elements per
//! iteration>` per workload (MMIO accesses counted on one iteration after the set-up; guest cycles for `CoreMark`,
//! which makes none); `machine_perf_runner --workload
//! <group>/<name> --iters <n>` runs the set-up plus `n` iterations with the execution mode of the speed check: production with
//! the virtual worker (lockstep, L = 5120 guest cycles), except `machine/s4_startup.compile`, which compiles first on the main
//! thread. `--config` (and `--lockstep`) picks another execution mode for `./x profile`. The `PROFILE_ONLY` workloads run by
//! name, but `--list` does not name them, so the speed check does not run them. A run ends with the lines of its
//! counting warm-up, `interpreted\t<n>\ttranslations\t<n>` (repeatability; with `--counts` those of the whole run) and
//! `warmup_slices\t<n>` (information: the slices a slice workload warmed up), and the memory figures
//! `cache_blocks\t<n>\tcode_bytes\t<n>\theap_peak_bytes\t<n>` (the code cache it ends with and the
//! peak live heap bytes, 0 unless `SIM_COUNT_HEAP` is set; the speed check runs it plain,
//! not under valgrind, for them).
#![expect(
    clippy::unwrap_used,
    reason = "benchmark harness; a failed unwrap is a benchmark setup error"
)]

use std::collections::VecDeque;
use std::process::ExitCode;

use sim_board_stm32u585::{Assembly, Bench, Board, CpuOnly};
use sim_loader::Image;
use sim_machine::{
    CacheSize, Compiler, CountingAlloc, EngineConfig, Execution, Exit, Lockstep, Recorder, Warmup,
    heap_peak, set_counting,
};
use sim_profile::{Counter, RunCounts};
use sim_semihost::MemConsole;
use sim_types::{Freq, SimDuration};

/// The counting allocator, switched on by `SIM_COUNT_HEAP` ([`count_heap`]); off, it costs one relaxed load per
/// allocation.
#[global_allocator]
static ALLOC: CountingAlloc = CountingAlloc;

const USAGE: &str = "usage: machine_perf_runner --list | [--counts] --workload <group>/<name> --iters <n> \
[--config production|compile-first|interpret-only [--lockstep <guest cycles>]] [--regions on|off]";

/// `--regions on|off`, read once at start by `main`: the engine's loop-regions setting for wall-clock A/B runs
/// (`None`: the engine default).
static REGIONS: std::sync::OnceLock<bool> = std::sync::OnceLock::new();

/// The virtual worker's latency of the perf gate's lockstep runs, in guest cycles (execution.md "Lockstep"):
/// the former 1024 dispatches at about 5 cycles per dispatch, what a dispatch is worth while blocks wait for the
/// worker (interpreted, unchained: 4.2 to 4.7 cycles on S3 measured over the waits on main 32152acf). It keeps the
/// median install delay of the perf workloads at main's (geometric mean of the ratios 1.17; A-lockstep-clock).
const LOCKSTEP_LATENCY: u32 = 5120;

/// The suffix of a compile guard's id (`Workload::compile_guard`).
const COMPILE_SUFFIX: &str = ".compile";

/// 1 ms of simulated time: 160 000 cycles at the 160 MHz the S2 and S3 platform layer selects.
const MS: SimDuration = SimDuration::from_ps(1_000_000_000);

/// 0.25 ms of simulated time: 40 000 cycles at the 160 MHz of S1 (as the benchmark runs it).
const QUARTER_MS: SimDuration = SimDuration::from_ps(250_000_000);

/// The fixed core clock of S1: `u585-cpu-only --hclk=160MHz` (tools/bench/README.md).
const S1_HCLK_HZ: u64 = 160_000_000;

// The warm-up of a slice workload runs slices until the engine is quiet ([`Quiet`]; A-perf-steady-state, human
// 2026-10-29), so the measured slices are steady state: no compile job outstanding, no tier-up under way, no
// translation but the trickle below. Every figure it reads is a counter of the run, never wall time, so the lockstep
// run stops at the same slice every time.

/// The slices that must be quiet together: 16 ms of simulated time at 0.25 ms, 64 ms at 1 ms. At least the 40 slices
/// the longest measurement runs (`PERF_ITERS` in gate.py): a compile-free window predicts a compile-free measurement.
const QUIET_WINDOW: usize = 64;

/// Code events the window may hold: translations, plus one per slice in which the code cache's size changed (the
/// worker installed a block: a tier-up). Not zero: a slice ends at a different guest instruction each time, and every
/// new stop point translates a suffix block, so a long-running loop keeps a trickle of them (`CoreMark`: about one per
/// 8 slices after 500 ms of simulated time; a window with no event at all does not come). They stay interpreted: no
/// compile job (execution.md "Slice-stop suffixes").
const QUIET_EVENTS: u64 = 16;

/// Blocks the interpreter may run in one slice of a quiet window. The ramp runs hundreds (the timer workloads 600 a
/// slice until the worker's code is installed); the firmware's own interpreted blocks (a WFI, a probe) are a few, plus
/// in a busy loop about two per timer event that interrupts it (`p2_timebase`: 14 to 18 a slice at 10 `SysTick`
/// exceptions).
const QUIET_INTERPRETED: u64 = 32;

/// The warm-up fails after this many slices without a quiet window (a workload that never settles is reported, not
/// waited for): 1 s of simulated time at 0.25 ms (the measured warm-ups are 44 to 897 slices).
const WARMUP_LIMIT: u64 = 4_000;

/// Upper bound of a start-up run (a run that does not finish is reported as such, not waited for): 1 s.
const STARTUP_LIMIT: SimDuration = SimDuration::from_ps(1_000_000_000_000);

/// What one iteration of a workload is.
#[derive(Clone, Copy)]
enum Kind {
    /// A slice of simulated time of firmware that runs (in practice) forever; the set-up is the warm-up until the
    /// engine is quiet (start-up done, the loop translated, compiled and running).
    Slice { assembly: Boot, slice: SimDuration },
    /// A whole run from load to the probe exit: a fresh board per iteration, so translation is part of it.
    Startup(Boot),
}

/// The element of a workload's throughput.
#[derive(Clone, Copy)]
enum Unit {
    /// MMIO accesses dispatched to a model.
    Mmio,
    /// Guest cycles per iteration, for firmware without MMIO.
    Cycles(u64),
}

/// One workload of a benchmark scenario or a pattern. The firmware variants with an endless iteration count are made by
/// tests/firmware/gen.py (S2) and `gen_perf.py` (S1, S3, S5, and the pattern images).
struct Workload {
    group: &'static str,
    name: &'static str,
    kind: Kind,
    /// What `--list` counts per iteration, to give the table its Ir per element.
    unit: Unit,
    /// The fixed core clock of the CPU-only machine in Hz (what `--hclk=` sets; `None`: the reset clock).
    hclk_hz: Option<u64>,
    /// The speed check also measures this workload with compile-first execution mode, as `<id>.compile`: its
    /// main-thread figure guards the translation cost that the production figures hide on the worker (execution.md
    /// "The speed check").
    compile_guard: bool,
    elf: &'static [u8],
}

/// Every workload, in report order.
const WORKLOADS: &[Workload] = &[
    Workload {
        group: "machine",
        name: "s1_coremark",
        // CoreMark on the CPU-only board (no peripherals) with the benchmark's 160 MHz core clock: 0.25 ms = 40 000
        // cycles per iteration.
        kind: Kind::Slice {
            assembly: board::<CpuOnly>,
            slice: QUARTER_MS,
        },
        unit: Unit::Cycles(40_000),
        hclk_hz: Some(S1_HCLK_HZ),
        compile_guard: false,
        elf: include_bytes!("../tests/firmware/s1-coremark-endless.elf"),
    },
    // S5: four Embench-IoT 1.0 kernels on the CPU-only board at 160 MHz, like S1 (0.25 ms = 40 000 cycles per
    // iteration). The warm-up runs until the engine is quiet, which covers the kernel's one-off
    // initialization and the translation of its loops (nbody's repetition is 6.9 M cycles = 43 ms long, so its slices
    // sample one repetition). Chosen for their different JIT block shapes (tools/bench/README.md "S5").
    Workload {
        group: "machine",
        name: "s5_crc32",
        // Table-driven CRC: a one-block byte loop.
        kind: Kind::Slice {
            assembly: board::<CpuOnly>,
            slice: QUARTER_MS,
        },
        unit: Unit::Cycles(40_000),
        hclk_hz: Some(S1_HCLK_HZ),
        compile_guard: false,
        elf: include_bytes!("../tests/firmware/s5-crc32-endless.elf"),
    },
    Workload {
        group: "machine",
        name: "s5_matmult_int",
        // Integer matrix multiplication: nested loops, multiplies, indexed loads.
        kind: Kind::Slice {
            assembly: board::<CpuOnly>,
            slice: QUARTER_MS,
        },
        unit: Unit::Cycles(40_000),
        hclk_hz: Some(S1_HCLK_HZ),
        compile_guard: false,
        elf: include_bytes!("../tests/firmware/s5-matmult-int-endless.elf"),
    },
    Workload {
        group: "machine",
        name: "s5_huffbench",
        // Huffman compression: short, data-dependent branches, heap-allocated tree, calls.
        kind: Kind::Slice {
            assembly: board::<CpuOnly>,
            slice: QUARTER_MS,
        },
        unit: Unit::Cycles(40_000),
        hclk_hz: Some(S1_HCLK_HZ),
        compile_guard: false,
        elf: include_bytes!("../tests/firmware/s5-huffbench-endless.elf"),
    },
    Workload {
        group: "machine",
        name: "s5_nbody",
        // N-body simulation in double precision on a core without FPU use (soft float): calls into libgcc, 64-bit
        // integer operations, return-heavy code.
        kind: Kind::Slice {
            assembly: board::<CpuOnly>,
            slice: QUARTER_MS,
        },
        unit: Unit::Cycles(40_000),
        hclk_hz: Some(S1_HCLK_HZ),
        compile_guard: false,
        elf: include_bytes!("../tests/firmware/s5-nbody-endless.elf"),
    },
    Workload {
        group: "machine",
        name: "s2_const_mmio",
        // S2-const (GPIO writes, USART status reads, control-register read-modify-write; 9 MMIO accesses per loop
        // iteration) with an endless loop count.
        kind: Kind::Slice {
            assembly: board::<Bench>,
            slice: MS,
        },
        unit: Unit::Mmio,
        hclk_hz: None,
        compile_guard: false,
        elf: include_bytes!("../tests/firmware/s2-const-endless.elf"),
    },
    Workload {
        group: "machine",
        name: "s2_ptr_mmio",
        // S2-ptr (the same 9 accesses, addresses loaded from a register-set struct, HAL style) with an endless loop
        // count.
        kind: Kind::Slice {
            assembly: board::<Bench>,
            slice: MS,
        },
        unit: Unit::Mmio,
        hclk_hz: None,
        compile_guard: false,
        elf: include_bytes!("../tests/firmware/s2-ptr-endless.elf"),
    },
    Workload {
        group: "machine",
        name: "s3_timer",
        // One timer at 100 kHz, short interrupt handler, WFI in between: 100 interrupts per iteration.
        kind: Kind::Slice {
            assembly: board::<Bench>,
            slice: MS,
        },
        unit: Unit::Mmio,
        hclk_hz: None,
        compile_guard: false,
        elf: include_bytes!("../tests/firmware/s3-timer-endless.elf"),
    },
    Workload {
        group: "machine",
        name: "s3_multitimer",
        // Several timers with interrupts.
        kind: Kind::Slice {
            assembly: board::<Bench>,
            slice: MS,
        },
        unit: Unit::Mmio,
        hclk_hz: None,
        compile_guard: false,
        elf: include_bytes!("../tests/firmware/s3-multitimer-endless.elf"),
    },
    Workload {
        group: "machine",
        name: "s3_dma",
        // Memory-to-memory DMA blocks of 4 KB with a completion interrupt each, WFI while they run.
        // The first block starts after the 4 MHz initialization of the source buffer (about 3 ms).
        kind: Kind::Slice {
            assembly: board::<Bench>,
            slice: MS,
        },
        unit: Unit::Mmio,
        hclk_hz: None,
        compile_guard: false,
        elf: include_bytes!("../tests/firmware/s3-dma-endless.elf"),
    },
    Workload {
        group: "machine",
        name: "s3_timdma",
        // A 100 kHz timer update event requests one DMA transfer each, a block interrupt every 1000 transfers.
        kind: Kind::Slice {
            assembly: board::<Bench>,
            slice: MS,
        },
        unit: Unit::Mmio,
        hclk_hz: None,
        compile_guard: false,
        elf: include_bytes!("../tests/firmware/s3-timdma-endless.elf"),
    },
    Workload {
        group: "machine",
        name: "s4_startup",
        // 40 generated functions, each executed once, then exit (the image of tests/bench.rs).
        kind: Kind::Startup(board::<Bench>),
        unit: Unit::Mmio,
        hclk_hz: None,
        compile_guard: true,
        elf: include_bytes!("../tests/firmware/s4.elf"),
    },
    Workload {
        group: "machine",
        name: "p1_uart_tx",
        // Pattern P1: USART1 at 115 200 baud, wait for ISR.TXE, write TDR; about 11.5 characters per iteration.
        kind: Kind::Slice {
            assembly: board::<Bench>,
            slice: MS,
        },
        unit: Unit::Mmio,
        hclk_hz: None,
        compile_guard: false,
        elf: include_bytes!("../tests/firmware/p1-uart-tx-endless.elf"),
    },
    Workload {
        group: "machine",
        name: "p2_timebase",
        // Pattern P2: SysTick CVR, CSR, CVR and TIM2 CNT reads in a busy loop; 10 SysTick exceptions per iteration.
        kind: Kind::Slice {
            assembly: board::<Bench>,
            slice: MS,
        },
        unit: Unit::Mmio,
        hclk_hz: None,
        compile_guard: false,
        elf: include_bytes!("../tests/firmware/p2-timebase-endless.elf"),
    },
    Workload {
        group: "machine",
        name: "p3_isr_status",
        // Pattern P3: 100 TIM2 update interrupts per iteration, each handler reading TIM2_SR once per flag.
        kind: Kind::Slice {
            assembly: board::<Bench>,
            slice: MS,
        },
        unit: Unit::Mmio,
        hclk_hz: None,
        compile_guard: false,
        elf: include_bytes!("../tests/firmware/p3-isr-status-endless.elf"),
    },
    Workload {
        group: "machine",
        name: "p4_gpio_bitbang",
        // Pattern P4: per byte one GPIOA_BSRR data write and the strobe as GPIOA_BRR, GPIOA_BSRR; no reads.
        kind: Kind::Slice {
            assembly: board::<Bench>,
            slice: MS,
        },
        unit: Unit::Mmio,
        hclk_hz: None,
        compile_guard: false,
        elf: include_bytes!("../tests/firmware/p4-gpio-bitbang-endless.elf"),
    },
];

/// Workloads that `--workload` runs but `--list` does not name, so the speed check does not run them and they are not
/// part of its baseline: they exist for `./x profile` (tools/bench/README.md, "Profiling").
const PROFILE_ONLY: &[Workload] = &[Workload {
    group: "machine",
    name: "fp_helpers",
    // A VADD / VMUL / VDIV chain with CP10/CP11 enabled (tests/firmware/fp_loop.c): nearly every instruction is one
    // soft-float helper call (crates/sim-isa-thumb/README.md "Floating point", A-fp-boot). The firmware does not switch the clock, so
    // 1 ms is 4 000 cycles of the 4 MHz reset clock.
    kind: Kind::Slice {
        assembly: board::<Bench>,
        slice: MS,
    },
    unit: Unit::Cycles(4_000),
    hclk_hz: None,
    compile_guard: false,
    elf: include_bytes!("../tests/firmware/fp-loop.elf"),
}];

fn id(w: &Workload) -> String {
    format!("{}/{}", w.group, w.name)
}

/// How a workload's board is made: from the JIT options and the fixed core clocks `(hclk, systick_ref)` of the
/// CLI's `--hclk=` (`None`: the reset clocks), and the recorder.
type Boot = fn(EngineConfig, Option<(Freq, Freq)>, Recorder) -> Board<MemConsole>;

/// The board of assembly `A` ([`Boot`]).
fn board<A: Assembly>(
    jit: EngineConfig,
    clocks: Option<(Freq, Freq)>,
    recorder: Recorder,
) -> Board<MemConsole> {
    // Only the CPU-only workloads have fixed clocks.
    Board::with_recorder(
        A::describe(clocks).unwrap(),
        MemConsole::new(),
        jit,
        recorder,
    )
}

/// How a run warms up a slice workload, and so what its machine records.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Warm {
    /// Until the engine is quiet, on a machine built counting (`--counts`, `--list`).
    Quiet,
    /// The given slices, on a machine built without a recorder (the timed run, replaying a `--counts` warm-up).
    Replay(u64),
}

impl Warm {
    /// The recorder the run's machines are built with.
    const fn recorder(self) -> Recorder {
        match self {
            Warm::Quiet => Recorder::counting(),
            Warm::Replay(_) => Recorder::off(),
        }
    }
}

fn boot(assembly: Boot, w: &Workload, mode: EngineConfig, warm: Warm) -> Board<MemConsole> {
    let jit = mode.with_regions(
        REGIONS
            .get()
            .copied()
            .unwrap_or(EngineConfig::default().regions()),
    );
    // The CLI's `--hclk=`: HCLK and the SysTick reference HCLK / 8.
    let clocks = w
        .hclk_hz
        .map(|hz| (Freq::hz(hz).unwrap(), Freq::new(hz, 8).unwrap()));
    let mut board = assembly(jit, clocks, warm.recorder());
    board.load(&Image::from_elf(w.elf).unwrap()).unwrap();
    board
}

fn run_slice(board: &mut Board<MemConsole>, slice: SimDuration) {
    let exit = board.machine().run_for(slice).unwrap();
    assert!(
        matches!(exit, Exit::TimeReached),
        "the workload stopped: {exit:?}"
    );
}

/// The tier-dependent counters of the engine, summed over the set-up and the iterations of a run (lockstep makes
/// them repeatable: the same run gives the same sums).
#[derive(Default)]
struct Tally {
    interpreted: u64,
    translations: u64,
    /// The slices of the warm-up until quiet (information: the speed check reads only the slices after it).
    warmup_slices: u64,
    /// The code cache the run ends with (a gauge, not a sum): of the latest board at the end of its start-up run,
    /// of the slice workloads' board after the last iteration (read in `run`, not per iteration, which would be
    /// part of the measured cost).
    cache: CacheSize,
}

impl Tally {
    /// Adds the tier-dependent counters of `counts`.
    fn add(&mut self, counts: &RunCounts) {
        self.interpreted += counts[Counter::Interpreted];
        self.translations += counts[Counter::Translations];
    }
}

/// When the engine is quiet: the last [`QUIET_WINDOW`] slices were steady state (A-perf-steady-state). Fed the
/// cumulative counters after every slice; reads no clock, so lockstep runs stop at the same slice.
#[derive(Default)]
struct Quiet {
    /// Per slice of the window, oldest first: its code events, whether it was loud (the compile worker began a
    /// job, or the interpreter ran more than [`QUIET_INTERPRETED`] blocks), and whether the lockstep's virtual
    /// worker was idle at its end.
    window: VecDeque<(u64, bool, bool)>,
    /// The counters after the previous slice: the recorder's, the code-cache bytes, the compile jobs begun.
    last: (RunCounts, usize, u64),
}

impl Quiet {
    /// Takes the cumulative counters after a slice and the virtual worker's `backlog` at its end
    /// (`Machine::jit_lockstep_backlog`); true when the window is full and quiet: the virtual worker was idle at
    /// the end of its first slice, at most [`QUIET_EVENTS`] code events in it and no loud slice. A worker idle at
    /// the start means every job scheduled before the window is finished, so a block of those that still runs
    /// released its job in the window (loud). Not idle at every slice end: a block the guest reaches late schedules a
    /// job at its threshold, which only a block that runs again releases (the suffix blocks of the trickle schedule
    /// none, execution.md "Slice-stop suffixes").
    fn observe(
        &mut self,
        counts: &RunCounts,
        code_bytes: usize,
        (compiles, backlog): (u64, u64),
    ) -> bool {
        let (last, bytes, begun) = self.last;
        self.last = (*counts, code_bytes, compiles);
        let slice = counts.since(&last);
        let events = slice[Counter::Translations] + u64::from(code_bytes != bytes);
        let loud = compiles != begun || slice[Counter::Interpreted] > QUIET_INTERPRETED;
        if self.window.len() == QUIET_WINDOW {
            self.window.pop_front();
        }
        self.window.push_back((events, loud, backlog == 0));
        self.window.len() == QUIET_WINDOW
            && self.window.front().is_some_and(|&(_, _, idle)| idle)
            && self.window.iter().map(|(e, ..)| e).sum::<u64>() <= QUIET_EVENTS
            && self.window.iter().all(|&(_, loud, _)| !loud)
    }
}

/// Runs slices until the engine is quiet (a counting machine); returns how many. Fails after [`WARMUP_LIMIT`]
/// slices.
fn warm_up(board: &mut Board<MemConsole>, slice: SimDuration) -> Result<u64, String> {
    let mut quiet = Quiet::default();
    for n in 1..=WARMUP_LIMIT {
        run_slice(board, slice);
        let m = board.machine();
        let counts = m.profiler().counts();
        let bytes = m.jit_cache_size().code_bytes;
        let worker = (m.jit_compile_jobs(), m.jit_lockstep_backlog());
        if quiet.observe(&counts, bytes, worker) {
            return Ok(n);
        }
    }
    Err(format!("not quiet after {WARMUP_LIMIT} slices"))
}

/// The state after the set-up: the board after its warm-up for a slice workload, nothing for a start-up run.
fn setup(
    w: &Workload,
    mode: EngineConfig,
    warm: Warm,
    tally: &mut Tally,
) -> Option<Board<MemConsole>> {
    match w.kind {
        Kind::Slice { assembly, slice } => {
            let mut board = boot(assembly, w, mode, warm);
            tally.warmup_slices = match warm {
                Warm::Quiet => warm_up(&mut board, slice).unwrap(),
                Warm::Replay(slices) => {
                    for _ in 0..slices {
                        run_slice(&mut board, slice);
                    }
                    slices
                }
            };
            tally.add(&board.machine().profiler().counts());
            Some(board)
        }
        Kind::Startup(_) => None,
    }
}

/// One iteration; returns the MMIO accesses it made (0 on a machine without a recorder).
fn iteration(
    w: &Workload,
    (mode, warm): (EngineConfig, Warm),
    state: &mut Option<Board<MemConsole>>,
    tally: &mut Tally,
) -> u64 {
    match (w.kind, state) {
        (Kind::Slice { slice, .. }, Some(board)) => {
            let before = board.machine().profiler().counts();
            run_slice(board, slice);
            let slice_counts = board.machine().profiler().counts().since(&before);
            tally.add(&slice_counts);
            slice_counts[Counter::Mmio]
        }
        (Kind::Startup(assembly), _) => {
            let mut board = boot(assembly, w, mode, warm);
            let exit = board.machine().run_for(STARTUP_LIMIT).unwrap();
            assert!(
                matches!(exit, Exit::ProbeExit(0)),
                "the workload did not finish: {exit:?}"
            );
            let counts = board.machine().profiler().counts();
            tally.add(&counts);
            tally.cache = board.machine().jit_cache_size();
            counts[Counter::Mmio]
        }
        (Kind::Slice { .. }, None) => unreachable!("a slice workload is set up first"),
    }
}

/// The elements of one iteration after the set-up, in the unit of the workload (counted on a counting machine).
fn elements(w: &Workload) -> u64 {
    let tally = &mut Tally::default();
    let mode = EngineConfig::compile_first();
    let mut state = setup(w, mode, Warm::Quiet, tally);
    let mmio = iteration(w, (mode, Warm::Quiet), &mut state, tally);
    match w.unit {
        Unit::Mmio => mmio,
        Unit::Cycles(n) => n,
    }
}

/// The workload an id names and the execution mode the speed check measures it with: production with the virtual worker
/// (lockstep, so the figures are repeatable), except a `.compile` guard, which compiles first on the main thread.
fn find(name: &str) -> Result<(&'static Workload, EngineConfig), String> {
    let (id_, guard) = match name.strip_suffix(COMPILE_SUFFIX) {
        Some(guard) => (guard, true),
        None => (name, false),
    };
    WORKLOADS
        .iter()
        .chain(PROFILE_ONLY)
        .find(|w| id(w) == id_ && (!guard || w.compile_guard))
        .map(|w| {
            let execution = if guard {
                EngineConfig::compile_first()
            } else {
                in_lockstep(EngineConfig::production(), LOCKSTEP_LATENCY)
            };
            (w, execution)
        })
        .ok_or_else(|| format!("unknown workload {name}"))
}

/// `config` with background compilation in lockstep with a virtual worker of `latency` guest cycles per job. Only
/// modes with workers have a lockstep; any other mode is returned unchanged.
fn in_lockstep(config: EngineConfig, latency: u32) -> EngineConfig {
    match config.execution() {
        Execution::Compile {
            warmup:
                Some(Warmup {
                    threshold,
                    compiler: Compiler::Workers { count, .. },
                }),
        } => config.with_execution(Execution::Compile {
            warmup: Some(Warmup {
                threshold,
                compiler: Compiler::Workers {
                    count,
                    lockstep: Some(Lockstep { latency }),
                },
            }),
        }),
        _ => config,
    }
}

/// The execution mode of `--config` (and `--lockstep`, the virtual worker's latency in guest cycles; it only matters for
/// `production`).
fn parse_mode(config: &str, lockstep: Option<&str>) -> Result<EngineConfig, String> {
    let execution = match config {
        "production" => EngineConfig::production(),
        "compile-first" => EngineConfig::compile_first(),
        "interpret-only" => EngineConfig::interpret_only(),
        other => {
            return Err(format!(
                "--config {other}: expected production, compile-first or interpret-only"
            ));
        }
    };
    match lockstep {
        None => Ok(execution),
        Some(l) => Ok(in_lockstep(
            execution,
            l.parse().map_err(|e| format!("--lockstep {l}: {e}"))?,
        )),
    }
}

/// Counts the heap of this run when `SIM_COUNT_HEAP` is set, as a memory run does; the Ir runs under
/// callgrind leave it unset. The same function is in `sim-engine/examples/perf_runner.rs`.
fn count_heap() {
    if std::env::var_os("SIM_COUNT_HEAP").is_some() {
        set_counting(true);
    }
}

/// What `--workload <group>/<name> --iters <n> [--config ..]` names: the workload, the iterations and the execution
/// mode.
#[derive(Clone, Copy)]
struct Run {
    w: &'static Workload,
    iters: u64,
    mode: EngineConfig,
}

/// The [`Run`] of the run options `args`, or the message for options the runner does not take.
fn run_options(args: &[&str]) -> Result<Run, String> {
    let (name, iters, config) = match *args {
        ["--workload", name, "--iters", iters] => (name, iters, None),
        ["--workload", name, "--iters", iters, "--config", config] => {
            (name, iters, Some(parse_mode(config, None)?))
        }
        [
            "--workload",
            name,
            "--iters",
            iters,
            "--config",
            config,
            "--lockstep",
            latency,
        ] => (name, iters, Some(parse_mode(config, Some(latency))?)),
        _ => return Err(USAGE.to_owned()),
    };
    let (w, gate_mode) = find(name)?;
    let iters = iters.parse().map_err(|e| format!("--iters {iters}: {e}"))?;
    Ok(Run {
        w,
        iters,
        mode: config.unwrap_or(gate_mode),
    })
}

/// Runs the set-up and the iterations of `run` on machines built with the recorder of `warm`; the tally.
fn tally(run: Run, warm: Warm) -> Tally {
    let mut tally = Tally::default();
    let mut state = setup(run.w, run.mode, warm, &mut tally);
    for _ in 0..run.iters {
        iteration(run.w, (run.mode, warm), &mut state, &mut tally);
    }
    // Read once, after the iterations: a start-up run's boards are gone by now (`iteration` took the last one's).
    if let Some(board) = &mut state {
        tally.cache = board.machine().jit_cache_size();
    }
    tally
}

/// `--counts`: `run` on counting machines, its warm-up until quiet; prints the counters of the run, for the
/// repeatability check (execution.md "The speed check"), and the slices of the warm-up.
fn counts(run: Run) {
    let tally = tally(run, Warm::Quiet);
    println!(
        "interpreted\t{}\ttranslations\t{}",
        tally.interpreted, tally.translations
    );
    println!("warmup_slices\t{}", tally.warmup_slices);
}

/// The timed run of `run`: the warm-up until quiet on a counting machine, then the set-up replaying that warm-up and
/// the iterations on machines without a recorder; prints the counts of the warm-up, its slices and the size of the
/// code cache the run ends with (A-memory-metrics; the speed check reports it). The counting warm-up runs no
/// iteration, so its cost does not depend on `--iters`: the speed check's cost per iteration, the difference of two
/// iteration counts, leaves it out exactly, and the warm-up is found in the environment that measures (under
/// valgrind the generated code differs from the native one).
fn timed(run: Run) {
    let mut warmed = Tally::default();
    drop(setup(run.w, run.mode, Warm::Quiet, &mut warmed));
    count_heap();
    let tally = tally(run, Warm::Replay(warmed.warmup_slices));
    println!(
        "interpreted\t{}\ttranslations\t{}",
        warmed.interpreted, warmed.translations
    );
    println!("warmup_slices\t{}", warmed.warmup_slices);
    println!(
        "cache_blocks\t{}\tcode_bytes\t{}\theap_peak_bytes\t{}",
        tally.cache.blocks,
        tally.cache.code_bytes,
        heap_peak()
    );
}

fn main() -> ExitCode {
    let result = regions_flag(std::env::args().skip(1).collect()).and_then(|args| dispatch(&args));
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("machine_perf_runner: {e}");
            ExitCode::FAILURE
        }
    }
}

/// Removes `--regions on|off` from `args` and records it in [`REGIONS`].
fn regions_flag(mut args: Vec<String>) -> Result<Vec<String>, String> {
    if let Some(i) = args.iter().position(|a| a == "--regions") {
        let value = args.get(i + 1).map(String::as_str);
        let on = match value {
            Some("on") => true,
            Some("off") => false,
            _ => return Err(format!("--regions: expected on or off\n{USAGE}")),
        };
        args.drain(i..i + 2);
        let _ = REGIONS.set(on);
    }
    Ok(args)
}

fn dispatch(args: &[String]) -> Result<(), String> {
    let all: Vec<&str> = args.iter().map(String::as_str).collect();
    match all[..] {
        ["--list"] => {
            for w in WORKLOADS {
                let n = elements(w);
                println!("{}\t{n}\tlockstep", id(w));
                if w.compile_guard {
                    println!("{}{COMPILE_SUFFIX}\t{n}\t-", id(w));
                }
            }
            Ok(())
        }
        ["--counts", ref run @ ..] => run_options(run).map(counts),
        ref run => run_options(run).map(timed),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(a: &[&str]) -> Vec<String> {
        a.iter().map(|s| (*s).to_owned()).collect()
    }

    /// What one slice adds to the counters (sums; the code bytes change per slice).
    #[derive(Clone, Copy, Default)]
    struct Slice {
        translations: u64,
        interpreted: u64,
        bytes: usize,
        compiles: u64,
        /// The virtual worker's backlog at the slice's end (not a sum).
        backlog: u64,
    }

    const IDLE: Slice = Slice {
        translations: 0,
        interpreted: 0,
        bytes: 0,
        compiles: 0,
        backlog: 0,
    };

    /// Feeds `n` slices like `s`; the answer after the last one.
    fn feed(q: &mut Quiet, n: usize, s: Slice) -> bool {
        let mut answer = false;
        for _ in 0..n {
            let (last, bytes, compiles) = q.last;
            let mut counts = last;
            counts.0[Counter::Translations.index()] += s.translations;
            counts.0[Counter::Interpreted.index()] += s.interpreted;
            answer = q.observe(&counts, bytes + s.bytes, (compiles + s.compiles, s.backlog));
        }
        answer
    }

    /// After `loud` was fed once, the window needs `QUIET_WINDOW` idle slices to leave it: one fewer is not enough.
    fn assert_loud_slice_blocks_the_window(loud: Slice) {
        let mut q = Quiet::default();
        assert!(feed(&mut q, QUIET_WINDOW, IDLE));
        assert!(!feed(&mut q, 1, loud));
        assert!(!feed(&mut q, QUIET_WINDOW - 1, IDLE));
        assert!(feed(&mut q, 1, IDLE));
    }

    #[test]
    fn quiet_needs_a_full_window() {
        let mut q = Quiet::default();
        assert!(!feed(&mut q, QUIET_WINDOW - 1, IDLE));
        assert!(feed(&mut q, 1, IDLE));
    }

    #[test]
    fn code_events_over_the_allowance_are_not_quiet() {
        assert_loud_slice_blocks_the_window(Slice {
            translations: QUIET_EVENTS + 1,
            ..IDLE
        });
        // The allowance itself is quiet.
        let mut q = Quiet::default();
        feed(&mut q, QUIET_WINDOW - 1, IDLE);
        let at_allowance = Slice {
            translations: QUIET_EVENTS,
            ..IDLE
        };
        assert!(feed(&mut q, 1, at_allowance));
        // A change of the cache's size is one event per slice (a tier-up), whatever its size.
        let mut q = Quiet::default();
        let growing = Slice {
            bytes: 4096,
            ..IDLE
        };
        assert!(!feed(&mut q, QUIET_WINDOW, growing));
    }

    #[test]
    fn a_slice_that_interprets_many_blocks_is_not_quiet() {
        let at_limit = Slice {
            interpreted: QUIET_INTERPRETED,
            ..IDLE
        };
        assert!(feed(&mut Quiet::default(), QUIET_WINDOW, at_limit));
        assert_loud_slice_blocks_the_window(Slice {
            interpreted: QUIET_INTERPRETED + 1,
            ..IDLE
        });
    }

    #[test]
    fn a_compile_begun_in_the_window_is_not_quiet() {
        assert_loud_slice_blocks_the_window(Slice {
            compiles: 1,
            ..IDLE
        });
    }

    #[test]
    fn a_window_starts_with_the_virtual_worker_idle() {
        let busy = Slice { backlog: 1, ..IDLE };
        // The worker stays busy: never quiet.
        let mut q = Quiet::default();
        assert!(!feed(&mut q, 2 * QUIET_WINDOW, busy));
        // Idle from now on: quiet once the window starts at an idle slice, not before.
        assert!(!feed(&mut q, QUIET_WINDOW - 1, IDLE));
        assert!(feed(&mut q, 1, IDLE));
        // A job scheduled later in the window (a block reached late) does not end the quiet.
        assert!(feed(&mut q, 1, busy));
        assert!(feed(&mut q, QUIET_WINDOW - 2, IDLE));
        // Until that slice starts the window.
        assert!(!feed(&mut q, 1, IDLE));
    }

    #[test]
    fn only_a_compile_guard_workload_has_a_compile_first_id() {
        let guards: Vec<_> = WORKLOADS
            .iter()
            .filter(|w| w.compile_guard)
            .map(id)
            .collect();
        assert_eq!(guards, ["machine/s4_startup"]);
        let (w, _) = find("machine/s4_startup.compile").unwrap();
        assert!(w.compile_guard);
        assert!(find("machine/s4_startup").is_ok());
        assert!(find("machine/s1_coremark.compile").is_err());
        assert!(find("machine/s9_none").is_err());
    }

    #[test]
    fn the_regions_flag_is_removed_from_the_arguments_and_validated() {
        assert_eq!(regions_flag(args(&["--list"])).unwrap(), args(&["--list"]));
        assert!(regions_flag(args(&["--regions", "maybe"])).is_err());
        assert!(regions_flag(args(&["--regions"])).is_err());
        let rest = regions_flag(args(&[
            "--workload",
            "g/n",
            "--regions",
            "on",
            "--iters",
            "1",
        ]))
        .unwrap();
        assert_eq!(rest, args(&["--workload", "g/n", "--iters", "1"]));
        assert_eq!(REGIONS.get(), Some(&true));
    }

    /// D8: `--counts` and `--list` count on a counting machine; the timed run builds without a recorder.
    #[test]
    fn the_counting_run_builds_counting_and_the_timed_run_off() {
        assert_eq!(Warm::Quiet.recorder(), Recorder::counting());
        assert_eq!(Warm::Replay(3).recorder(), Recorder::off());
    }

    #[test]
    fn the_run_options_name_the_workload_the_iterations_and_the_mode() {
        let run = run_options(&["--workload", "machine/s4_startup", "--iters", "3"]).unwrap();
        assert_eq!((run.w.name, run.iters), ("s4_startup", 3));
        assert_eq!(run.mode, find("machine/s4_startup").unwrap().1);
        let compile = [
            "--workload",
            "machine/s4_startup",
            "--iters",
            "1",
            "--config",
            "compile-first",
        ];
        assert_eq!(
            run_options(&compile).unwrap().mode,
            EngineConfig::compile_first()
        );
        let lockstep = [
            &compile[..4],
            &["--config", "production", "--lockstep", "8"],
        ]
        .concat();
        assert_eq!(
            run_options(&lockstep).unwrap().mode,
            in_lockstep(EngineConfig::production(), 8)
        );
        assert!(run_options(&["--workload", "machine/s4_startup", "--iters", "x"]).is_err());
        assert!(run_options(&["--workload", "machine/s9_none", "--iters", "1"]).is_err());
        assert!(run_options(&["--iters", "1"]).is_err());
    }

    /// D8: the timed run built off does the guest work of the counting run (the same blocks in the code cache at the
    /// end; the counting code is larger by its chained transitions' counting, profiling.md "Code hooks"), and counts
    /// nothing.
    #[test]
    fn a_run_without_a_recorder_does_the_work_of_the_counting_run() {
        let run =
            run_options(&["--workload", "machine/s4_startup.compile", "--iters", "1"]).unwrap();
        let counting = tally(run, Warm::Quiet);
        let off = tally(run, Warm::Replay(0));
        assert!(counting.translations > 0);
        assert_eq!((off.interpreted, off.translations), (0, 0));
        assert_eq!(off.cache.blocks, counting.cache.blocks);
        assert!(off.cache.code_bytes < counting.cache.code_bytes);
    }
}
