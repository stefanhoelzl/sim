//! Clock inputs on the harness.
//!
//! ports.md "Clock ports": a clock input holds an anchored clock, a model counts its
//! edges with a `#[continuous]` counter and triggers on its count, and the harness drives it by frequency
//! (`Harness::clock`): a frequency change keeps the count and starts its grid at the change, a clock that is off
//! holds its count, on again it restarts (its next edge one period later), equal changes run in method order, and a
//! snapshot restores the counts and the triggers.
//!
//! The kernel clock reacts, so it is a `Sampled<Clock>` (ports.md "Clock ports"): root-sampled, its reaction runs
//! 1 ps after the change (instants.md, `k = 1`); the bus clock doesn't react, so it is a `Polled<Clock>`.

use sim_machine::Harness;
use sim_periph::access::Request;
use sim_periph::describe::InputHandle;
use sim_periph::model::Reply;
use sim_periph::{Clock, Freq, Instant, Reset};

use ticker::Ticker;

/// The registers of `Ticker`: a write of `TICK` sets a trigger `V` kernel edges after the write, a write of `BUS` one
/// `V` bus edges after it; a read of `COUNT` gives the kernel count.
macro_rules! ticker_regs {
    (@model { $($args:tt)* } { $($module:tt)* }) => {
        ::sim_regs_macro::__model! { { $($args)* } { $($module)* } {
            TICK @ 0x0 reset 0x0 { V @ 0:32 rw; }
            BUS @ 0x4 reset 0x0 { V @ 0:32 rw; }
            COUNT @ 0x8 reset 0x0 { V @ 0:32 ro; }
        } }
    };
}

/// Writes set triggers on the counts of the two clocks; the actions record their instants in `fired`, the kernel
/// clock's reaction the changes it sees in `changes` (the frequency and the count at the change). Asserting `rst`
/// resets the model.
#[sim_regs_macro::model(regs = ticker_regs)]
pub mod ticker {
    use serde::{Deserialize, Serialize};
    use sim_periph::model::Effects;
    use sim_periph::time::{Anchored, Change, Counter, Stamp};
    use sim_periph::{Clock, FieldWrite, Freq, Instant, Polled, Reset, Sampled, State};

    /// Which trigger fired.
    #[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
    pub enum Fired {
        /// The trigger on the kernel count.
        Tick,
        /// The trigger on the bus count.
        Bus,
    }

    /// The ticker's description.
    pub struct Ticker {}

    struct Model {
        pub kernel_clock: Sampled<Clock>,
        pub bus_clock: Polled<Clock>,
        pub rst: Sampled<Reset>,
        tick_at: State<Option<u32>>,
        bus_at: State<Option<u32>>,
        last: Stamp,
        fired: State<Vec<(Fired, Option<Instant>)>>,
        changes: State<Vec<(Option<Freq>, u64)>>,
    }

    impl Model {
        /// The edges of the kernel clock.
        #[continuous]
        fn kernel(&self) -> Counter {
            Counter::on(*self.kernel_clock)
        }

        /// The edges of the bus clock.
        #[continuous]
        fn bus(&self) -> Counter {
            Counter::on(*self.bus_clock)
        }

        #[on(self.kernel().reaches(self.tick_at.unwrap_or(0)), when = self.tick_at.is_some())]
        fn tick(&mut self) {
            self.log(Fired::Tick);
            *self.tick_at = None;
        }

        #[on(self.bus().reaches(self.bus_at.unwrap_or(0)), when = self.bus_at.is_some())]
        fn bus_tick(&mut self) {
            self.log(Fired::Bus);
            *self.bus_at = None;
        }

        #[on(kernel_clock)]
        fn kernel_clock_changed(&mut self, fx: &mut Effects, change: &Change<Anchored<Clock>>) {
            let clock = change.to();
            self.changes.push((clock.freq(), fx.value(&clock)));
        }

        /// Back to the reset state while asserted.
        #[on(rst)]
        fn rst(&mut self) {
            if self.rst.is_asserted() {
                self.reset();
            }
        }

        #[write(TICK.V)]
        fn tick_written(&mut self, fx: &mut Effects, req: FieldWrite<TickerTick, u32>) {
            *self.tick_at = Some(fx.value(&self.kernel()) + req.written());
        }

        #[write(BUS.V)]
        fn bus_written(&mut self, fx: &mut Effects, req: FieldWrite<TickerBus, u32>) {
            *self.bus_at = Some(fx.value(&self.bus()) + req.written());
        }

        #[read(COUNT)]
        fn count(&self) -> Anchored<Counter> {
            self.kernel()
        }

        /// Records the action's instant under `fired`.
        fn log(&mut self, fired: Fired) {
            self.last.record();
            let at = *self.last;
            self.fired.push((fired, at));
        }
    }

    /// The tests, which read the private `Model` (`Harness::inspect`).
    mod inspected {
        use sim_machine::Harness;
        use sim_periph::{Freq, Instant, Reset};

        use super::super::{count, mhz, ns, ticker, write};
        use super::{Fired, Model};

        /// What fired, with its instant.
        fn fired(h: &Harness) -> Vec<(Fired, Instant)> {
            h.inspect(|m: &Model| m.fired.to_vec())
                .into_iter()
                .map(|(name, at)| (name, at.expect("a recorded instant")))
                .collect()
        }

        /// The changes of the kernel clock the reaction saw.
        fn changes(h: &Harness) -> Vec<(Option<Freq>, u64)> {
            h.inspect(|m: &Model| m.changes.to_vec())
        }

        /// A frequency change keeps the count and starts the new grid at the change.
        #[test]
        fn a_frequency_change_keeps_the_count_and_starts_its_grid_at_the_change() {
            let (mut h, p) = ticker();
            h.clock(&p.kernel_clock, mhz(100));
            h.advance_to(ns(25));
            write(&mut h, 0x0, 10); // edge 2 + 10 = edge 12
            let before = h.snapshot().expect("a snapshot");
            h.advance_to(ns(1_000));
            assert_eq!(fired(&h), [(Fired::Tick, ns(120))], "unchanged");
            h.restore(&before).expect("the restore");
            h.advance_to(ns(55));
            h.clock(&p.kernel_clock, mhz(50)); // edge 5, 7 edges of 20 ns left
            h.advance_to(ns(1_000));
            assert_eq!(fired(&h), [(Fired::Tick, ns(195))]);
            assert_eq!(
                changes(&h),
                [(mhz(100), 0), (mhz(50), 5)],
                "the reaction sees the new clock"
            );
        }

        /// Off holds the count; on again restarts, its next edge one period after the switch-on.
        #[test]
        fn a_clock_that_is_off_holds_its_count_and_restarts_when_on_again() {
            let (mut h, p) = ticker();
            h.clock(&p.kernel_clock, mhz(100));
            write(&mut h, 0x0, 10);
            h.advance_to(ns(45));
            assert_eq!(count(&mut h), 4);
            h.clock(&p.kernel_clock, None);
            h.advance_to(ns(10_000));
            assert_eq!(count(&mut h), 4, "held");
            assert_eq!(fired(&h), [], "no trigger while off");
            h.clock(&p.kernel_clock, mhz(200));
            h.advance_to(ns(10_030));
            assert_eq!(
                fired(&h),
                [(Fired::Tick, ns(10_030))],
                "6 edges of 5 ns left"
            );
            assert_eq!(count(&mut h), 10);
            assert_eq!(
                changes(&h),
                [(mhz(100), 0), (None, 4), (mhz(200), 4)],
                "on at 0, off at the count reached, on again keeping it"
            );
        }

        /// Off and on again: a 100 MHz clock off at 105 000 ps and on again at 105 001 ps (inside its 11th period)
        /// has its next edge at 115 001 ps, one period after the switch-on. The sampling edge 1 ps after the stop
        /// splits the pair: a sampled input sees only what an edge sees (ports.md "Sampled inputs").
        #[test]
        fn off_and_on_inside_a_period_gives_the_next_edge_one_period_later() {
            let (mut h, p) = ticker();
            h.clock(&p.kernel_clock, mhz(100));
            h.advance_to(Instant::from_ps(105_000));
            h.clock(&p.kernel_clock, None);
            h.advance_to(Instant::from_ps(105_001));
            h.clock(&p.kernel_clock, mhz(100));
            write(&mut h, 0x0, 1);
            h.advance_to(Instant::from_ps(200_000));
            assert_eq!(fired(&h), [(Fired::Tick, Instant::from_ps(115_001))]);
        }

        #[test]
        fn equal_changes_run_in_method_order_whatever_the_write_order() {
            let (mut h, p) = ticker();
            h.clock(&p.kernel_clock, mhz(100));
            h.clock(&p.bus_clock, mhz(50));
            write(&mut h, 0x4, 5);
            write(&mut h, 0x0, 10);
            h.advance_to(ns(100));
            assert_eq!(
                fired(&h),
                [(Fired::Tick, ns(100)), (Fired::Bus, ns(100))],
                "written bus, tick: run in method order"
            );
        }

        #[test]
        fn clocks_are_independent() {
            let (mut h, p) = ticker();
            h.clock(&p.kernel_clock, mhz(100));
            h.clock(&p.bus_clock, mhz(100));
            write(&mut h, 0x0, 10);
            write(&mut h, 0x4, 10);
            h.clock(&p.bus_clock, mhz(10));
            h.clock(&p.bus_clock, mhz(10));
            h.advance_to(ns(1_000));
            assert_eq!(fired(&h), [(Fired::Tick, ns(100)), (Fired::Bus, ns(1_000))]);
            assert_eq!(changes(&h).len(), 1, "only kernel clock changes react");
        }

        #[test]
        fn triggers_on_a_clock_that_never_ran_do_not_fire() {
            let (mut h, _) = ticker();
            write(&mut h, 0x0, 1);
            h.advance_to(ns(1_000_000));
            assert_eq!(fired(&h), []);
        }

        #[test]
        fn snapshots_restore_counts_and_triggers() {
            let (mut h, p) = ticker();
            h.clock(&p.kernel_clock, mhz(100));
            h.clock(&p.bus_clock, mhz(50));
            write(&mut h, 0x0, 10);
            write(&mut h, 0x4, 10);
            h.advance_to(ns(35));
            let snapshot = h.snapshot().expect("a snapshot");
            let (mut r, q) = ticker();
            r.restore(&snapshot).expect("the restore");
            r.advance_to(ns(1_000));
            assert_eq!(
                fired(&r),
                [(Fired::Tick, ns(100)), (Fired::Bus, ns(200))],
                "the triggers restored as they were"
            );
            r.restore(&snapshot).expect("the restore");
            r.clock(&q.kernel_clock, mhz(50)); // edge 3 at 35 ns: 7 edges of 20 ns left
            r.advance_to(ns(1_000));
            assert_eq!(fired(&r), [(Fired::Tick, ns(175)), (Fired::Bus, ns(200))]);
        }

        #[test]
        fn reset_drops_the_triggers_and_keeps_the_clocks() {
            let (mut h, p) = ticker();
            h.clock(&p.kernel_clock, mhz(100));
            write(&mut h, 0x0, 10);
            h.drive(&p.rst, Reset::Asserted);
            h.advance_to(ns(1_000));
            assert_eq!(fired(&h), [], "the trigger is gone");
            assert_eq!(
                h.inspect(|m: &Model| m.kernel_clock.freq()),
                mhz(100),
                "clock inputs follow the producer, not the reset"
            );
        }
    }
}

fn ns(n: u64) -> Instant {
    Instant::from_ps(n * 1_000)
}

fn mhz(n: u64) -> Option<Freq> {
    Freq::hz(n * 1_000_000).ok()
}

/// The port handles of a ticker.
struct Ports {
    kernel_clock: InputHandle<Ticker, Clock>,
    bus_clock: InputHandle<Ticker, Clock>,
    rst: InputHandle<Ticker, Reset>,
}

/// A harness of a ticker at 0 and its port handles.
fn ticker() -> (Harness, Ports) {
    let t = Ticker::default();
    let p = Ports {
        kernel_clock: t.kernel_clock(),
        bus_clock: t.bus_clock(),
        rst: t.rst(),
    };
    (Harness::of(t).expect("the harness builds"), p)
}

fn write(h: &mut Harness, offset: u32, value: u32) {
    assert_eq!(h.access(Request::write(offset, value)), Reply::ok(0));
}

fn count(h: &mut Harness) -> u32 {
    h.access(Request::read(0x8))
        .into_result()
        .expect("COUNT reads")
}
