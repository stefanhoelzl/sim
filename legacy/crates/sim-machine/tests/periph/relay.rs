//! Port arrays and triggers on stamps in a model on the harness.
//!
//! An input array reacts per element, a trigger per stamp, a value output array per element; triggers due at one
//! instant run in the source order of their methods, in one run and after a restore; a sampled input reacts to its
//! changes only. A root-sampled input reacts 1 ps after its change (instants.md, `k = 1`).

use sim_machine::Harness;
use sim_periph::describe::{InputHandle, OutputHandle};
use sim_periph::model::Stream;
use sim_periph::time::Step;
use sim_periph::{Instant, Level, SimDuration};

use relay::Relay;

/// Line `n` high records delay `n` 10 ps later, whose trigger raises pin `n` and sends `n` on `fired`.
#[sim_regs_macro::model]
pub mod relay {
    use sim_periph::model::Stream;
    use sim_periph::time::{Change, Stamp, Step};
    use sim_periph::{Each, Level, PortNumber, Sampled, SimDuration, State};

    /// The lines and the pins.
    pub type Line = PortNumber<0, 1>;

    /// The relay's description.
    pub struct Relay {}

    struct Model {
        pub lines: Each<Line, Sampled<Level>>,
        pub fired: Stream<u8>,
        raised: State<[bool; 2]>,
        delay_0: Stamp,
        delay_1: Stamp,
    }

    impl Model {
        #[on(lines[n])]
        fn line(&mut self, n: Line, change: &Change<Level>) {
            if change.to().is_high() {
                let delay = if n.number() == 0 {
                    &mut self.delay_0
                } else {
                    &mut self.delay_1
                };
                delay.record_after(SimDuration::from_ps(10));
            }
        }

        #[on(Step::events(&self.delay_0))]
        fn delay_0(&mut self) {
            self.raised[0] = true;
            self.fired.push(0);
        }

        #[on(Step::events(&self.delay_1))]
        fn delay_1(&mut self) {
            self.raised[1] = true;
            self.fired.push(1);
        }

        /// Pin `n`: high once delay `n` passed.
        #[must_use]
        pub fn pins(&self, n: Line) -> Level {
            Level::from(self.raised[n.number()])
        }
    }
}

/// A harness of a relay (joined: it has no registers) and its port handles.
struct Testbed {
    h: Harness,
    lines: [InputHandle<Relay, Level>; 2],
    pins: [OutputHandle<Relay, Level>; 2],
    fired: OutputHandle<Relay, Stream<u8>>,
}

fn testbed() -> Testbed {
    let r = Relay::default();
    let (lines, pins, fired) = ([r.lines(0), r.lines(1)], [r.pins(0), r.pins(1)], r.fired());
    let h = Harness::default()
        .join(r)
        .build()
        .expect("the harness builds");
    Testbed {
        h,
        lines,
        pins,
        fired,
    }
}

fn ps(n: u64) -> Instant {
    Instant::from_ps(n)
}

#[test]
fn array_ports_and_triggers_are_indexed_by_element() {
    let Testbed {
        mut h,
        lines,
        pins,
        fired,
    } = testbed();
    h.drive(&lines[1], Level::High);
    h.drive(&lines[0], Level::Low);
    h.advance(SimDuration::from_ps(10));
    assert_eq!(h.output(&pins[1]), Level::Low, "due at 11 ps");
    h.advance(SimDuration::from_ps(1));
    assert_eq!(h.output(&pins[1]), Level::High);
    assert_eq!(h.output(&pins[0]), Level::Low);
    assert_eq!(h.history(&pins[1]), [(ps(11), Level::High)]);
    assert_eq!(h.history(&pins[0]), []);
    assert_eq!(h.history(&fired), [(ps(11), 1)]);
}

#[test]
fn a_drive_of_one_element_keeps_the_timeline_of_another_element_of_its_group() {
    let Testbed {
        mut h, lines, pins, ..
    } = testbed();
    h.drive(
        &lines[0],
        Step::now(Level::Low).then_at(ps(20), Level::High),
    );
    h.drive(&lines[1], Level::High);
    h.advance_to(ps(31));
    assert_eq!(
        h.history(&pins[0]),
        [(ps(31), Level::High)],
        "line 0 rises at 20 ps although line 1 was driven after it: its delay passes at 31 ps"
    );
    assert_eq!(h.history(&pins[1]), [(ps(11), Level::High)]);
}

#[test]
fn a_restored_model_schedules_only_its_triggers_with_a_change_ahead() {
    let mut first = testbed();
    first.h.drive(&first.lines[1], Level::High);
    first.h.advance(SimDuration::from_ps(1));
    let snapshot = first.h.snapshot().expect("a snapshot");
    let Testbed {
        mut h, pins, fired, ..
    } = testbed();
    h.restore(&snapshot).expect("the restore");
    h.advance(SimDuration::from_ps(10));
    assert_eq!(h.output(&pins[1]), Level::High);
    assert_eq!(h.output(&pins[0]), Level::Low);
    assert_eq!(h.history(&fired), [(ps(11), 1)]);
}

#[test]
fn equal_time_triggers_run_in_source_order_in_one_run_and_after_a_restore() {
    // The order is state-derived (the order of the methods), not the
    // order of the records.
    let mut first = testbed();
    first.h.drive(&first.lines[1], Level::High);
    first.h.drive(&first.lines[0], Level::High);
    first.h.advance(SimDuration::from_ps(1));
    let snapshot = first.h.snapshot().expect("a snapshot");
    let both = [(ps(11), 0), (ps(11), 1)];
    for _ in 0..2 {
        let Testbed { mut h, fired, .. } = testbed();
        h.restore(&snapshot).expect("the restore");
        h.advance(SimDuration::from_ps(10));
        assert_eq!(
            h.history(&fired),
            both,
            "both due at 11 ps: rebuilt in source order, the same on every restore"
        );
    }
    first.h.advance(SimDuration::from_ps(10));
    assert_eq!(
        first.h.history(&first.fired),
        both,
        "recorded 1 then 0: one run gives the restored order"
    );
}

#[test]
fn a_sampled_input_without_a_change_does_not_react() {
    let Testbed {
        mut h, lines, pins, ..
    } = testbed();
    h.drive(&lines[0], Level::High);
    h.advance(SimDuration::from_ps(5));
    h.drive(&lines[0], Level::High);
    h.advance_to(ps(11));
    assert_eq!(
        h.history(&pins[0]).last(),
        Some(&(ps(11), Level::High)),
        "no change: no reaction, no restart"
    );
}

#[test]
fn a_sampled_input_reacts_to_each_change() {
    let Testbed {
        mut h, lines, pins, ..
    } = testbed();
    h.drive(&lines[0], Level::High);
    h.advance(SimDuration::from_ps(5));
    h.drive(&lines[0], Level::Low);
    h.advance(SimDuration::from_ps(1));
    h.drive(&lines[0], Level::High);
    h.advance_to(ps(16));
    assert_eq!(h.output(&pins[0]), Level::Low, "restarted at 7 ps");
    h.advance_to(ps(17));
    assert_eq!(
        h.history(&pins[0]),
        [(ps(17), Level::High)],
        "low, high: two reactions, restarted"
    );
}
