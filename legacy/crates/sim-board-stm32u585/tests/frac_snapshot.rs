//! Machine snapshots on the fractional 48 MHz clock (20 833 1/3 ps per cycle; `tests/firmware/frac_48mhz.c`, see `frac_clock.rs`),
//! the clock `snapshot.rs` no longer reaches since the bench runs at 160 MHz: snapshots before and across the RCC clock
//! switch (MSIS to 48 MHz, RCC-063-msi-range) and while GPDMA1 copies a block with deferred beats restore exactly, with the
//! same checks as `snapshot.rs` (a snapshot changes nothing, a restore in place and into a fresh machine continues as the
//! original run did).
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

const FRAC_48MHZ: &[u8] = include_bytes!("firmware/frac-48mhz.elf");

/// SRAM1..3 and SRAM4: base address and size.
const RAMS: [(u32, usize); 2] = [(0x2000_0000, 768 << 10), (0x2800_0000, 16 << 10)];

/// The workload leaves the 4 MHz reset clock (250 ns per cycle) for MSIS at 48 MHz at about 300 µs.
const SWITCH_PS: u64 = 300_000_000;

/// An instant inside the first GPDMA block of the workload, which copies for 192 cycles = 4.0 µs from about 322 µs
/// (`check` asserts that a channel copies at that instant).
const FRAC_COPY_PS: u64 = 323_500_007;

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
fn snapshots_around_the_clock_switch_to_the_fractional_clock_restore_exactly() {
    // Restored before the switch, run across it.
    check(
        FRAC_48MHZ,
        SWITCH_PS - 10_000_003,
        SWITCH_PS + 10_000_000,
        false,
    );
}

#[test]
fn snapshots_while_gpdma_copies_on_the_fractional_clock_restore_exactly() {
    // GPDMA1 copies the first block, 96 words at 2 cycles each = 192 cycles x 20 833 1/3 ps = 4.0 µs.
    check(FRAC_48MHZ, FRAC_COPY_PS, 328_000_000, true);
}
