//! The place index of the CPU's slow path (mmio.md "Concepts"): a tap added at run time sees the accesses of
//! keys the index has places for.
#![expect(
    clippy::unwrap_used,
    reason = "test helpers outside #[test] fns; a failed unwrap is a test failure"
)]

use std::ops::Range;

use sim_board_stm32u585::{Bench, Board};
use sim_loader::Image;
use sim_machine::{EngineConfig, Interest, Recorder, Tap};
use sim_profile::Counter;
use sim_semihost::MemConsole;
use sim_types::SimDuration;

const S2_ENDLESS: &[u8] = include_bytes!("firmware/s2-const-endless.elf");

/// The windows S2 accesses: GPIOA and USART1.
const GPIOA: Range<u32> = 0x4202_0000..0x4202_0400;
const USART1: Range<u32> = 0x4001_3800..0x4001_3C00;

fn board(elf: &[u8]) -> Board<MemConsole> {
    let jit = EngineConfig::default();
    let mut board =
        Board::with_recorder(Bench::new(), MemConsole::new(), jit, Recorder::counting());
    board.load(&Image::from_elf(elf).unwrap()).unwrap();
    board
}

/// The tap hits of 100 µs of S2 after a tap on GPIOA and one on USART1 were added, as (tap, address, size,
/// data, response), and the MMIO accesses of that time.
fn tapped(board: &mut Board<MemConsole>) -> (Vec<String>, u64) {
    let m = board.machine();
    for range in [GPIOA, USART1] {
        m.add_tap(Tap {
            range,
            interest: Interest::Accesses,
            master: None,
        });
    }
    let before = m.profiler().counts()[Counter::Mmio];
    m.run_for(SimDuration::from_ps(100_000_000)).unwrap();
    let hits = m.take_tap_hits().iter().map(|h| format!("{h:?}")).collect();
    (hits, m.profiler().counts()[Counter::Mmio] - before)
}

#[test]
fn a_tap_added_at_run_time_sees_the_accesses_the_index_has_places_for() {
    let mut board = board(S2_ENDLESS);
    board
        .machine()
        .run_for(SimDuration::from_ps(500_000_000))
        .unwrap();
    let (hits, accesses) = tapped(&mut board);
    assert!(accesses > 1_000, "{accesses} accesses in 100 µs");
    assert_eq!(
        hits.len() as u64,
        accesses,
        "every MMIO access of S2 is seen"
    );
    for addr in [0x4202_0018_u32, 0x4202_0014, 0x4001_3800, 0x4001_381C] {
        let seen = format!("addr: {addr}, ");
        assert!(hits.iter().any(|h| h.contains(&seen)), "{addr:#x}");
    }
}
