//! Runtime hygiene (coding-guidelines.md, "Runtime hygiene"; specs/architecture/signals.md, "Guarantees"): the delivery
//! of signals allocates nothing, measured with `sim_test_support::allocations`. A producer with consumers of a level,
//! pulses, and a clock, warmed by one write, then writes that deliver, writes that change nothing, a loop of three
//! waves, and drives.

use sim::memory::Bus;
use sim::signal::Level;
use sim_test_support::allocations;

use crate::signals::{CLOCK, EchoChip, Echoes, LINE, PULSE, SOURCE, board, ps, word};

/// The echo chip's pinger, and its register whose write sets its line.
const PINGER: u32 = 0x100;

#[test]
fn deliveries_allocate_nothing() {
    let mut bus = board();
    let mut echo = Bus::<EchoChip>::new(Echoes::reset());
    bus.write(word(SOURCE + LINE), 1, || ps(1))
        .expect("the source takes the write");
    echo.write(word(PINGER), 1, || ps(1))
        .expect("the pinger takes the write");
    let counted = allocations(|| {
        for k in 0..1_000_u32 {
            let at = ps(10 + 10 * u64::from(k));
            let low = k % 2;
            bus.write(word(SOURCE + LINE), low, || at)
                .expect("the source takes the write");
            bus.write(word(SOURCE + LINE), low, || at)
                .expect("the source takes the write");
            bus.write(word(SOURCE + PULSE), 1, || at)
                .expect("the source takes the write");
            bus.write(word(SOURCE + CLOCK), 48 + 112 * low, || at)
                .expect("the source takes the write");
            echo.write(word(PINGER), low, || at)
                .expect("the pinger takes the write");
            bus.drive(|b| {
                b.host.set(0, Level::from(low == 0).into());
            });
        }
    });
    assert_eq!(counted, 0);
    let state = bus.state();
    assert_eq!(
        (
            state.sinks[0].reactions,
            state.counter.pulses,
            state.timer.reactions,
            state.hosted.reactions
        ),
        (1_001, 1_000, 1_000, 1_000)
    );
}
