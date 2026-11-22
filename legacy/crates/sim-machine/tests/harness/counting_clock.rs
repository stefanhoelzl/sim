//! A counting clock (time.md "Clocks", `Clock::counting`) in a model on the harness.
//!
//! A counter on the rising edges of a `Sampled<Level>` input steps at the instant of each rise, a prescaler behind
//! the counting clock divides them, a pulse inside one instant is no change, and a reset starts the count over.

use sim_machine::Harness;
use sim_periph::access::Request;
use sim_periph::model::Reply;
use sim_periph::{Level, SimDuration};

/// The registers of `Etr`: `CNT.V` (the rises of `etr`), `HALF.V` (every second rise), `RST.V` (1: a reset).
macro_rules! etr_regs {
    (@model { $($args:tt)* } { $($module:tt)* }) => {
        ::sim_regs_macro::__model! { { $($args)* } { $($module)* } {
            CNT @ 0x0 reset 0x0 { V @ 0:32 ro; }
            HALF @ 0x4 reset 0x0 { V @ 0:32 ro; }
            RST @ 0x8 reset 0x0 { V @ 0:8 rw; }
        } }
    };
}

/// A counter of the rising edges of `etr`, as TIM's external clock mode 2 counts `ETR`.
#[sim_regs_macro::model(regs = etr_regs)]
pub mod etr {
    use sim_periph::time::LevelChange;
    use sim_periph::{Anchored, Clock, Counter, FieldWrite, Level, Sampled};

    /// The counter's description.
    pub struct Etr {}

    struct Model {
        pub etr: Sampled<Level>,
    }

    impl Model {
        /// One edge per rise of `etr`.
        #[continuous]
        fn ext(&self) -> Clock {
            Clock::counting(&self.etr, |change| change.is_rising())
        }

        #[continuous]
        fn rises(&self) -> Counter {
            Counter::on(self.ext())
        }

        #[continuous]
        fn halves(&self) -> Counter {
            Counter::on(Clock::counting(&self.etr, |change| change.is_rising()).divide(2))
        }

        #[read(CNT.V)]
        fn cnt(&self) -> Anchored<Counter> {
            self.rises()
        }

        #[read(HALF.V)]
        fn half(&self) -> Anchored<Counter> {
            self.halves()
        }

        #[write(RST.V)]
        fn rst(&mut self, req: FieldWrite<EtrRst, u8>) {
            if req.written() == 1 {
                self.reset();
            }
        }
    }
}

const CNT: u32 = 0x0;
const HALF: u32 = 0x4;

/// 5 ns.
const HALF_PERIOD: SimDuration = SimDuration::from_ps(5_000);

/// `n` rises of `input`, 10 ns apart, each back to low 5 ns later.
fn pulses<D: sim_periph::model::Description>(
    h: &mut Harness,
    input: &sim_periph::describe::InputHandle<D, Level>,
    n: usize,
) {
    for _ in 0..n {
        h.advance(HALF_PERIOD);
        h.drive(input, Level::High);
        h.advance(HALF_PERIOD);
        h.drive(input, Level::Low);
    }
}

#[test]
fn a_counter_on_a_counting_clock_counts_the_rises_of_its_input_at_their_instant() {
    let part = etr::Etr::default();
    let etr = part.etr();
    let mut h = Harness::of(part).expect("the harness builds");
    h.advance(HALF_PERIOD);
    h.drive(&etr, Level::High);
    h.advance(SimDuration::from_ps(1));
    assert_eq!(
        h.access(Request::read(CNT)),
        Reply::ok(1),
        "the rise counts"
    );
    h.advance(HALF_PERIOD);
    h.drive(&etr, Level::Low);
    h.advance(SimDuration::from_ps(1));
    assert_eq!(
        h.access(Request::read(CNT)),
        Reply::ok(1),
        "a fall counts nothing"
    );
    pulses(&mut h, &etr, 4);
    assert_eq!(
        (h.access(Request::read(CNT)), h.access(Request::read(HALF))),
        (Reply::ok(5), Reply::ok(2))
    );
}

#[test]
fn a_rise_at_the_first_instant_counts() {
    let part = etr::Etr::default();
    let etr = part.etr();
    let mut h = Harness::of(part).expect("the harness builds");
    h.drive(&etr, Level::High);
    h.advance(SimDuration::from_ps(1));
    assert_eq!(h.access(Request::read(CNT)), Reply::ok(1));
}

#[test]
fn a_pulse_inside_one_instant_is_no_change_and_no_edge() {
    let part = etr::Etr::default();
    let etr = part.etr();
    let mut h = Harness::of(part).expect("the harness builds");
    h.same_instant(|s| {
        s.drive(&etr, Level::High);
        s.drive(&etr, Level::Low);
    });
    h.advance(HALF_PERIOD);
    assert_eq!(h.access(Request::read(CNT)), Reply::ok(0));
}

#[test]
fn a_reset_starts_the_count_over() {
    let part = etr::Etr::default();
    let etr = part.etr();
    let mut h = Harness::of(part).expect("the harness builds");
    pulses(&mut h, &etr, 3);
    assert_eq!(h.access(Request::read(CNT)), Reply::ok(3));
    assert_eq!(h.access(Request::write(0x8, 1)), Reply::ok(0));
    assert_eq!(
        h.access(Request::read(CNT)),
        Reply::ok(0),
        "the reset's count"
    );
    pulses(&mut h, &etr, 2);
    assert_eq!(
        (h.access(Request::read(CNT)), h.access(Request::read(HALF))),
        (Reply::ok(2), Reply::ok(1))
    );
}

/// The registers of `Pick`: `CNT.V` (the edges of the mux), `CTL.SEL` (0: the rises of `a`, 1: those of `b`).
macro_rules! pick_regs {
    (@model { $($args:tt)* } { $($module:tt)* }) => {
        ::sim_regs_macro::__model! { { $($args)* } { $($module)* } {
            CNT @ 0x0 reset 0x0 { V @ 0:32 ro; }
            CTL @ 0x4 reset 0x0 { SEL @ 0 rw values { A = 0, B = 1 }; }
        } }
    };
}

/// A mux over two anchored counting clocks, the rises of `a` and of `b`, and a counter on the mux.
#[sim_regs_macro::model(regs = pick_regs)]
pub mod pick {
    use sim_periph::time::LevelChange;
    use sim_periph::{Anchored, Clock, Counter, Level, Sampled};

    /// The mux's description.
    pub struct Pick {}

    struct Model {
        pub a: Sampled<Level>,
        pub b: Sampled<Level>,
    }

    impl Model {
        #[continuous]
        fn ca(&self) -> Clock {
            Clock::counting(&self.a, |change| change.is_rising())
        }

        #[continuous]
        fn cb(&self) -> Clock {
            Clock::counting(&self.b, |change| change.is_rising())
        }

        #[continuous]
        fn mux(&self) -> Clock {
            let selected = match *self.ctl.sel {
                CtlSel::A => self.ca(),
                CtlSel::B => self.cb(),
            };
            selected.into()
        }

        #[continuous]
        fn edges(&self) -> Counter {
            Counter::on(self.mux())
        }

        #[read(CNT.V)]
        fn cnt(&self) -> Anchored<Counter> {
            self.edges()
        }
    }
}

#[test]
fn a_mux_that_switches_at_the_instant_its_new_arm_steps_is_credited_no_step_of_that_arm() {
    let part = pick::Pick::default();
    let (a, b) = (part.a(), part.b());
    let mut h = Harness::of(part).expect("the harness builds");
    pulses(&mut h, &a, 3);
    pulses(&mut h, &b, 3);
    h.advance(HALF_PERIOD);
    assert_eq!(
        h.access(Request::read(CNT)),
        Reply::ok(3),
        "the mux followed `a`: its 3 rises"
    );
    // `b` steps from 3 to 4 in the instant the mux switches to it: the rise is delivered 1 ps after the drive, and
    // the write lands in that instant, after the delivery. The mux's count, 3, lies inside those steps.
    h.drive(&b, Level::High);
    h.advance(SimDuration::from_ps(1));
    assert_eq!(h.access(Request::write(0x4, 1)), Reply::ok(0));
    h.advance(HALF_PERIOD);
    assert_eq!(
        h.access(Request::read(CNT)),
        Reply::ok(3),
        "the switch keeps the count; `b`'s rise came before the mux followed it"
    );
    h.drive(&b, Level::Low);
    pulses(&mut h, &b, 1);
    h.advance(HALF_PERIOD);
    assert_eq!(
        h.access(Request::read(CNT)),
        Reply::ok(4),
        "a rise of `b` after the switch counts"
    );
}

#[test]
fn a_mux_takes_the_steps_of_the_arm_it_follows_across_a_snapshot() {
    let part = pick::Pick::default();
    let a = part.a();
    let mut h = Harness::of(part).expect("the harness builds");
    pulses(&mut h, &a, 2);
    let saved = h.snapshot().expect("a snapshot");
    pulses(&mut h, &a, 1);
    h.advance(HALF_PERIOD);
    assert_eq!(h.access(Request::read(CNT)), Reply::ok(3));
    h.restore(&saved).expect("the restore");
    pulses(&mut h, &a, 1);
    h.advance(HALF_PERIOD);
    assert_eq!(
        h.access(Request::read(CNT)),
        Reply::ok(3),
        "after the restore, a rise of the arm the mux follows counts"
    );
}

#[test]
fn a_mux_that_switches_in_the_instant_its_old_arm_steps_counts_that_step_once() {
    let part = pick::Pick::default();
    let (a, b) = (part.a(), part.b());
    let mut h = Harness::of(part).expect("the harness builds");
    pulses(&mut h, &a, 3);
    h.advance(HALF_PERIOD);
    // `a` steps from 3 to 4 in the instant the mux leaves it for `b`: the step counts through the old arm.
    h.drive(&a, Level::High);
    h.advance(SimDuration::from_ps(1));
    assert_eq!(h.access(Request::write(0x4, 1)), Reply::ok(0));
    h.advance(HALF_PERIOD);
    assert_eq!(
        h.access(Request::read(CNT)),
        Reply::ok(4),
        "the old arm's step at the switch counts once"
    );
    h.drive(&a, Level::Low);
    pulses(&mut h, &a, 1);
    pulses(&mut h, &b, 1);
    h.advance(HALF_PERIOD);
    assert_eq!(
        h.access(Request::read(CNT)),
        Reply::ok(5),
        "after the switch, `b`'s rise counts and `a`'s doesn't"
    );
}

/// The registers of `Mixed`: `CNT.V` (the edges of the mux), `CTL.SEL` (0: the rises of `a`, 1: a 100 MHz grid).
macro_rules! mixed_regs {
    (@model { $($args:tt)* } { $($module:tt)* }) => {
        ::sim_regs_macro::__model! { { $($args)* } { $($module)* } {
            CNT @ 0x0 reset 0x0 { V @ 0:32 ro; }
            CTL @ 0x4 reset 0x0 { SEL @ 0 rw values { Rises = 0, Grid = 1 }; }
        } }
    };
}

/// A mux over a counting clock (the rises of `a`) and a grid clock (the root clock divided by 10 000: an edge every
/// 10 ns), and a counter on the mux.
#[sim_regs_macro::model(regs = mixed_regs)]
pub mod mixed {
    use sim_periph::time::LevelChange;
    use sim_periph::{Anchored, Clock, Counter, Level, Sampled};

    /// The mux's description.
    pub struct Mixed {}

    struct Model {
        pub a: Sampled<Level>,
    }

    impl Model {
        #[continuous]
        fn rises(&self) -> Clock {
            Clock::counting(&self.a, |change| change.is_rising())
        }

        #[continuous]
        fn grid(&self) -> Clock {
            Clock::root().divide(10_000)
        }

        #[continuous]
        fn mux(&self) -> Clock {
            let selected = match *self.ctl.sel {
                CtlSel::Rises => self.rises(),
                CtlSel::Grid => self.grid(),
            };
            selected.into()
        }

        #[continuous]
        fn edges(&self) -> Counter {
            Counter::on(self.mux())
        }

        #[read(CNT.V)]
        fn cnt(&self) -> Anchored<Counter> {
            self.edges()
        }
    }
}

#[test]
fn a_mixed_mux_counts_the_step_or_edge_of_its_old_arm_at_each_switch_once() {
    let part = mixed::Mixed::default();
    let a = part.a();
    let mut h = Harness::of(part).expect("the harness builds");
    pulses(&mut h, &a, 2);
    // At 25 ns: `a` rises (delivered at 25 ns + 1 ps) in the instant the mux leaves it for the grid.
    h.advance(HALF_PERIOD);
    h.drive(&a, Level::High);
    h.advance(SimDuration::from_ps(1));
    assert_eq!(h.access(Request::write(0x4, 1)), Reply::ok(0));
    h.advance_to(sim_periph::Instant::from_ps(39_999));
    assert_eq!(
        h.access(Request::read(CNT)),
        Reply::ok(4),
        "2 rises, the rise at the switch, the grid edge at 30 ns"
    );
    // At 40 ns, a grid edge: the mux leaves the grid for the rises; the edge counts through the old arm.
    h.advance_to(sim_periph::Instant::from_ps(40_000));
    assert_eq!(h.access(Request::write(0x4, 0)), Reply::ok(0));
    h.advance(HALF_PERIOD);
    assert_eq!(
        h.access(Request::read(CNT)),
        Reply::ok(5),
        "the grid edge at the switch counts once"
    );
    h.drive(&a, Level::Low);
    pulses(&mut h, &a, 1);
    h.advance(HALF_PERIOD);
    assert_eq!(
        h.access(Request::read(CNT)),
        Reply::ok(6),
        "a rise after the switch back counts; the grid's edges don't"
    );
}

/// The registers of `Hop`: `CNT.V` (the edges of the mux), `CTL.HOP` (1: a rise of `a` moves the mux to `b` in the
/// rise's own operation), `INL.V` (the edges of the same mux, inline in the counter's form).
macro_rules! hop_regs {
    (@model { $($args:tt)* } { $($module:tt)* }) => {
        ::sim_regs_macro::__model! { { $($args)* } { $($module)* } {
            CNT @ 0x0 reset 0x0 { V @ 0:32 ro; }
            CTL @ 0x4 reset 0x0 { HOP @ 0 rw; }
            INL @ 0x8 reset 0x0 { V @ 0:32 ro; }
        } }
    };
}

/// `INL`: the counter of `Hop` and `Mixhop` whose mux is inline in its form.
const INL: u32 = 0x8;

/// A mux over the rises of `a` (arm 0) and of `b` (arm 1), whose arm a reaction to a rise of `a` moves, and a
/// counter on the mux, both as a method of its own and inline in the counter's form.
#[sim_regs_macro::model(regs = hop_regs)]
pub mod hop {
    use sim_periph::time::LevelChange;
    use sim_periph::{Anchored, Clock, Counter, Level, Sampled, State};

    /// The mux's description.
    pub struct Hop {}

    struct Model {
        pub a: Sampled<Level>,
        pub b: Sampled<Level>,
        /// An input whose reaction comes before the one of `a`.
        pub c: Sampled<Level>,
        arm: State<u8>,
        c_changes: State<u32>,
    }

    impl Model {
        #[continuous]
        fn ca(&self) -> Clock {
            Clock::counting(&self.a, |change| change.is_rising())
        }

        #[continuous]
        fn cb(&self) -> Clock {
            Clock::counting(&self.b, |change| change.is_rising())
        }

        #[on(c)]
        fn c_changed(&mut self) {
            *self.c_changes += 1;
        }

        #[continuous]
        fn mux(&self) -> Clock {
            let selected = match *self.arm {
                0 => self.ca(),
                _ => self.cb(),
            };
            selected.into()
        }

        #[continuous]
        fn edges(&self) -> Counter {
            Counter::on(self.mux())
        }

        #[continuous]
        fn inline_edges(&self) -> Counter {
            Counter::on(match *self.arm {
                0 => self.ca(),
                _ => self.cb(),
            })
        }

        #[on(a, when = change.is_rising())]
        fn a_rose(&mut self) {
            if *self.ctl.hop {
                *self.arm = 1;
            }
        }

        #[read(CNT.V)]
        fn cnt(&self) -> Anchored<Counter> {
            self.edges()
        }

        #[read(INL.V)]
        fn inl(&self) -> Anchored<Counter> {
            self.inline_edges()
        }
    }
}

#[test]
fn a_reaction_after_an_earlier_unchanged_sampling_of_the_instant_moves_the_mux_after_the_old_arms_step()
 {
    let part = hop::Hop::default();
    let (a, c) = (part.a(), part.c());
    let mut h = Harness::of(part).expect("the harness builds");
    pulses(&mut h, &a, 2);
    assert_eq!(h.access(Request::write(0x4, 1)), Reply::ok(0));
    // At 25 ns `c` pulses inside the instant (sampled, unchanged, its reaction placed first) and `a` rises.
    h.advance(HALF_PERIOD);
    h.drive(&c, Level::High);
    h.drive(&c, Level::Low);
    h.drive(&a, Level::High);
    h.advance(HALF_PERIOD);
    for counter in [CNT, INL] {
        assert_eq!(
            h.access(Request::read(counter)),
            Reply::ok(3),
            "the rise that moved the mux counts through the old arm, once ({counter:#x})"
        );
    }
}

#[test]
fn a_mux_that_a_reaction_moves_in_the_operation_of_its_old_arms_step_counts_that_step_once() {
    let part = hop::Hop::default();
    let (a, b) = (part.a(), part.b());
    let mut h = Harness::of(part).expect("the harness builds");
    pulses(&mut h, &a, 3);
    assert_eq!(h.access(Request::write(0x4, 1)), Reply::ok(0));
    pulses(&mut h, &a, 1);
    h.advance(HALF_PERIOD);
    for counter in [CNT, INL] {
        assert_eq!(
            h.access(Request::read(counter)),
            Reply::ok(4),
            "the rise that moved the mux counts through the old arm, once ({counter:#x})"
        );
    }
    pulses(&mut h, &b, 1);
    pulses(&mut h, &a, 1);
    h.advance(HALF_PERIOD);
    for counter in [CNT, INL] {
        assert_eq!(
            h.access(Request::read(counter)),
            Reply::ok(5),
            "then `b`'s rise counts and `a`'s doesn't ({counter:#x})"
        );
    }
}

/// The registers of `Mixhop`: `CNT.V` (the edges of the mux), `CTL.HOP` (1: a rise of `a` moves the mux to the grid
/// in the rise's own operation), `INL.V` (the edges of the same mux, inline in the counter's form).
macro_rules! mixhop_regs {
    (@model { $($args:tt)* } { $($module:tt)* }) => {
        ::sim_regs_macro::__model! { { $($args)* } { $($module)* } {
            CNT @ 0x0 reset 0x0 { V @ 0:32 ro; }
            CTL @ 0x4 reset 0x0 { HOP @ 0 rw; }
            INL @ 0x8 reset 0x0 { V @ 0:32 ro; }
        } }
    };
}

/// A mux over the rises of `a` (arm 0) and a grid clock (an edge every 10 ns, arm 1), whose arm a reaction to a rise
/// of `a` moves, and a counter on the mux, both as a method of its own and inline in the counter's form.
#[sim_regs_macro::model(regs = mixhop_regs)]
pub mod mixhop {
    use sim_periph::time::LevelChange;
    use sim_periph::{Anchored, Clock, Counter, Level, Sampled, State};

    /// The mux's description.
    pub struct Mixhop {}

    struct Model {
        pub a: Sampled<Level>,
        arm: State<u8>,
    }

    impl Model {
        #[continuous]
        fn rises(&self) -> Clock {
            Clock::counting(&self.a, |change| change.is_rising())
        }

        #[continuous]
        fn grid(&self) -> Clock {
            Clock::root().divide(10_000)
        }

        #[continuous]
        fn mux(&self) -> Clock {
            let selected = match *self.arm {
                0 => self.rises(),
                _ => self.grid(),
            };
            selected.into()
        }

        #[continuous]
        fn edges(&self) -> Counter {
            Counter::on(self.mux())
        }

        #[continuous]
        fn inline_edges(&self) -> Counter {
            Counter::on(match *self.arm {
                0 => self.rises(),
                _ => self.grid(),
            })
        }

        #[on(a, when = change.is_rising())]
        fn a_rose(&mut self) {
            if *self.ctl.hop {
                *self.arm = 1;
            }
        }

        #[read(CNT.V)]
        fn cnt(&self) -> Anchored<Counter> {
            self.edges()
        }

        #[read(INL.V)]
        fn inl(&self) -> Anchored<Counter> {
            self.inline_edges()
        }
    }
}

#[test]
fn a_mixed_mux_that_a_reaction_moves_to_the_grid_counts_the_rise_of_its_old_arm_once() {
    let part = mixhop::Mixhop::default();
    let a = part.a();
    let mut h = Harness::of(part).expect("the harness builds");
    pulses(&mut h, &a, 2);
    assert_eq!(h.access(Request::write(0x4, 1)), Reply::ok(0));
    // The rise delivered at 25 ns + 1 ps moves the mux to the grid in its own operation.
    h.advance(HALF_PERIOD);
    h.drive(&a, Level::High);
    h.advance_to(sim_periph::Instant::from_ps(29_999));
    for counter in [CNT, INL] {
        assert_eq!(
            h.access(Request::read(counter)),
            Reply::ok(3),
            "2 rises and the rise that moved the mux, once ({counter:#x})"
        );
    }
    h.advance_to(sim_periph::Instant::from_ps(40_001));
    for counter in [CNT, INL] {
        assert_eq!(
            h.access(Request::read(counter)),
            Reply::ok(5),
            "then the grid's edges at 30 and 40 ns ({counter:#x})"
        );
    }
}

/// The registers of `Shut`: `CNT.V` (the rises of `a` through a gate), `CTL.SHUT` (1: a rise of `a` closes the
/// gate in the rise's own operation).
macro_rules! shut_regs {
    (@model { $($args:tt)* } { $($module:tt)* }) => {
        ::sim_regs_macro::__model! { { $($args)* } { $($module)* } {
            CNT @ 0x0 reset 0x0 { V @ 0:32 ro; }
            CTL @ 0x4 reset 0x0 { SHUT @ 0 rw; }
        } }
    };
}

/// A counter of the rises of `a` through a gate inline in its form, which a reaction to a rise of `a` closes.
#[sim_regs_macro::model(regs = shut_regs)]
pub mod shut {
    use sim_periph::time::{ClockEnable, LevelChange};
    use sim_periph::{Anchored, Clock, Counter, Level, Sampled, State};

    /// The gate's description.
    pub struct Shut {}

    struct Model {
        pub a: Sampled<Level>,
        closed: State<bool>,
    }

    impl Model {
        #[continuous]
        fn edges(&self) -> Counter {
            Counter::on(
                Clock::counting(&self.a, |change| change.is_rising())
                    .gate(ClockEnable::from(!*self.closed)),
            )
        }

        #[on(a, when = change.is_rising())]
        fn a_rose(&mut self) {
            if *self.ctl.shut {
                *self.closed = true;
            }
        }

        #[read(CNT.V)]
        fn cnt(&self) -> Anchored<Counter> {
            self.edges()
        }
    }
}

#[test]
fn an_inline_gate_that_a_reaction_closes_in_the_operation_of_a_rise_counts_that_rise_once() {
    let part = shut::Shut::default();
    let a = part.a();
    let mut h = Harness::of(part).expect("the harness builds");
    pulses(&mut h, &a, 2);
    assert_eq!(h.access(Request::write(0x4, 1)), Reply::ok(0));
    pulses(&mut h, &a, 1);
    h.advance(HALF_PERIOD);
    assert_eq!(
        h.access(Request::read(CNT)),
        Reply::ok(3),
        "the rise that closed the gate counts through the open gate, once"
    );
    pulses(&mut h, &a, 2);
    h.advance(HALF_PERIOD);
    assert_eq!(
        h.access(Request::read(CNT)),
        Reply::ok(3),
        "then the closed gate holds the count"
    );
}

/// The registers of `Early`: `CNT.V` (the edges of the mux).
macro_rules! early_regs {
    (@model { $($args:tt)* } { $($module:tt)* }) => {
        ::sim_regs_macro::__model! { { $($args)* } { $($module)* } {
            CNT @ 0x0 reset 0x0 { V @ 0:32 ro; }
        } }
    };
}

/// A mux over the rises of `a` (arm 0) and of `b` (arm 1), which a trigger on a timeline moves at 25 ns + 1 ps, the
/// instant a rise of `a` driven at 25 ns arrives, and a counter on the mux.
#[sim_regs_macro::model(regs = early_regs)]
pub mod early {
    use sim_periph::time::{Change, LevelChange};
    use sim_periph::{Anchored, Clock, Counter, Level, Sampled, State};

    /// The mux's description.
    pub struct Early {}

    struct Model {
        pub a: Sampled<Level>,
        pub b: Sampled<Level>,
        arm: State<u8>,
    }

    impl Model {
        #[continuous]
        fn ca(&self) -> Clock {
            Clock::counting(&self.a, |change| change.is_rising())
        }

        #[continuous]
        fn cb(&self) -> Clock {
            Clock::counting(&self.b, |change| change.is_rising())
        }

        /// One step at 25 ns + 1 ps.
        #[continuous]
        fn tick(&self) -> Counter {
            Counter::on(Clock::root().divide(25_001))
        }

        #[continuous]
        fn edges(&self) -> Counter {
            Counter::on(match *self.arm {
                0 => self.ca(),
                _ => self.cb(),
            })
        }

        #[on(self.tick().reaches(1))]
        fn switch(&mut self, change: &Change<bool>) {
            if change.to() {
                *self.arm = 1;
            }
        }

        #[read(CNT.V)]
        fn cnt(&self) -> Anchored<Counter> {
            self.edges()
        }
    }
}

#[test]
fn a_mux_that_a_trigger_moves_in_the_instant_of_its_old_arms_step_counts_that_step_once() {
    let part = early::Early::default();
    let (a, b) = (part.a(), part.b());
    let mut h = Harness::of(part).expect("the harness builds");
    pulses(&mut h, &a, 2);
    // At 25 ns `a` rises, delivered at 25 ns + 1 ps, the instant the trigger moves the mux to `b`.
    pulses(&mut h, &a, 1);
    h.advance(HALF_PERIOD);
    assert_eq!(
        h.access(Request::read(CNT)),
        Reply::ok(3),
        "the rise at the switch counts through the old arm, once"
    );
    pulses(&mut h, &b, 1);
    pulses(&mut h, &a, 1);
    h.advance(HALF_PERIOD);
    assert_eq!(
        h.access(Request::read(CNT)),
        Reply::ok(4),
        "then `b`'s rise counts and `a`'s doesn't"
    );
}
