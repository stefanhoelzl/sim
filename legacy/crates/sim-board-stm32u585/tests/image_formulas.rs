//! The counter formulas of the register image on the Bench board (mmio.md "Register image"): TIM2 `CNT`'s read method
//! returns the anchored counter, so once its memo is green and settled the image computes each read from the
//! counter's formula record at the access's instant, without a model call, until a cell the counter read changes.
//! P2 reads `CNT` at a run-time address (the handler's formula), the counter firmware at both kinds of address while
//! it changes the counter's form; each run is the run with formulas off, in far fewer model calls.
#![expect(
    clippy::unwrap_used,
    reason = "test helpers outside #[test] fns; a failed unwrap is a test failure"
)]

use std::hash::{DefaultHasher, Hash, Hasher};

use sim_board_stm32u585::{Bench, Board};
use sim_loader::Image;
use sim_machine::{EngineConfig, ImageKind, Recorder};
use sim_profile::Counter;
use sim_semihost::MemConsole;
use sim_types::SimDuration;

const P2: &[u8] = include_bytes!("firmware/p2-timebase-endless.elf");
const COUNTER: &[u8] = include_bytes!("firmware/counter-forms.elf");

/// SRAM1-3 of the U585.
const SRAM: (u32, usize) = (0x2000_0000, 768 << 10);

/// A run of `elf` for 2 ms in `jit` with the image off for `off`: the hash of SRAM, the time, the CPU cycles, and the
/// kind flips and `mmio`.
fn run(elf: &[u8], jit: EngineConfig, off: &[ImageKind]) -> ((u64, u64, u64), (u64, u64)) {
    let mut board = Board::with_image_off(
        Bench::new(),
        MemConsole::new(),
        jit,
        Recorder::counting(),
        off,
    );
    board.load(&Image::from_elf(elf).unwrap()).unwrap();
    let m = board.machine();
    m.run_for(SimDuration::from_ps(2_000_000_000)).unwrap();
    let mut bytes = vec![0; SRAM.1];
    assert!(m.read_memory(SRAM.0, &mut bytes));
    let mut hasher = DefaultHasher::new();
    bytes.hash(&mut hasher);
    let counts = m.profiler().counts();
    (
        (hasher.finish(), m.now().as_ps(), m.cpu_cycles().get()),
        (counts[Counter::KindFlips], counts[Counter::Mmio]),
    )
}

#[test]
fn tim2_cnt_reads_are_served_by_its_formula_and_read_what_the_model_reads() {
    // P2 reads SysTick's CVR, CSR, and CVR again, calls on the core's window, before each CNT read: of its model
    // accesses a quarter are CNT reads, all but those before each formula and its tries served.
    for (name, elf, share) in [("p2", P2, 5), ("counter", COUNTER, 2)] {
        for jit in [
            EngineConfig::compile_first(),
            EngineConfig::interpret_only(),
        ] {
            let (computed, (flips, mmio)) = run(elf, jit, &[]);
            let (called, (called_flips, called_mmio)) = run(elf, jit, &[ImageKind::Formula]);
            assert_eq!(computed, called, "{name} {jit:?}");
            assert!(
                flips > called_flips,
                "{name} {jit:?}: formulas come and go, {flips} against {called_flips} kind flips"
            );
            assert!(
                (called_mmio - mmio) * share > called_mmio,
                "{name} {jit:?}: {mmio} against {called_mmio} model accesses, 1 / {share} saved"
            );
        }
    }
}
