//! The register image's kinds against the image off (the oracle of the kinds: every engine
//! configuration uses the image, so mode equivalence alone checks no kind against the model): the bench workloads
//! P1 to P4, S2, and S3 and the counter firmware run with load kinds, views, counter formulas, and store kinds on in
//! compile-first, production, and interpret-only, whole and in odd slices, and the RAM, the time, and the CPU
//! cycles at every millisecond are those of the run with all four off.

use std::hash::{DefaultHasher, Hash, Hasher};

use sim_board_stm32u585::{Bench, Board};
use sim_loader::Image;
use sim_machine::{EngineConfig, Exit, ImageKind, Recorder};
use sim_semihost::MemConsole;
use sim_types::SimDuration;

/// The firmware the kinds are checked on.
const FIRMWARE: [(&str, &[u8]); 10] = [
    ("p1", include_bytes!("../firmware/p1-uart-tx-endless.elf")),
    ("p2", include_bytes!("../firmware/p2-timebase-endless.elf")),
    (
        "p3",
        include_bytes!("../firmware/p3-isr-status-endless.elf"),
    ),
    (
        "p4",
        include_bytes!("../firmware/p4-gpio-bitbang-endless.elf"),
    ),
    ("s2", include_bytes!("../firmware/s2-const-endless.elf")),
    ("s3-dma", include_bytes!("../firmware/s3-dma-endless.elf")),
    (
        "s3-multitimer",
        include_bytes!("../firmware/s3-multitimer-endless.elf"),
    ),
    (
        "s3-timdma",
        include_bytes!("../firmware/s3-timdma-endless.elf"),
    ),
    (
        "s3-timer",
        include_bytes!("../firmware/s3-timer-endless.elf"),
    ),
    ("counter", include_bytes!("../firmware/counter-forms.elf")),
];

/// SRAM1-3 and SRAM4 of the U585.
const SRAM: [(u32, usize); 2] = [(0x2000_0000, 768 << 10), (0x2800_0000, 16 << 10)];

/// One millisecond, and the run's length in them.
const MS: u64 = 1_000_000_000;
const RUN_MS: u64 = 8;

/// A slice that ends off every millisecond and every cycle edge of the 160 MHz clock.
const ODD_SLICE: u64 = 333_333_337;

/// The hash of SRAM, the time, and the CPU cycles of `board` now.
fn state(board: &mut Board<MemConsole>) -> (u64, u64, u64) {
    let mut hasher = DefaultHasher::new();
    for (base, size) in SRAM {
        let mut bytes = vec![0; size];
        assert!(board.machine().read_memory(base, &mut bytes));
        bytes.hash(&mut hasher);
    }
    let m = board.machine();
    (hasher.finish(), m.now().as_ps(), m.cpu_cycles().get())
}

/// [`state`] at every millisecond of a run of `elf` in `jit` in slices of `slice` ps, with the image off for `off`.
fn trace(elf: &[u8], jit: EngineConfig, off: &[ImageKind], slice: u64) -> Vec<(u64, u64, u64)> {
    let mut board =
        Board::with_image_off(Bench::new(), MemConsole::new(), jit, Recorder::off(), off);
    board.load(&Image::from_elf(elf).unwrap()).unwrap();
    let mut out = Vec::new();
    let mut at = 0;
    while at < RUN_MS * MS {
        let next = at.saturating_add(slice).min((at / MS + 1) * MS);
        let exit = board
            .machine()
            .run_for(SimDuration::from_ps(next - at))
            .unwrap();
        assert_eq!(exit, Exit::TimeReached);
        at = next;
        if at % MS == 0 {
            out.push(state(&mut board));
        }
    }
    out
}

#[test]
fn load_kinds_views_formulas_and_store_kinds_change_no_result_in_any_configuration_or_slicing() {
    for (name, elf) in FIRMWARE {
        let reference = trace(
            elf,
            EngineConfig::compile_first(),
            &[
                ImageKind::Load,
                ImageKind::View,
                ImageKind::Formula,
                ImageKind::Store,
            ],
            u64::MAX,
        );
        for jit in [
            EngineConfig::compile_first(),
            EngineConfig::production(),
            EngineConfig::interpret_only(),
        ] {
            assert_eq!(trace(elf, jit, &[], u64::MAX), reference, "{name} {jit:?}");
            assert_eq!(
                trace(elf, jit, &[], ODD_SLICE),
                reference,
                "{name} {jit:?} in slices"
            );
        }
    }
}
