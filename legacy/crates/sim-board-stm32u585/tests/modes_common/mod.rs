//! What the execution-mode tests (`modes.rs`, `modes_background.rs`, `modes_lockstep.rs`, `modes_regions.rs`) share:
//! one firmware run on the bench machine under an engine configuration, and everything compared between runs
//! (exits, time and CPU cycles, the machine counters, the guest's semihosting output, the core registers, all of
//! SRAM, blocks entered (chained ones included), and helper calls).
#![expect(
    clippy::unwrap_used,
    reason = "test helpers outside #[test] fns; a failed unwrap is a test failure"
)]

use sim_board_stm32u585::{Assembly, Board};
use sim_cortex_m::{CortexM, CortexMRegisters};
use sim_loader::Image;
use sim_machine::{EngineConfig, Exit, Recorder};
use sim_profile::{Counter, RunCounts};
use sim_semihost::MemConsole;
use sim_types::SimDuration;

/// The firmware images of the subset the settings tests run (execution.md "Decisions").
pub(crate) const SUBSET: [(&str, &[u8]); 5] = [
    ("probe", include_bytes!("../firmware/probe.elf")),
    ("s2-ptr", include_bytes!("../firmware/s2-ptr.elf")),
    ("s3-timdma", include_bytes!("../firmware/s3-timdma.elf")),
    ("s3-timer", include_bytes!("../firmware/s3-timer.elf")),
    ("s4", include_bytes!("../firmware/s4.elf")),
];

/// Simulated time per `run_for` call, and the most calls of a run (firmware that does not exit, e.g. the endless
/// S2 loop or a firmware waiting for input, is compared after that time).
const SLICE: SimDuration = SimDuration::from_ps(1_000_000_000);
const SLICES: usize = 20;

/// SRAM1-3 and SRAM4 of the U585.
const SRAM: [(u32, usize); 2] = [(0x2000_0000, 768 << 10), (0x2800_0000, 16 << 10)];

/// Everything compared between runs.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Observed {
    exits: Vec<Exit>,
    now_ps: u64,
    pub(crate) cpu_cycles: u64,
    counters: [u64; 4],
    stdout: Vec<u8>,
    stderr: Vec<u8>,
    registers: CortexMRegisters,
    /// SRAM as `(address, value)` of every non-zero word (zeros compare equal without listing 784 KiB).
    sram: Vec<(u32, u32)>,
    /// Blocks entered (chained ones included) and helper calls.
    jit: [u64; 2],
}

/// Runs `elf` on a board of assembly `A` under `jit` for up to [`SLICES`] slices or until it stops; what was
/// observed, the counters of its counting recorder and the host bytes of the code cache.
pub(crate) fn observe<A: Assembly>(elf: &[u8], jit: EngineConfig) -> (Observed, RunCounts, usize) {
    let recorder = Recorder::counting();
    let mut board = Board::with_recorder(A::default(), MemConsole::new(), jit, recorder);
    board.load(&Image::from_elf(elf).unwrap()).unwrap();
    let mut exits = Vec::new();
    for _ in 0..SLICES {
        let exit = board.machine().run_for(SLICE).unwrap();
        exits.push(exit);
        if exit != Exit::TimeReached {
            break;
        }
    }
    let mut sram = Vec::new();
    for (base, size) in SRAM {
        let mut bytes = vec![0; size];
        assert!(board.machine().read_memory(base, &mut bytes));
        let words = (base..).step_by(4).zip(bytes.as_chunks::<4>().0);
        sram.extend(words.filter_map(|(a, &w)| {
            let w = u32::from_le_bytes(w);
            (w != 0).then_some((a, w))
        }));
    }
    let console = board.semihosting().console();
    let (stdout, stderr) = (console.stdout.clone(), console.stderr.clone());
    let m = board.machine();
    let c = m.profiler().counts();
    let observed = Observed {
        exits,
        now_ps: m.now().as_ps(),
        cpu_cycles: m.cpu_cycles().get(),
        counters: [
            Counter::Deliveries,
            Counter::Mmio,
            Counter::Timers,
            Counter::Commits,
        ]
        .map(|k| c[k]),
        stdout,
        stderr,
        registers: *m.core::<CortexM>().unwrap().registers(),
        sram,
        jit: [c[Counter::Blocks], c[Counter::HelperCalls]],
    };
    (observed, c, m.jit_cache_size().code_bytes)
}
