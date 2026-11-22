//! A clock input that reacts is a `Sampled<Clock>` (ports.md "Clock ports").
//!
//! Root-sampled, it reacts once per change of the clock's form (a rate, a stop, a start) at the sampling after it,
//! never on a cycle, and its reaction reads the new clock. The samplings on it follow every new value of its field:
//! at its sampling, at an unwatched take, at a leave, at the build's join, and at a reset's rejoin.

use sim_machine::Harness;
use sim_periph::access::Request;
use sim_periph::describe::InputHandle;
use sim_periph::model::Reply;
use sim_periph::{Clock, Freq, Instant, SimDuration};

/// The registers of `Rx`: `CHG.N` (the clock reactions), `KHZ.V` (the clock's rate as the last reaction read it),
/// `AT.PS` (the instant of the last clock reaction), `NOW.KHZ` (the rate the field holds), `TOOK.NS` (the instant of
/// the last reaction to `trg`), `CTL` (`WATCH`: the clock reaction's guard; `RST`: a system reset).
macro_rules! rx_regs {
    (@model { $($args:tt)* } { $($module:tt)* }) => {
        ::sim_regs_macro::__model! { { $($args)* } { $($module)* } {
            CHG @ 0x0 reset 0x0 { N @ 0:8 ro; }
            KHZ @ 0x4 reset 0x0 { V @ 0:32 ro; }
            AT @ 0x8 reset 0x0 { PS @ 0:32 ro; }
            NOW @ 0xC reset 0x0 { KHZ @ 0:32 ro; }
            TOOK @ 0x10 reset 0x0 { NS @ 0:32 ro; }
            CTL @ 0x14 reset 0x1 { WATCH @ 0 rw; RST @ 1 rw; }
        } }
    };
}

/// A receiver with a kernel clock that reacts, and an input sampled on it.
#[sim_regs_macro::model(regs = rx_regs)]
pub mod rx {
    use sim_periph::time::{Change, Stamp};
    use sim_periph::{Anchored, Clock, FieldWrite, Sampled, State};
    use sim_regs_macro::ResetKind;

    /// The one reset kind.
    #[derive(ResetKind)]
    pub enum Reset {
        /// The system reset.
        System,
    }

    /// The receiver's description.
    pub struct Rx {}

    struct Model {
        pub kernel_clock: Sampled<Clock>,
        #[sampled(clock = *self.kernel_clock)]
        #[survives(System)]
        pub trg: Sampled<bool>,
        #[default(true)]
        watch: State<bool>,
        #[survives(System)]
        changes: State<u8>,
        #[survives(System)]
        khz: State<u32>,
        #[survives(System)]
        at: Stamp,
        #[survives(System)]
        took: Stamp,
    }

    /// The rate of `clock` in kHz, 0 while it stands.
    fn khz(clock: &Anchored<Clock>) -> u32 {
        let khz = clock.freq().map_or(0, |f| f.num() / f.den() / 1_000);
        u32::try_from(khz).unwrap_or(u32::MAX)
    }

    impl Model {
        #[on(kernel_clock, when = *self.watch)]
        fn kernel_clock_changed(&mut self, change: &Change<Anchored<Clock>>) {
            *self.changes += 1;
            *self.khz = khz(&change.to());
            self.at.record();
        }

        #[on(trg)]
        fn sampled(&mut self) {
            self.took.record();
        }

        #[read(CHG.N)]
        fn changes(&self) -> u8 {
            *self.changes
        }

        #[read(KHZ.V)]
        fn reacted_khz(&self) -> u32 {
            *self.khz
        }

        #[read(AT.PS)]
        fn at(&self) -> u32 {
            u32::try_from((*self.at).map_or(0, sim_periph::Instant::as_ps)).unwrap_or(u32::MAX)
        }

        #[read(NOW.KHZ)]
        fn now_khz(&self) -> u32 {
            khz(&self.kernel_clock)
        }

        #[read(TOOK.NS)]
        fn took_ns(&self) -> u32 {
            u32::try_from((*self.took).map_or(0, |t| t.as_ps() / 1_000)).unwrap_or(u32::MAX)
        }

        #[read(CTL.WATCH)]
        fn watching(&self) -> bool {
            *self.watch
        }

        #[write(CTL.WATCH)]
        fn set_watch(&mut self, req: FieldWrite<RxCtl, bool>) {
            *self.watch = req.written();
        }

        #[write(CTL.RST)]
        fn rst(&mut self, req: FieldWrite<RxCtl, bool>) {
            if req.written() {
                self.reset(Reset::System);
            }
        }
    }
}

use rx::Rx;

const CHG: u32 = 0x0;
const KHZ: u32 = 0x4;
const AT: u32 = 0x8;
const NOW: u32 = 0xC;
const TOOK: u32 = 0x10;
const CTL: u32 = 0x14;

fn ns(v: u64) -> Instant {
    Instant::from_ps(v * 1_000)
}

fn mhz(v: u64) -> Option<Freq> {
    Freq::hz(v * 1_000_000).ok()
}

/// A harness on a fresh receiver, with the handles of its clock and of `trg`.
fn rx() -> (Harness, InputHandle<Rx, Clock>, InputHandle<Rx, bool>) {
    let rx = Rx::default();
    let (clock, trg) = (rx.kernel_clock(), rx.trg());
    (Harness::of(rx).expect("the harness builds"), clock, trg)
}

/// A receiver whose clock runs at 10 MHz from 0 (its edges at 100 ns, 200 ns, ...), with `trg` raised at 110 ns, so
/// its sampling waits for the edge at 200 ns.
fn rx_with_a_sampling_at_200_ns() -> (Harness, InputHandle<Rx, Clock>) {
    let (mut h, clock, trg) = rx();
    h.clock(&clock, mhz(10));
    h.advance_to(ns(110));
    h.drive(&trg, true);
    (h, clock)
}

#[test]
fn an_unconnected_sampled_clock_reads_stopped() {
    let (mut h, _, _) = rx();
    h.advance(SimDuration::from_ps(1_000));
    assert_eq!(h.access(Request::read(NOW)), Reply::ok(0));
    assert_eq!(h.access(Request::read(CHG)), Reply::ok(0), "no reaction");
}

#[test]
fn a_sampled_clock_reacts_once_per_change_of_form_and_never_on_a_cycle() {
    let (mut h, clock, _) = rx();
    h.advance_to(Instant::from_ps(1_000));
    h.clock(&clock, mhz(10));
    h.advance(SimDuration::from_ps(1_000_000));
    assert_eq!(
        h.access(Request::read(CHG)),
        Reply::ok(1),
        "a start; ten cycles add nothing"
    );
    assert_eq!(
        h.access(Request::read(AT)),
        Reply::ok(1_001),
        "root-sampled: 1 ps after the change"
    );
    assert_eq!(
        h.access(Request::read(KHZ)),
        Reply::ok(10_000),
        "the reaction reads the new rate"
    );
    h.clock(&clock, mhz(10));
    h.advance(SimDuration::from_ps(1_000_000));
    assert_eq!(
        h.access(Request::read(CHG)),
        Reply::ok(1),
        "the same form: no change"
    );
    let change = h.now();
    h.clock(&clock, mhz(20));
    h.advance(SimDuration::from_ps(1_000_000));
    assert_eq!(h.access(Request::read(CHG)), Reply::ok(2), "a rate change");
    let at = u32::try_from(change.as_ps() + 1).expect("in range");
    assert_eq!(h.access(Request::read(AT)), Reply::ok(at));
    assert_eq!(h.access(Request::read(KHZ)), Reply::ok(20_000));
    h.clock(&clock, None);
    h.advance(SimDuration::from_ps(1_000_000));
    assert_eq!(
        (h.access(Request::read(CHG)), h.access(Request::read(KHZ))),
        (Reply::ok(3), Reply::ok(0)),
        "a stop"
    );
    h.clock(&clock, mhz(10));
    h.advance(SimDuration::from_ps(1_000_000));
    assert_eq!(
        (h.access(Request::read(CHG)), h.access(Request::read(KHZ))),
        (Reply::ok(4), Reply::ok(10_000)),
        "a start"
    );
}

#[test]
fn an_input_sampled_on_a_sampled_clock_follows_the_new_rate_after_its_delivery() {
    let (mut h, clock) = rx_with_a_sampling_at_200_ns();
    h.advance_to(ns(130));
    h.clock(&clock, mhz(20));
    h.advance_to(ns(400));
    assert_eq!(
        h.access(Request::read(TOOK)),
        Reply::ok(180),
        "one period of 50 ns after 130 ns, not the old edge at 200 ns"
    );
    assert_eq!(h.access(Request::read(CHG)), Reply::ok(2));
}

#[test]
fn an_unwatched_sampled_clock_changes_at_once_and_its_samplings_follow() {
    let (mut h, clock) = rx_with_a_sampling_at_200_ns();
    h.access(Request::write(CTL, 0));
    h.advance_to(ns(130));
    h.clock(&clock, mhz(20));
    assert_eq!(
        h.access(Request::read(NOW)),
        Reply::ok(20_000),
        "taken at once"
    );
    h.advance_to(ns(400));
    assert_eq!(h.access(Request::read(TOOK)), Reply::ok(180));
    assert_eq!(
        h.access(Request::read(CHG)),
        Reply::ok(1),
        "no reaction while unwatched"
    );
}

#[test]
fn a_sampled_clock_that_leaves_the_watch_set_takes_its_kept_value_and_its_samplings_follow() {
    let (mut h, clock) = rx_with_a_sampling_at_200_ns();
    h.advance_to(ns(130));
    h.clock(&clock, mhz(20));
    h.access(Request::write(CTL, 0));
    assert_eq!(
        h.access(Request::read(NOW)),
        Reply::ok(20_000),
        "the kept value, taken at the leave"
    );
    h.advance_to(ns(400));
    assert_eq!(h.access(Request::read(TOOK)), Reply::ok(180));
    assert_eq!(
        h.access(Request::read(CHG)),
        Reply::ok(1),
        "no reaction for the change kept at the leave"
    );
}

#[test]
fn a_reset_rejoins_a_sampled_clock_with_no_reaction_and_its_samplings_follow() {
    let (mut h, clock) = rx_with_a_sampling_at_200_ns();
    h.advance_to(ns(150));
    h.clock(&clock, mhz(40));
    h.access(Request::write(CTL, 0b11));
    assert_eq!(
        h.access(Request::read(NOW)),
        Reply::ok(40_000),
        "the source's current value, joined"
    );
    h.advance_to(ns(400));
    assert_eq!(
        h.access(Request::read(CHG)),
        Reply::ok(1),
        "a join reacts to nothing"
    );
    assert_eq!(
        h.access(Request::read(TOOK)),
        Reply::ok(175),
        "one period of 25 ns after 150 ns"
    );
}

#[test]
fn the_build_joins_a_sampled_clock_with_no_reaction() {
    let (crystal, rx) = (crate::crystal::Crystal::default(), Rx::default());
    crystal.out().to(rx.kernel_clock());
    let trg = rx.trg();
    let mut h = Harness::default()
        .join(crystal)
        .at(0, rx)
        .build()
        .expect("the harness builds");
    assert_eq!(
        h.access(Request::read(NOW)),
        Reply::ok(1_000),
        "joined at once"
    );
    h.advance_to(ns(1_500));
    h.drive(&trg, true);
    h.advance_to(ns(3_000));
    assert_eq!(
        h.access(Request::read(CHG)),
        Reply::ok(0),
        "a join reacts to nothing"
    );
    assert_eq!(
        h.access(Request::read(TOOK)),
        Reply::ok(2_000),
        "at the 1 MHz edge"
    );
}

#[test]
fn a_snapshot_between_a_change_and_its_sampling_restores_both() {
    let (mut h, clock, _) = rx();
    h.advance_to(Instant::from_ps(1_000));
    h.clock(&clock, mhz(10));
    let snapshot = h.snapshot().expect("a snapshot");
    h.advance(SimDuration::from_ps(10_000));
    let ran = (
        h.access(Request::read(CHG)),
        h.access(Request::read(KHZ)),
        h.access(Request::read(AT)),
    );
    h.restore(&snapshot).expect("the restore");
    assert_eq!(
        h.access(Request::read(NOW)),
        Reply::ok(0),
        "the change still waits for its sampling"
    );
    h.advance(SimDuration::from_ps(10_000));
    assert_eq!(
        (
            h.access(Request::read(CHG)),
            h.access(Request::read(KHZ)),
            h.access(Request::read(AT))
        ),
        ran
    );
    assert_eq!(ran, (Reply::ok(1), Reply::ok(10_000), Reply::ok(1_001)));
}
