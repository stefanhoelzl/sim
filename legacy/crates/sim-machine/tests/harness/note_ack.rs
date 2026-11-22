//! A noted acknowledge's clear lies at the open of the note's instant (the reconciler's rule of TIM's "Acknowledge
//! and update event in one instant").
//!
//! A set by the receiver's own action in that instant stays set, whichever the harness runs first in it, also when
//! an earlier set was the latch's first; a set in an instant before is cleared. The request line drops at the
//! acknowledge, before the receiver takes it at its next edge, and shows no drop for a set the instant of the
//! acknowledge's delivery holds.

use sim_machine::{Harness, Partner};
use sim_periph::access::Request;
use sim_periph::model::{Reply, Requester};
use sim_periph::{Ack, Freq, Instant, Level, SimDuration};

/// The registers of `Acker`: `CTL.GO` (a write of 1 sets the request), `SR.PEND` (the request).
macro_rules! acker_regs {
    (@model { $($args:tt)* } { $($module:tt)* }) => {
        ::sim_regs_macro::__model! { { $($args)* } { $($module)* } {
            CTL @ 0x0 reset 0x0 { GO @ 0 rw; }
            SR @ 0x4 reset 0x0 { PEND @ 0 ro; }
        } }
    };
}

/// A requester whose request a write sets and whose noted acknowledge, taken at the next edge of `hclk`, clears it.
#[sim_regs_macro::model(regs = acker_regs)]
pub mod acker {
    use sim_periph::model::Requester;
    use sim_periph::model::noted::Note;
    use sim_periph::time::{Latch, LatchSource, Stamp, Step, Timeline, TimelineExt};
    use sim_periph::{Clock, FieldWrite, Level, Polled};

    /// The acker's description.
    pub struct Acker {}

    struct Model {
        #[sampled(clock = *self.hclk)]
        pub dma: Requester<Level>,
        pub hclk: Polled<Clock>,
        set: Stamp,
        cleared: Stamp,
    }

    impl Model {
        #[write(CTL.GO)]
        fn go(&mut self, req: FieldWrite<AckerCtl, bool>) {
            if req.written() {
                self.set.record();
            }
        }

        #[on_noted(dma)]
        fn acknowledged(&mut self, note: Note<()>) {
            self.cleared.record_note(&note);
        }

        #[continuous]
        fn request(&self) -> Latch<impl LatchSource> {
            Latch::since(Step::events(&self.set), &self.cleared).noted(&self.dma)
        }

        #[read(SR.PEND)]
        fn pending(&self) -> impl Timeline<Value = bool> {
            self.request()
        }

        /// The request line.
        #[must_use]
        pub fn dma(&self) -> impl Timeline<Value = Level> {
            self.request().map(Level::from)
        }
    }
}

use acker::Acker;

const CTL: u32 = 0x0;
const SR: u32 = 0x4;

/// The acknowledge's instant.
const T: Instant = Instant::from_ps(60);

/// A harness on a fresh acker, its clock at 1 GHz (an edge each 1 000 ps), and its DMA partner.
fn fresh() -> (Harness, Partner<Acker, Requester<Level>>) {
    let acker = Acker::default();
    let (dma, hclk) = (acker.dma(), acker.hclk());
    let mut h = Harness::of(acker).expect("the harness builds");
    h.clock(&hclk, Freq::hz(1_000_000_000).ok());
    let partner = h.partner(&dma);
    (h, partner)
}

/// A fresh acker at `T`.
fn at_60() -> (Harness, Partner<Acker, Requester<Level>>) {
    let (mut h, dma) = fresh();
    h.advance_to(T);
    (h, dma)
}

/// A fresh acker whose request a write at 30 ps set, at `T`.
fn set_at_30() -> (Harness, Partner<Acker, Requester<Level>>) {
    let (mut h, dma) = fresh();
    h.advance_to(Instant::from_ps(30));
    h.access(Request::write(CTL, 1));
    h.advance_to(T);
    (h, dma)
}

const ACK: Ack = Ack { last: false };

/// The changes of the request line after the build, in picoseconds.
fn line(h: &Harness, dma: &Partner<Acker, Requester<Level>>) -> Vec<(u64, bool)> {
    let history = h.history(dma.input()).into_iter();
    let changes = history.filter(|&(at, level)| at != Instant::ZERO || level.is_high());
    changes
        .map(|(at, level)| (at.as_ps(), level.is_high()))
        .collect()
}

#[test]
fn a_set_after_the_acknowledge_in_its_instant_stays() {
    let (mut h, dma) = at_60();
    h.push(dma.output(), ACK);
    h.access(Request::write(CTL, 1));
    h.advance(SimDuration::from_ps(2_000));
    assert_eq!(h.access(Request::read(SR)), Reply::ok(1));
}

#[test]
fn a_set_before_the_acknowledge_in_its_instant_stays() {
    let (mut h, dma) = at_60();
    h.access(Request::write(CTL, 1));
    h.push(dma.output(), ACK);
    h.advance(SimDuration::from_ps(2_000));
    assert_eq!(
        h.access(Request::read(SR)),
        Reply::ok(1),
        "the clear lies before the set"
    );
    let (mut h, dma) = at_60();
    h.same_instant(|s| {
        s.access(Request::write(CTL, 1));
        s.push(dma.output(), ACK);
    });
    h.advance(SimDuration::from_ps(2_000));
    assert_eq!(
        h.access(Request::read(SR)),
        Reply::ok(1),
        "in one harness instant"
    );
}

#[test]
fn a_set_in_an_instant_before_the_acknowledge_is_cleared() {
    let (mut h, dma) = at_60();
    h.access(Request::write(CTL, 1));
    h.advance(SimDuration::from_ps(2_000));
    h.push(dma.output(), ACK);
    h.advance(SimDuration::from_ps(2_000));
    assert_eq!(h.access(Request::read(SR)), Reply::ok(0));
}

/// The order the harness runs an acknowledge and a write of `T` in.
#[derive(Clone, Copy, Debug)]
enum Order {
    WriteFirst,
    AckFirst,
    OneInstant,
}

/// The set at 30 ps is the latch's first set; the acknowledge at `T` clears it, and the set by the acker's own write
/// in `T` stays, whichever runs first, past the noted reaction at the edge at 1 000 ps. The line shows no drop when
/// the write runs first or in the acknowledge's harness instant; an acknowledge first is a harness instant of its
/// own (instants.md "Details and edge cases"), whose commit delivers the drop before the write's instant raises the
/// line again.
#[test]
fn a_set_in_the_acknowledge_s_instant_stays_after_an_earlier_set() {
    for (order, want) in [
        (Order::WriteFirst, &[(30, true)][..]),
        (Order::OneInstant, &[(30, true)]),
        (Order::AckFirst, &[(30, true), (60, false), (60, true)]),
    ] {
        let (mut h, dma) = set_at_30();
        match order {
            Order::WriteFirst => {
                h.access(Request::write(CTL, 1));
                h.push(dma.output(), ACK);
            }
            Order::AckFirst => {
                h.push(dma.output(), ACK);
                h.access(Request::write(CTL, 1));
            }
            Order::OneInstant => {
                let replies = h.same_instant(|s| {
                    s.access(Request::write(CTL, 1));
                    s.push(dma.output(), ACK);
                });
                assert_eq!(replies, [Reply::ok(0)]);
            }
        }
        h.advance(SimDuration::from_ps(2_000));
        assert_eq!(
            h.access(Request::read(SR)),
            Reply::ok(1),
            "{order:?}: the set at 60 stays"
        );
        assert_eq!(line(&h, &dma), want, "{order:?}");
    }
}

/// The acknowledge drops the line at its own instant, before the acker takes it at its next edge (1 000 ps).
#[test]
fn the_line_drops_at_the_acknowledge() {
    let (mut h, dma) = set_at_30();
    h.push(dma.output(), ACK);
    h.advance(SimDuration::from_ps(1));
    assert_eq!(line(&h, &dma), [(30, true), (60, false)]);
    assert_eq!(
        h.access(Request::read(SR)),
        Reply::ok(0),
        "before the reaction"
    );
    h.advance(SimDuration::from_ps(2_000));
    assert_eq!(
        line(&h, &dma),
        [(30, true), (60, false)],
        "the reaction moves nothing"
    );
}
