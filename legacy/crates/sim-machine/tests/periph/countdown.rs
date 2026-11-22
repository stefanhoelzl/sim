//! A countdown on the harness (testing.md "The running harness").
//!
//! Its registers, its triggers on its stamps, its inputs and outputs, its bus master, its snapshot, and the stimuli of
//! one instant. A root-sampled input reacts 1 ps after its change (instants.md, `k = 1`).

use sim_machine::Harness;
use sim_periph::access::{NeutralAttrs, Request};
use sim_periph::describe::{InputHandle, OutputHandle};
use sim_periph::model::{Reply, Stream};
use sim_periph::{BusError, Clock, Freq, Instant, Level, Reset, SimDuration, Size, Warning};

use countdown::{Countdown, TestWarning};

/// The registers of `Countdown`: `CTRL` (write-only: 1 starts the countdown, any other value cancels it), `STATUS`
/// (`EXPIRED`, cleared by its read), `RELOAD` (the countdown's length in ns), `DMA` (a write starts a copy of the word
/// at the written address to the address 4 above it).
macro_rules! countdown_regs {
    (@model { $($args:tt)* } { $($module:tt)* }) => {
        ::sim_regs_macro::__model! { { $($args)* } { $($module)* } {
            window 0x200;
            CTRL @ 0x0 reset 0x0 { V @ 0:32 rw; }
            STATUS @ 0x4 reset 0x0 { EXPIRED @ 0 ro; }
            RELOAD @ 0x8 reset 0x0 { V @ 0:32 rw; }
            DMA @ 0xC reset 0x0 { V @ 0:32 rw; }
        } }
    };
}

/// A tiny countdown that exercises the model API: a `CTRL` write of 1 starts a countdown of `RELOAD` ns (its
/// deadline a stamp, its trigger guarded by `running`), any other value cancels it; at its end it sets the
/// expired flag, ticks, sends `0x155` on `tx`, and warns. A `DMA` write records a copy at the write's instant,
/// a trigger that masters the bus (its action takes the bus until phase 5's transfer masters) and keeps the
/// copy's bus error. `irq` follows the expired flag, `clk_out` the kernel clock input. Each item on `trigger`
/// ticks and starts the countdown; an asserted `rst` resets the whole model.
#[sim_regs_macro::model(regs = countdown_regs, unmapped = Fault)]
pub mod countdown {
    use sim_periph::model::{Effects, Stream};
    use sim_periph::time::{Stamp, Step};
    use sim_periph::{
        Bus, BusError, Clock, FieldWrite, Instant, Level, MasterAccess, Polled, Reset, Sampled,
        SimDuration, Size, State, access::NeutralAttrs,
    };
    use sim_regs_macro::ModelWarning;
    use sim_types::Addr;

    /// The warnings of the countdown.
    #[derive(Debug, ModelWarning)]
    pub enum TestWarning {
        /// The countdown ended.
        Expired,
    }

    /// The countdown's description.
    pub struct Countdown {}

    impl sim_periph::middleware::MasterPorts for Model {
        type Port = ();
    }

    struct Model {
        pub kernel_clock: Polled<Clock>,
        pub trigger: Sampled<Stream<()>>,
        pub rst: Sampled<Reset>,
        pub tick: Stream<()>,
        pub tx: Stream<u16>,
        expired: State<bool>,
        deadline: Stamp,
        running: State<bool>,
        copy_from: State<u32>,
        copy_error: State<Option<BusError>>,
        copy_at: Stamp,
    }

    impl Model {
        /// Each item ticks and starts the countdown.
        #[on(trigger)]
        fn triggered(&mut self, items: &[()]) {
            for () in items {
                self.tick.push(());
            }
            self.start();
        }

        /// Back to the reset state while asserted.
        #[on(rst)]
        fn rst(&mut self) {
            if self.rst.is_asserted() {
                self.reset();
            }
        }

        #[on(Step::events(&self.deadline), when = *self.running)]
        fn expiry(&mut self, fx: &mut Effects) {
            *self.running = false;
            *self.expired = true;
            self.tick.push(());
            self.tx.push(0x155);
            fx.warn(TestWarning::Expired);
        }

        /// The copy the `DMA` write started.
        #[on(Step::events(&self.copy_at))]
        fn copy(&mut self, fx: &mut Effects, bus: &mut dyn Bus) {
            *self.copy_error = self.transfer(fx.instant(), bus).err();
        }

        /// The expired flag.
        #[must_use]
        pub fn irq(&self) -> Level {
            Level::from(*self.expired)
        }

        /// The kernel clock.
        #[continuous]
        pub fn clk_out(&self) -> Clock {
            (*self.kernel_clock).into()
        }

        /// Write-only: a read is refused.
        #[read(CTRL.V)]
        fn ctrl(&self) -> Result<u32, BusError> {
            Err(BusError::Unmapped)
        }

        /// 1 starts the countdown, any other value cancels it.
        #[write(CTRL.V)]
        fn ctrl_written(&mut self, req: FieldWrite<CountdownCtrl, u32>) {
            if req.written() == 1 {
                self.start();
            } else {
                *self.running = false;
            }
        }

        /// The expired flag, cleared by the read.
        #[read(STATUS.EXPIRED)]
        fn status(&mut self) -> bool {
            let expired = *self.expired;
            *self.expired = false;
            expired
        }

        /// Starts the copy from the written address.
        #[write(DMA.V)]
        fn dma_written(&mut self, req: FieldWrite<CountdownDma, u32>) {
            *self.copy_from = req.written();
            self.copy_at.record();
        }
    }

    impl Model {
        fn start(&mut self) {
            let reload = SimDuration::from_ns(u64::from(*self.reload.v));
            self.deadline.record_after(reload.unwrap_or_default());
            *self.running = true;
        }

        fn transfer(&self, now: Instant, bus: &mut dyn Bus) -> Result<(), BusError> {
            let at = |addr: u32| MasterAccess {
                addr: Addr::new(addr),
                size: Size::Word,
                now,
                attrs: NeutralAttrs::PRIVILEGED,
            };
            let v = bus.on(()).read(at(*self.copy_from))?;
            bus.on(()).write(at(self.copy_from.wrapping_add(4)), v)
        }
    }

    /// The tests that read the private `Model` (`Harness::inspect`).
    mod inspected {
        use sim_periph::access::{NeutralAttrs, Request};
        use sim_periph::{BusError, Freq, Instant, Reset, SimDuration, Size};

        use super::super::{CTRL, DMA, RELOAD, SRAM, STATUS, countdown, expired_countdown, ns};
        use super::Model;
        use sim_machine::{Harness, Memory};
        use sim_periph::model::Reply;

        #[test]
        fn a_read_with_effects_has_no_peek() {
            let (h, _) = expired_countdown();
            assert_eq!(
                (h.peek(STATUS), h.inspect(|m: &Model| *m.expired)),
                (None, true),
                "a read with effects has no peek"
            );
        }

        #[test]
        fn inputs_reach_their_field() {
            let (mut h, p) = countdown();
            let f = Freq::hz(16_000_000).expect("a rate");
            h.clock(&p.kernel_clock, f);
            assert_eq!(h.output(&p.clk_out), Some(f));
            assert_eq!(h.inspect(|m: &Model| m.kernel_clock.freq()), Some(f));
            h.access(Request::write(RELOAD, 10));
            h.push(&p.trigger, ());
            h.advance_to(ns(5));
            let started = Instant::from_ps(10_001);
            assert_eq!(
                h.inspect(|m: &Model| *m.deadline),
                Some(started),
                "the trigger, sampled 1 ps after its push, started the countdown"
            );
            h.drive(&p.rst, Reset::Asserted);
            h.advance_to(ns(20));
            assert_eq!(h.history(&p.tx), [], "reset cancels the countdown");
            assert_eq!(
                h.output(&p.clk_out),
                Some(f),
                "inputs follow the wire, not the reset"
            );
            assert_eq!(h.inspect(|m: &Model| *m.rst), Reset::Asserted);
        }

        #[test]
        fn off_on_a_stopped_clock_leaves_it_as_it_is() {
            let (mut h, p) = countdown();
            let held = h.inspect(|m: &Model| *m.kernel_clock);
            h.advance_to(ns(5));
            h.clock(&p.kernel_clock, None);
            assert_eq!(
                h.inspect(|m: &Model| *m.kernel_clock),
                held,
                "the same stopped clock"
            );
            assert!(h.history(&p.clk_out).is_empty(), "nothing handed over");
        }

        #[test]
        fn bus_master_accesses_go_through_the_bus() {
            let c = super::Countdown::default();
            let mut h = Harness::default()
                .at(0, c)
                .at(SRAM, Memory::new(8))
                .at(0x4000_0000, Memory::new(4))
                .build()
                .expect("the harness builds");
            h.access(Request::write(SRAM, 0xDEAD_BEEF));
            // Each copy at an instant of its own after `Instant::ZERO`.
            let copy = |h: &mut Harness, from: u32| {
                h.advance(SimDuration::from_ns(1).expect("a duration"));
                h.access(Request::write(DMA, from));
                h.advance_to(h.now());
                h.inspect(|m: &Model| *m.copy_error)
            };
            assert_eq!(copy(&mut h, SRAM), None);
            assert_eq!(h.access(Request::read(SRAM + 4)), Reply::ok(0xDEAD_BEEF));
            assert_eq!(
                h.access(
                    Request::read(SRAM + 6)
                        .with_size(Size::Half, Size::Half.lanes_at(SRAM + 6))
                        .with_attrs(NeutralAttrs::UNPRIVILEGED)
                ),
                Reply::ok(0xDEAD)
            );
            assert_eq!(h.accesses(SRAM..SRAM + 8).len(), 5);
            assert_eq!(
                copy(&mut h, 0x4000_0000),
                Some(BusError::Unmapped),
                "write side fails"
            );
            assert_eq!(copy(&mut h, 0x3000_0000), Some(BusError::Unmapped));
            assert_eq!(
                h.access(
                    Request::write(0x3000_0000, 1)
                        .with_size(Size::Byte, Size::Byte.lanes_at(0x3000_0000))
                ),
                Reply::err(BusError::Unmapped)
            );
        }

        #[test]
        fn the_register_accesses_of_an_instant_run_before_its_deliveries() {
            let (mut h, p) = countdown();
            h.same_instant(|i| {
                i.push(&p.trigger, ());
                i.access(Request::write(RELOAD, 50));
            });
            // The trigger started the countdown with the reload the later write gave, not with 0.
            h.advance_to(ns(50));
            assert!(!h.inspect(|m: &Model| *m.expired), "not at 1 ps");
            h.advance_to(Instant::from_ps(50_001));
            assert!(
                h.inspect(|m: &Model| *m.expired),
                "expired at 50 ns and 1 ps"
            );
        }

        #[test]
        fn the_triggers_due_at_the_instant_run_in_it_after_its_stimuli() {
            let c = super::Countdown::default();
            let mut h = Harness::default()
                .at(0, c)
                .at(SRAM, Memory::new(8))
                .build()
                .expect("the harness builds");
            h.advance_to(ns(1));
            h.same_instant(|i| {
                i.access(Request::write(DMA, 0x3000_0000));
                i.access(Request::write(DMA, SRAM));
            });
            h.advance_to(h.now());
            let addrs: Vec<u32> = h.accesses(SRAM..SRAM + 8).iter().map(|a| a.addr).collect();
            assert_eq!(
                addrs,
                [SRAM, SRAM + 4],
                "the copy recorded at this instant ran in it once, after both writes: a read and a write, none \
                 from the first write's address"
            );
            assert_eq!(h.inspect(|m: &Model| *m.copy_error), None);
            assert_eq!(h.now(), ns(1), "no time passes");
        }

        #[test]
        fn a_trigger_whose_guard_turned_false_does_not_fire() {
            let (mut h, p) = countdown();
            h.access(Request::write(RELOAD, 10));
            h.access(Request::write(CTRL, 1));
            h.access(Request::write(CTRL, 0));
            h.access(Request::write(CTRL, 0));
            assert!(!h.inspect(|m: &Model| *m.running));
            h.advance_to(ns(1_000));
            assert_eq!(h.output(&p.irq), sim_periph::Level::Low);
            assert_eq!(h.history(&p.tick), []);
            assert_eq!(h.now(), ns(1_000));
            h.advance_to(ns(5));
            assert_eq!(h.now(), ns(1_000), "time never runs backwards");
        }
    }
}

/// Where the tests place memory.
const SRAM: u32 = 0x2000_0000;

const CTRL: u32 = 0x0;
const STATUS: u32 = 0x4;
const RELOAD: u32 = 0x8;
const DMA: u32 = 0xC;

fn ns(n: u64) -> Instant {
    Instant::from_ps(n * 1_000)
}

/// The port handles of a countdown.
struct Ports {
    kernel_clock: InputHandle<Countdown, Clock>,
    trigger: InputHandle<Countdown, Stream<()>>,
    rst: InputHandle<Countdown, Reset>,
    tick: OutputHandle<Countdown, Stream<()>>,
    tx: OutputHandle<Countdown, Stream<u16>>,
    irq: OutputHandle<Countdown, Level>,
    clk_out: OutputHandle<Countdown, Clock>,
}

/// A harness of a countdown at 0 and its port handles.
fn countdown() -> (Harness, Ports) {
    let c = Countdown::default();
    let p = Ports {
        kernel_clock: c.kernel_clock(),
        trigger: c.trigger(),
        rst: c.rst(),
        tick: c.tick(),
        tx: c.tx(),
        irq: c.irq(),
        clk_out: c.clk_out(),
    };
    (Harness::of(c).expect("the harness builds"), p)
}

/// A countdown started with reload 100 ns and run until it fired.
fn expired_countdown() -> (Harness, Ports) {
    let (mut h, p) = countdown();
    h.access(Request::write(RELOAD, 100));
    h.access(Request::write(CTRL, 1));
    h.advance(SimDuration::from_ns(100).expect("a duration"));
    (h, p)
}

#[test]
fn the_build_gives_the_initial_outputs() {
    let (h, p) = countdown();
    assert_eq!(h.output(&p.irq), Level::Low);
    assert_eq!(h.output(&p.clk_out), None);
    assert_eq!(
        h.history(&p.irq),
        [],
        "a history holds the changes since the build"
    );
    assert_eq!(
        h.history(&p.clk_out),
        [],
        "a stopped clock is not handed over at its first commit"
    );
    assert_eq!(h.now(), Instant::ZERO);
}

#[test]
fn triggers_fire_at_their_time_and_drive_outputs() {
    let (mut h, p) = countdown();
    h.access(Request::write(RELOAD, 100));
    assert_eq!(h.access(Request::read(RELOAD)), Reply::ok(100));
    h.access(Request::write(CTRL, 1));
    h.advance(SimDuration::from_ns(99).expect("a duration"));
    assert_eq!(h.output(&p.irq), Level::Low);
    h.advance(SimDuration::from_ns(1).expect("a duration"));
    assert_eq!(h.output(&p.irq), Level::High);
    h.advance(SimDuration::from_ns(1_000).expect("a duration"));
    assert_eq!(h.history(&p.tick), [(ns(100), ())], "one-shot");
}

#[test]
fn a_trigger_records_events_state_changes_and_warnings() {
    let (h, p) = expired_countdown();
    assert_eq!(h.history(&p.tx), [(ns(100), 0x155)]);
    assert_eq!(h.history(&p.tick), [(ns(100), ())]);
    assert_eq!(h.history(&p.irq), [(ns(100), Level::High)]);
    assert_eq!(h.warnings(), [Warning::from(TestWarning::Expired)]);
}

#[test]
fn reading_the_status_clears_the_expired_flag() {
    let (mut h, p) = expired_countdown();
    assert_eq!(h.access(Request::read(STATUS)), Reply::ok(1));
    assert_eq!(h.output(&p.irq), Level::Low);
    assert_eq!(
        h.history(&p.irq),
        [(ns(100), Level::High), (ns(100), Level::Low)]
    );
    assert_eq!(h.access(Request::read(STATUS)), Reply::ok(0), "cleared");
    assert_eq!(h.peek(CTRL), None, "a refused read has no peek");
}

#[test]
fn a_restart_replaces_the_scheduled_expiry() {
    let (mut h, p) = countdown();
    h.access(Request::write(RELOAD, 10));
    h.access(Request::write(CTRL, 1));
    h.advance(SimDuration::from_ns(5).expect("a duration"));
    h.access(Request::write(CTRL, 1));
    h.advance_to(ns(14));
    assert_eq!(h.history(&p.tx), [], "not at 10 ns");
    h.advance_to(ns(15));
    assert_eq!(h.history(&p.tx), [(ns(15), 0x155)], "fired once");
}

#[test]
fn value_outputs_record_changes_only() {
    let (mut h, p) = countdown();
    let f = Freq::hz(16_000_000).ok();
    h.clock(&p.kernel_clock, f);
    h.clock(&p.kernel_clock, f);
    h.clock(&p.kernel_clock, None);
    assert_eq!(
        h.history(&p.clk_out),
        [(Instant::ZERO, f), (Instant::ZERO, None)],
        "the stopped clock of the first commit is not handed over"
    );
}

#[test]
fn bus_errors_propagate() {
    let (mut h, _) = countdown();
    assert_eq!(
        h.access(Request::read(0x100)),
        Reply::err(BusError::Unmapped)
    );
    assert_eq!(
        h.access(Request::write(0x103, 0).with_size(Size::Half, Size::Half.lanes_at(0x103))),
        Reply::err(BusError::BadAccess),
        "an access across a word"
    );
}

#[test]
fn a_restored_model_continues_without_redelivering_its_outputs() {
    let (mut h, p) = countdown();
    h.clock(&p.kernel_clock, Freq::hz(5).ok());
    h.access(Request::write(RELOAD, 30));
    h.access(Request::write(CTRL, 1));
    h.advance(SimDuration::from_ns(10).expect("a duration"));
    let snapshot = h.snapshot().expect("a snapshot");

    let (mut r, q) = countdown();
    r.restore(&snapshot).expect("the restore");
    let (before, clk_before) = (r.history(&q.irq), r.history(&q.clk_out));
    assert_eq!(
        (&before, &clk_before),
        (&h.history(&p.irq), &h.history(&p.clk_out)),
        "the restored outputs count as delivered: the restore adds no change"
    );
    assert_eq!(r.output(&q.clk_out), Freq::hz(5).ok());
    assert_eq!(r.next_due(), Some(ns(30)), "the armed trigger is rebuilt");
    r.advance_to(ns(30));
    assert_eq!(
        r.history(&q.irq)[before.len()..],
        [(ns(30), Level::High)],
        "the scheduled trigger fires"
    );
    r.clock(&q.kernel_clock, None);
    assert_eq!(
        r.history(&q.clk_out)[clk_before.len()..],
        [(ns(30), None)],
        "the stop is the one change after the restore"
    );
}

#[test]
fn the_history_keeps_its_own_copies() {
    let (mut h, p) = expired_countdown();
    h.drive(&p.rst, Reset::Asserted);
    h.advance(SimDuration::from_ps(1));
    assert_eq!(h.history(&p.tx), [(ns(100), 0x155)]);
    assert_eq!(h.output(&p.irq), Level::Low, "reset");
}

#[test]
fn stimuli_in_one_instant_record_events_each_and_state_once() {
    let (mut h, p) = countdown();
    let f = Freq::hz(16_000_000).ok();
    h.advance_to(ns(1));
    let read = h.same_instant(|i| {
        i.clock(&p.kernel_clock, f);
        i.push(&p.trigger, ());
        i.push(&p.trigger, ());
        i.clock(&p.kernel_clock, None);
        i.access(Request::read(RELOAD));
    });
    assert_eq!(read, [Reply::ok(0)]);
    // The pushes reach the countdown at their sampling, 1 ps later; the countdown they start (reload 0) is due in
    // that instant, a change its own action caused: it runs in it, after the action (timelines.md "Triggers on
    // timelines"): its tick and `tx` item, then `irq`.
    let at = Instant::from_ps(1_001);
    h.advance_to(at);
    assert_eq!(
        h.history(&p.tick),
        [(at, ()), (at, ()), (at, ())],
        "items never merged"
    );
    assert_eq!(h.history(&p.tx), [(at, 0x155)]);
    assert_eq!(h.history(&p.irq).last(), Some(&(at, Level::High)));
    assert_eq!(
        h.history(&p.clk_out),
        [],
        "the clock on and off again is no change"
    );
}

#[test]
fn state_changes_in_one_instant_are_recorded_with_their_net_value() {
    let (mut h, p) = expired_countdown();
    let replies = h.same_instant(|i| {
        i.access(Request::read(STATUS).with_attrs(NeutralAttrs::UNPRIVILEGED));
        i.access(Request::write(RELOAD, 7).with_attrs(NeutralAttrs::DEBUG));
        i.access(Request::write(RELOAD, 9));
    });
    assert_eq!(
        replies,
        [Reply::ok(1), Reply::ok(0), Reply::ok(0)],
        "the read of STATUS clears"
    );
    assert_eq!(h.access(Request::read(RELOAD)), Reply::ok(9));
    assert_eq!(h.history(&p.irq).last(), Some(&(ns(100), Level::Low)));
    assert_eq!(h.now(), ns(100), "no time passes");
}
