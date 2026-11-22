//! A tool's peek of `IDR` over lazy pins (`DP3-lazy-lone-pin`): a pin in no net and without a tap is resolved only
//! where it's read, and a peek, which resolves nothing, reads it at the peek's instant: the value a read there
//! gives (GPIO-046-idr-pin-level), and a run with peeks is the run without them.
//!
//! A test binary of its own because the files of tests/gpio/ are protected requirement tests; it reuses their fixture.

#[path = "gpio/fixture.rs"]
#[expect(
    dead_code,
    reason = "shared fixture of the gpio test binary; this binary uses a part of it"
)]
mod fixture;
#[path = "gpio/regs.rs"]
#[expect(
    dead_code,
    reason = "shared register constants of the gpio test binary; this binary uses a part of them"
)]
mod regs;

use fixture::Fx;
use regs::{IDR, MODER, ODR, PUPDR};
use sim_periph::SimDuration;
use sim_periph_stm32::regs::gpio::GpioInstance;

/// Port C (every pin analog after reset) with PC3 in mode `mode3`.
const fn moder_pc3(mode3: u32) -> u32 {
    !(3 << 6) | mode3 << 6
}

/// The register writes of the run, each followed by [`STEP`]: PC3 output low, high, low, input without a pull,
/// pulled up, released again.
const WRITES: [(u32, u32); 6] = [
    (MODER, moder_pc3(0b01)),
    (ODR, 1 << 3),
    (ODR, 0),
    (MODER, moder_pc3(0b00)),
    (PUPDR, 0b01 << 6),
    (PUPDR, 0),
];

/// Four cycles of the port clock: every drive change has taken effect.
const STEP: SimDuration = SimDuration::from_ps(1_000_000);

/// What a run of [`run`] does after a write.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Look {
    /// Nothing.
    None,
    /// A peek of `IDR`.
    Peek,
    /// A read of `IDR`.
    Read,
}

/// What a run saw: `IDR` at each write it looked after, `IDR` read at its end, its warnings, and the bytes of its
/// snapshot there.
type Seen = (Vec<Option<u32>>, u32, usize, Vec<u8>);

/// The run of [`WRITES`] on port C, with `look(k)` after write `k`.
fn run(look: impl Fn(usize) -> Look) -> Seen {
    let mut fx = Fx::new("DP3-lazy-lone-pin", GpioInstance::Gpioc);
    let mut seen = Vec::new();
    for (k, (offset, value)) in WRITES.into_iter().enumerate() {
        fx.w(offset, value);
        fx.h.advance(STEP);
        match look(k) {
            Look::None => {}
            Look::Peek => seen.push(fx.h.peek(IDR)),
            Look::Read => seen.push(Some(fx.r(IDR))),
        }
    }
    let end = fx.r(IDR);
    let Ok(snapshot) = fx.h.snapshot() else {
        panic!("DP3-lazy-lone-pin: a snapshot at the end")
    };
    (seen, end, fx.h.warnings().len(), snapshot.to_bytes())
}

#[test]
fn a_peek_of_idr_between_drive_changes_reads_what_a_read_there_reads() {
    for k in 0..WRITES.len() {
        let at = |look| move |j| if j == k { look } else { Look::None };
        let peeked = run(at(Look::Peek)).0;
        assert_eq!(peeked, run(at(Look::Read)).0, "after write {k}");
    }
    let high = |j| if j == 1 { Look::Peek } else { Look::None };
    assert_eq!(run(high).0, [Some(1 << 3)], "PC3 driven high, never read");
}

#[test]
fn a_run_with_peeks_of_idr_is_the_run_without_them() {
    let (_, end, warnings, snapshot) = run(|_| Look::None);
    let (seen, peeked_end, peeked_warnings, peeked_snapshot) = run(|_| Look::Peek);
    assert_eq!(seen.len(), WRITES.len());
    assert_eq!(peeked_end, end, "a peek resolves nothing");
    assert_eq!(peeked_warnings, warnings);
    assert!(peeked_snapshot == snapshot, "the same state");
}
