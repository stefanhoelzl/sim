//! Machine snapshots on the bench board (snapshots.md): taking a snapshot
//! changes nothing (run to A, snapshot, run to T: the state at T is the uninterrupted run's), and a restore continues
//! as the original run did (restore, run to T: the same state), both in place after the machine ran on and into a
//! fresh machine of the same description. The S2 benchmark (MMIO through the place index), and the 160 MHz workload
//! (`tests/firmware/split_160mhz.c`): snapshots before and after its RCC clock switch (`plat_init`: MSIS to PLL1 at 160 MHz) and
//! while GPDMA1 copies a block with deferred beats in its own granted ranges (machine-description.md "Deferred writers").
#![expect(
    clippy::unwrap_used,
    reason = "test helpers outside #[test] fns; a failed unwrap is a test failure"
)]

use sim_board_stm32u585::{Bench, Board};
use sim_cortex_m::CortexM;
use sim_loader::Image;
use sim_machine::{Exit, Snapshot};
use sim_periph_stm32::gpdma::{Gpdma, Inspect as _};
use sim_semihost::MemConsole;
use sim_types::SimDuration;

const S2_CONST: &[u8] = include_bytes!("firmware/s2-const.elf");
const SPLIT_160MHZ: &[u8] = include_bytes!("firmware/split-160mhz.elf");

/// SRAM1..3 and SRAM4: base address and size.
const RAMS: [(u32, usize); 2] = [(0x2000_0000, 768 << 10), (0x2800_0000, 16 << 10)];

/// The 160 MHz workload leaves the 4 MHz reset clock (250 ns per cycle) for PLL1 at about 319 µs.
const SWITCH_PS: u64 = 319_000_000;

fn board(elf: &[u8]) -> Box<Board<MemConsole>> {
    let mut board = Box::new(Board::new(Bench::new(), MemConsole::new()));
    board.load(&Image::from_elf(elf).unwrap()).unwrap();
    board
}

/// Runs to the absolute time `at_ps`.
fn run_to(board: &mut Board<MemConsole>, at_ps: u64) {
    let m = board.machine();
    let exit = m.run_for(SimDuration::from_ps(at_ps - m.now().as_ps()));
    assert_eq!(exit.unwrap(), Exit::TimeReached, "run to {at_ps} ps");
}

/// Everything guest-visible now: time, CPU cycles, the core with its registers, the RAM and the warnings since
/// the last call. Guest output is the semihosting probe's, which is no snapshot state (it stays with the host).
fn state(board: &mut Board<MemConsole>) -> String {
    let m = board.machine();
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for (base, size) in RAMS {
        let mut buf = vec![0; size];
        assert!(m.read_memory(base, &mut buf));
        for byte in buf {
            h = (h ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3);
        }
    }
    format!(
        "now {:?} cycles {:?} ram {h:x} warnings {:?} core {}",
        m.now(),
        m.cpu_cycles(),
        m.take_warnings(),
        serde_json::to_string(m.core::<CortexM>().unwrap()).unwrap(),
    )
}

/// Whether GPDMA1 has granted ranges now: a channel copies with deferred beats (the hidden inspection of
/// GPDMA's model, not a port).
fn deferring(board: &mut Board<MemConsole>) -> bool {
    let m = board.machine();
    m.model(m.find::<Gpdma>("gpdma1").unwrap()).deferring()
}

/// At `at` (absolute picoseconds, before `end_ps`; GPDMA1 copies with deferred beats there if `copying`): the
/// snapshot changes nothing, and a restore in place (after the machine ran to `end_ps`) and into a fresh board give
/// the uninterrupted run's state at `end_ps`.
fn check(elf: &[u8], at: u64, end_ps: u64, copying: bool) {
    let mut reference = board(elf);
    run_to(&mut reference, end_ps);
    let expected = state(&mut reference);
    let mut b = board(elf);
    run_to(&mut b, at);
    assert_eq!(deferring(&mut b), copying, "a channel copies at {at} ps");
    drop(state(&mut b));
    let snapshot = b.machine().snapshot().unwrap();
    assert_eq!(snapshot.now().as_ps(), at);
    run_to(&mut b, end_ps);
    assert_eq!(state(&mut b), expected, "snapshot at {at} ps, then on");
    b.machine().restore(&snapshot).unwrap();
    assert_eq!(b.machine().now().as_ps(), at, "back at the snapshot");
    run_to(&mut b, end_ps);
    assert_eq!(state(&mut b), expected, "restored in place at {at} ps");
    let mut fresh = board(elf);
    let bytes = snapshot.to_bytes();
    fresh
        .machine()
        .restore(&Snapshot::from_bytes(&bytes).unwrap())
        .unwrap();
    run_to(&mut fresh, end_ps);
    assert_eq!(state(&mut fresh), expected, "restored fresh at {at} ps");
}

#[test]
fn snapshots_of_the_mmio_benchmark_change_nothing_and_restore_exactly() {
    check(S2_CONST, 40_000_013, 60_000_000, false);
}

#[test]
fn snapshots_around_a_clock_switch_restore_exactly() {
    // Restored before the switch, run across it.
    check(
        SPLIT_160MHZ,
        SWITCH_PS - 10_000_003,
        SWITCH_PS + 10_000_000,
        false,
    );
}

#[test]
fn snapshots_while_gpdma_copies_with_deferred_beats_restore_exactly() {
    // GPDMA1 copies the first block, 96 words at 2 cycles each = 192 cycles x 6250 ps = 1.2 µs, from about 324.7 µs to 325.9 µs.
    check(SPLIT_160MHZ, 325_300_007, 328_000_000, true);
}

#[test]
fn a_restore_takes_the_state_of_the_snapshot() {
    let mut b = board(SPLIT_160MHZ);
    run_to(&mut b, SWITCH_PS + 1_000_000);
    let at_snapshot = state(&mut b);
    let snapshot = b.machine().snapshot().unwrap();
    assert_eq!(
        Snapshot::from_bytes(&snapshot.to_bytes()).unwrap(),
        snapshot
    );
    assert!(Snapshot::from_bytes(&[1, 2, 3]).is_err());
    run_to(&mut b, SWITCH_PS + 9_000_000);
    drop(state(&mut b));
    b.machine().restore(&snapshot).unwrap();
    assert_eq!(state(&mut b), at_snapshot);
}
