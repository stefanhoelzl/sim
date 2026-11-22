//! The views of the register image on the Bench board (mmio.md "Register image"): P1 polls USART1's `ISR` for
//! `TXE`, whose read method's memo is green until the transmit-complete instant; the image serves those reads from the
//! view until then, and the read at the expiry reaches the model. The run is the run with views off, in fewer
//! model calls.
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

const P1: &[u8] = include_bytes!("firmware/p1-uart-tx-endless.elf");

/// SRAM1-3 of the U585.
const SRAM: (u32, usize) = (0x2000_0000, 768 << 10);

/// A run of P1 for 2 ms in `jit` with the image off for `off`: the hash of SRAM, the time, the CPU cycles, and the
/// kind flips and `mmio`.
fn p1(jit: EngineConfig, off: &[ImageKind]) -> ((u64, u64, u64), (u64, u64)) {
    let mut board = Board::with_image_off(
        Bench::new(),
        MemConsole::new(),
        jit,
        Recorder::counting(),
        off,
    );
    board.load(&Image::from_elf(P1).unwrap()).unwrap();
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
fn p1s_status_polls_are_served_by_views_until_each_transmit_completes() {
    for jit in [
        EngineConfig::compile_first(),
        EngineConfig::interpret_only(),
    ] {
        let (viewed, (flips, mmio)) = p1(jit, &[]);
        let (called, (_, called_mmio)) = p1(jit, &[ImageKind::View]);
        assert_eq!(viewed, called, "{jit:?}");
        assert!(
            flips > 10,
            "{jit:?}: views come and end, {flips} kind flips"
        );
        assert!(
            mmio * 2 < called_mmio,
            "{jit:?}: {mmio} against {called_mmio} model accesses"
        );
    }
}
