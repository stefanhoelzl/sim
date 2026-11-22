//! The clock path of a wire: one producer, two receivers.
//!
//! ports.md "Clock ports": a producer's `#[continuous] pub fn clk(&self) -> Clock` is an
//! anchored clock, which the machine hands to two receivers' clock inputs (fan-out, `OutputHandle::to` twice): at
//! the commit of clocks of the producer's instant a changed clock is handed over, every receiver gets it (its reaction
//! runs) and the counters on it continue. Both receivers count exactly the same edges.
//!
//! A receiver's clock input reacts, so it is a `Sampled<Clock>` (ports.md "Clock ports"): it takes a change 1 ps
//! after it (instants.md, `k = 1`), and the edges it counts stay on the producer's grid. In the steady-state loop
//! the producer's own clock changes (their commits and hand-overs) and the trigger firings allocate nothing.

use sim_machine::Harness;
use sim_periph::access::Request;
use sim_periph::model::Reply;
use sim_periph::{Instant, SimDuration};

use alternator::Alternator;
use receiver::Receiver;
use source::Source;

/// The register of `Source`: `DIV`, the divider of its 64 MHz source (0: off).
macro_rules! source_regs {
    (@model { $($args:tt)* } { $($module:tt)* }) => {
        ::sim_regs_macro::__model! { { $($args)* } { $($module)* } {
            DIV @ 0x0 reset 0x0 { V @ 0:32 rw; }
        } }
    };
}

/// A clock producer: the 64 MHz source divided by `DIV`, gated off while it is 0.
#[sim_regs_macro::model(regs = source_regs)]
pub mod source {
    use sim_periph::Clock;
    use sim_periph::time::ClockEnable;

    /// The producer's description.
    pub struct Source {}

    struct Model {}

    impl Model {
        /// The 64 MHz source divided by `DIV`, gated off while it is 0.
        #[continuous]
        pub fn clk(&self) -> Clock {
            Clock::root()
                .divide(15_625)
                .gate(ClockEnable::from(*self.div.v != 0))
                .divide((*self.div.v).max(1))
        }
    }
}

/// A clock producer that changes its own clock: the 64 MHz source divided by 8, by 16 from 10 us on, and so on in
/// turn every 10 us, by a trigger of its own (no host call).
#[sim_regs_macro::model]
pub mod alternator {
    use sim_periph::time::{Step, Timeline};
    use sim_periph::{Clock, Instant, State};

    /// The producer's description.
    pub struct Alternator {}

    struct Model {
        /// The changes of its divider so far.
        flips: State<u64>,
    }

    impl Model {
        /// The 64 MHz source divided by 8 after an even number of flips, by 16 after an odd one.
        #[continuous]
        pub fn clk(&self) -> Clock {
            let divider = if self.flips.is_multiple_of(2) { 8 } else { 16 };
            Clock::root().divide(15_625).divide(divider)
        }

        /// True from the instant of the next flip on.
        fn next_flip(&self) -> impl Timeline<Value = bool> {
            Step::now(false).then_at(Instant::from_ps((*self.flips + 1) * 10_000_000), true)
        }

        #[on(self.next_flip())]
        fn flip(&mut self) {
            *self.flips += 1;
        }
    }
}

/// The registers of `Receiver`: `TICKS` (the wraps of its counter), `CHANGES` (the clock changes its reaction
/// saw), `EDGES` (the kernel edges since the build), `LAST` (the instant of the last wrap, in ns).
macro_rules! receiver_regs {
    (@model { $($args:tt)* } { $($module:tt)* }) => {
        ::sim_regs_macro::__model! { { $($args)* } { $($module)* } {
            TICKS @ 0x0 reset 0x0 { N @ 0:32 ro; }
            CHANGES @ 0x4 reset 0x0 { N @ 0:32 ro; }
            EDGES @ 0x8 reset 0x0 { N @ 0:32 ro; }
            LAST @ 0xC reset 0x0 { NS @ 0:32 ro; }
        } }
    };
}

/// A receiver: `tick` fires at every wrap of a counter of 8 kernel edges and counts its firings; the reaction counts
/// clock changes.
#[sim_regs_macro::model(regs = receiver_regs)]
pub mod receiver {
    use sim_periph::time::{Anchored, Counter, Stamp};
    use sim_periph::{Clock, Sampled, State};

    /// The receiver's description.
    pub struct Receiver {}

    struct Model {
        pub kernel_clock: Sampled<Clock>,
        ticks: State<u32>,
        changes: State<u32>,
        last: Stamp,
    }

    impl Model {
        /// Eight kernel edges per wrap.
        #[continuous]
        fn kernel(&self) -> Counter {
            Counter::on(*self.kernel_clock).wrap(7)
        }

        /// Every kernel edge.
        #[continuous]
        fn edges(&self) -> Counter {
            Counter::on(*self.kernel_clock)
        }

        #[on(kernel_clock)]
        fn kernel_clock_changed(&mut self) {
            *self.changes += 1;
        }

        #[on(self.kernel().wraps())]
        fn tick(&mut self) {
            *self.ticks += 1;
            self.last.record();
        }

        #[read(TICKS.N)]
        fn ticks(&self) -> u32 {
            *self.ticks
        }

        #[read(CHANGES.N)]
        fn changes(&self) -> u32 {
            *self.changes
        }

        #[read(EDGES)]
        fn edge_count(&self) -> Anchored<Counter> {
            self.edges()
        }

        #[read(LAST.NS)]
        fn last(&self) -> u32 {
            let ns = (*self.last).map_or(0, |t| t.as_ps() / 1_000);
            u32::try_from(ns).unwrap_or(u32::MAX)
        }
    }
}

/// Where the tests place the producer and the two receivers.
const SOURCE: u32 = 0x0;
const RECEIVERS: [u32; 2] = [0x1000, 0x2000];

const TICKS: u32 = 0x0;
const CHANGES: u32 = 0x4;
const EDGES: u32 = 0x8;
const LAST: u32 = 0xC;

fn us(n: u64) -> Instant {
    Instant::from_ps(n * 1_000_000)
}

/// A producer wired to two receivers.
fn net() -> Harness {
    let (source, receivers) = (
        Source::default(),
        [Receiver::default(), Receiver::default()],
    );
    for r in &receivers {
        source.clk().to(r.kernel_clock());
    }
    let [a, b] = receivers;
    Harness::default()
        .at(SOURCE, source)
        .at(RECEIVERS[0], a)
        .at(RECEIVERS[1], b)
        .build()
        .expect("the harness builds")
}

/// A bus write of the divider at `t`.
fn write(h: &mut Harness, t: Instant, divider: u32) {
    h.advance_to(t);
    assert_eq!(h.access(Request::write(SOURCE, divider)), Reply::ok(0));
}

/// The register at `offset` of each receiver.
fn each(h: &mut Harness, offset: u32) -> [Reply<u32, sim_periph::BusError>; 2] {
    RECEIVERS.map(|base| h.access(Request::read(base + offset)))
}

#[test]
fn receivers_of_a_net_count_the_same_edges() {
    let mut h = net();
    write(&mut h, us(0), 64); // 1 MHz: a tick every 8 us
    h.advance_to(us(20));
    assert_eq!(each(&mut h, TICKS), [Reply::ok(2); 2]);
    write(&mut h, us(20), 8); // 8 MHz from edge 20: 4 edges of 125 ns left to the wrap at edge 24
    h.advance_to(Instant::from_ps(20_500_000));
    assert_eq!(each(&mut h, TICKS), [Reply::ok(3); 2]);
    assert_eq!(each(&mut h, LAST), [Reply::ok(20_500); 2], "at 20.5 us");
    let now = h.now();
    write(&mut h, now, 8);
    h.advance_to(us(22)); // ticks at 20.5 us and 21.5 us
    assert_eq!(each(&mut h, TICKS), [Reply::ok(4); 2]);
    write(&mut h, us(22), 0);
    h.advance_to(us(1_000));
    assert_eq!(each(&mut h, TICKS), [Reply::ok(4); 2], "off");
    assert_eq!(each(&mut h, CHANGES), [Reply::ok(3); 2]);
    assert_eq!(
        each(&mut h, EDGES),
        [Reply::ok(36); 2],
        "one clock: 20 edges at 1 MHz, 16 at 8 MHz"
    );
    assert_eq!(h.access(Request::read(SOURCE)), Reply::ok(0));
}

/// Each step of 10 us holds a change of the producer's clock: its trigger, the commit of the clock and its hand-over
/// to both receivers, their sampling of it, the continuation of their counters, and their trigger firings allocate
/// nothing.
#[test]
fn the_steady_state_loop_does_not_allocate() {
    let source = Alternator::default();
    let receivers = [Receiver::default(), Receiver::default()];
    for r in &receivers {
        source.clk().to(r.kernel_clock());
    }
    let [a, b] = receivers;
    let mut h = Harness::default()
        .join(source)
        .at(RECEIVERS[0], a)
        .at(RECEIVERS[1], b)
        .build()
        .expect("the harness builds");
    let step = SimDuration::from_ps(10_000_000);
    for _ in 0..4 {
        h.advance(step);
    }
    for i in 4..1_004 {
        let ran = allocation_counter::measure(|| h.advance(step));
        assert_eq!(
            ran.count_total,
            0,
            "step {i}, up to the flip at {} us",
            (i + 1) * 10
        );
    }
    assert_eq!(
        each(&mut h, CHANGES),
        [Reply::ok(1_003); 2],
        "a reaction to each flip, 1 ps after it: all but the one at the end, 10 040 us"
    );
    let [a, b] = each(&mut h, TICKS);
    assert_eq!(
        a,
        Reply::ok(7_530),
        "1 004 steps of 10 us, half at 8 MHz (80 edges) and half at 4 MHz (40): 60 240 edges, a wrap per 8"
    );
    assert_eq!(a, b);
}
