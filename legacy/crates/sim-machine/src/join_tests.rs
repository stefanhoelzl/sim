//! The joins of the start (instants.md "The start", `system/join.rs`), with no reset-time rounds. Every value wire
//! joins on demand by read set (a source's wires into the inputs it reads join first); an input on a loop through a
//! sampled input reads its default during its own join (instants.md "The start"); no reaction runs for an initial
//! value.

use sim_cortex_m::{CorePort, CortexM, CortexMSpec};
use sim_periph::time::{Step, Timeline};
use sim_periph::{Freq, Instant, Level, SimDuration};
use sim_periph_generic::FixedClock;

use crate::{BusMatrix, Composite, Machine, Memory, MemoryBlock};

use gate::Gate;
use half::Half;
use kclk::Kclk;
use node::{Kind, Node};
use rate::Rate;

/// A Cortex-M33 at 1 MHz with 4 KiB of empty flash and `parts`, on a matrix that attaches both of the core's ports.
#[derive(Composite)]
struct Chip<P: 'static> {
    hclk: FixedClock,
    cpu: CortexM,
    matrix: BusMatrix,
    flash: MemoryBlock,
    parts: P,
}

fn chip<P: 'static>(parts: P) -> Chip<P> {
    let hclk = FixedClock::builder()
        .freq(Freq::hz(1_000_000).unwrap())
        .build();
    let cpu = CortexM::builder().spec(CortexMSpec::CORTEX_M33).build();
    let matrix = BusMatrix::new();
    matrix.input(cpu.port(CorePort::CAhb));
    matrix.input(cpu.port(CorePort::SAhb));
    let flash = MemoryBlock::new(Memory::flash(0x1000));
    hclk.clock().to(cpu.processor_clock());
    matrix.output(0x0800_0000..0x0800_1000).to(&flash);
    Chip {
        hclk,
        cpu,
        matrix,
        flash,
        parts,
    }
}

fn ns(n: u64) -> Instant {
    Instant::from_ps(n * 1_000)
}

/// False, then true from `at` on.
fn timer(at: Instant) -> impl Timeline<Value = bool> {
    Step::now(false).then_at(at, true)
}

/// A node whose output is high, its input, or its inverse; it logs its reactions to `inp`.
#[sim_regs_macro::model]
pub mod node {
    use sim_periph::time::Stamp;
    use sim_periph::{Level, Sampled, State};

    /// What a [`Node`]'s output gives.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub(crate) enum Kind {
        /// High, reading nothing.
        High,
        /// Its input.
        Follow,
        /// The inverse of its input.
        Invert,
        /// Low, then high from 500 ps on.
        Rise,
    }

    /// The node's description.
    pub struct Node {
        kind: Kind,
    }

    struct Model {
        pub inp: Sampled<Level>,
        seen: State<Vec<(u64, Level)>>,
        /// The instant of the last reaction.
        at: Stamp,
        risen: State<bool>,
    }

    impl Model {
        #[on(inp)]
        fn sampled(&mut self) {
            self.at.record();
            self.seen
                .push((self.at.expect("recorded").as_ps(), *self.inp));
        }

        #[on(super::timer(sim_periph::Instant::from_ps(500)))]
        fn rise(&mut self) {
            *self.risen = true;
        }

        /// The output.
        #[must_use]
        #[expect(
            unreachable_pub,
            reason = "a value output is a `pub` method of `Model` (ports.md), here of a model private to its test"
        )]
        pub fn out(&self) -> Level {
            match *self.kind {
                Kind::High => Level::High,
                Kind::Follow => *self.inp,
                Kind::Invert => Level::from(!self.inp.is_high()),
                Kind::Rise => Level::from(*self.risen),
            }
        }
    }

    impl Model {
        /// The reactions to `inp`, with the instant (ps).
        pub(crate) fn seen(&self) -> Vec<(u64, Level)> {
            self.seen.to_vec()
        }

        /// The value `inp` holds.
        pub(crate) fn level_in(&self) -> Level {
            *self.inp
        }
    }

    impl Node {
        /// A node of `kind`.
        pub(crate) fn of(kind: Kind) -> Self {
            Self::builder().kind(kind).build()
        }
    }
}

/// A receiver whose input is sampled on its kernel clock; its output follows the input.
#[sim_regs_macro::model]
pub mod kclk {
    use sim_periph::time::Stamp;
    use sim_periph::{Clock, Level, Polled, Sampled, State};

    /// The receiver's description.
    pub struct Kclk {}

    struct Model {
        pub kernel_clock: Polled<Clock>,
        #[sampled(clock = *self.kernel_clock)]
        pub inp: Sampled<Level>,
        seen: State<Vec<(u64, Level)>>,
        /// The instant of the last reaction.
        at: Stamp,
    }

    impl Model {
        #[on(inp)]
        fn sampled(&mut self) {
            self.at.record();
            self.seen
                .push((self.at.expect("recorded").as_ps(), *self.inp));
        }

        /// The input.
        #[must_use]
        #[expect(
            unreachable_pub,
            reason = "a value output is a `pub` method of `Model` (ports.md), here of a model private to its test"
        )]
        pub fn out(&self) -> Level {
            *self.inp
        }
    }

    impl Model {
        /// The reactions to `inp`, with the instant (ps).
        pub(crate) fn seen(&self) -> Vec<(u64, Level)> {
            self.seen.to_vec()
        }

        /// The value `inp` holds.
        pub(crate) fn level_in(&self) -> Level {
            *self.inp
        }
    }
}

/// Half its input clock.
#[sim_regs_macro::model]
pub mod half {
    use sim_periph::{Clock, Polled};

    /// The prescaler's description.
    pub struct Half {}

    struct Model {
        pub clk: Polled<Clock>,
    }

    impl Model {
        /// Half the input clock.
        #[continuous]
        pub fn out(&self) -> Clock {
            Clock::from(*self.clk).divide(2)
        }
    }
}

/// Its input clock, gated off until 1 ns.
#[sim_regs_macro::model]
pub mod gate {
    use sim_periph::time::ClockEnable;
    use sim_periph::{Clock, Polled, State};

    /// The gate's description.
    pub struct Gate {}

    struct Model {
        pub clk: Polled<Clock>,
        on: State<bool>,
    }

    impl Model {
        #[on(super::timer(super::ns(1)))]
        fn open(&mut self) {
            *self.on = true;
        }

        /// The gated clock.
        #[continuous]
        pub fn out(&self) -> Clock {
            Clock::from(*self.clk).gate(ClockEnable::from(*self.on))
        }
    }
}

/// High while its clock runs: a value the start's commit of clocks changes.
#[sim_regs_macro::model]
pub mod rate {
    use sim_periph::{Clock, Level, Polled};

    /// The rate's description.
    pub struct Rate {}

    struct Model {
        pub clk: Polled<Clock>,
    }

    impl Model {
        /// High while the clock runs.
        #[must_use]
        #[expect(
            unreachable_pub,
            reason = "a value output is a `pub` method of `Model` (ports.md), here of a model private to its test"
        )]
        pub fn out(&self) -> Level {
            Level::from(self.clk.freq().is_some())
        }
    }
}

/// The self-wired inverter (instants.md "The start"): its input joins its output evaluated with the input at its
/// default (low), so the input is high and the output low after the build; the first sampling is the join's (no
/// reaction), and each later one flips the input with a reaction.
#[test]
fn a_self_wired_inverter_builds_with_its_input_high_and_reacts_from_the_second_sampling_on() {
    let inverter = Node::of(Kind::Invert);
    inverter.out().to(inverter.inp());
    let mut m = Machine::build(&chip(inverter)).unwrap();
    let h = m.find::<Node>("parts").unwrap();
    assert_eq!(m.model(h).level_in(), Level::High);
    assert_eq!(m.model(h).out(), Level::Low);
    m.run_for(SimDuration::from_ps(1)).unwrap();
    assert_eq!(
        m.model(h).level_in(),
        Level::Low,
        "the join's sampling at 1 ps"
    );
    assert_eq!(m.model(h).seen(), [], "no reaction at the join's sampling");
    m.run_for(SimDuration::from_ps(3)).unwrap();
    assert_eq!(
        m.model(h).seen(),
        [(2, Level::High), (3, Level::Low), (4, Level::High)],
        "one flip per sampling after it"
    );
}

/// Two parts.
#[derive(Composite)]
struct Pair {
    a: Node,
    b: Node,
}

/// A two-slot cycle with no read loop (the high node reads nothing): each input joins its source's exact value,
/// in either slot order, and nothing reacts.
#[test]
fn a_two_slot_cycle_without_a_read_loop_joins_exact_values_in_either_order() {
    for (a, b) in [(Kind::High, Kind::Follow), (Kind::Follow, Kind::High)] {
        let pair = Pair {
            a: Node::of(a),
            b: Node::of(b),
        };
        pair.a.out().to(pair.b.inp());
        pair.b.out().to(pair.a.inp());
        let mut m = Machine::build(&chip(pair)).unwrap();
        let (ha, hb) = (
            m.find::<Node>("parts.a").unwrap(),
            m.find::<Node>("parts.b").unwrap(),
        );
        let levels = |m: &Machine| (m.model(ha).level_in(), m.model(hb).level_in());
        assert_eq!(
            levels(&m),
            (Level::High, Level::High),
            "{a:?} {b:?} at the build"
        );
        m.run_for(SimDuration::from_ps(10)).unwrap();
        assert_eq!(levels(&m), (Level::High, Level::High), "{a:?} {b:?}");
        assert_eq!(m.model(ha).seen(), []);
        assert_eq!(m.model(hb).seen(), []);
    }
}

/// A two-slot inverter ring: the first wire in (source slot, port) order, a -> b, joins last; inside its join, b's
/// output is evaluated with b's input at its default (low), so a's input is high and b's low, a stable state.
#[test]
fn a_two_slot_inverter_ring_reads_the_default_at_the_first_wires_input() {
    let pair = Pair {
        a: Node::of(Kind::Invert),
        b: Node::of(Kind::Invert),
    };
    pair.a.out().to(pair.b.inp());
    pair.b.out().to(pair.a.inp());
    let mut m = Machine::build(&chip(pair)).unwrap();
    let (ha, hb) = (
        m.find::<Node>("parts.a").unwrap(),
        m.find::<Node>("parts.b").unwrap(),
    );
    let levels = |m: &Machine| (m.model(ha).level_in(), m.model(hb).level_in());
    assert_eq!(levels(&m), (Level::High, Level::Low));
    m.run_for(SimDuration::from_ps(10)).unwrap();
    assert_eq!(levels(&m), (Level::High, Level::Low));
    assert_eq!(m.model(ha).seen(), []);
    assert_eq!(m.model(hb).seen(), []);
}

/// A chain src -> x -> y -> z whose slots come in reverse order (z first).
#[derive(Composite)]
struct Reversed {
    z: Node,
    y: Node,
    x: Node,
    src: Node,
}

/// A three-hop chain of sampled inputs wired in reverse slot order: every input holds its source's value at the
/// build, and nothing reacts.
#[test]
fn a_reversed_three_hop_sampled_chain_joins_every_input_at_the_build() {
    let c = Reversed {
        z: Node::of(Kind::Follow),
        y: Node::of(Kind::Follow),
        x: Node::of(Kind::Follow),
        src: Node::of(Kind::High),
    };
    c.y.out().to(c.z.inp());
    c.x.out().to(c.y.inp());
    c.src.out().to(c.x.inp());
    let mut m = Machine::build(&chip(c)).unwrap();
    let hs = ["x", "y", "z"].map(|n| m.find::<Node>(&format!("parts.{n}")).unwrap());
    let levels = |m: &Machine| hs.map(|h| m.model(h).level_in());
    assert_eq!(levels(&m), [Level::High; 3], "at the build");
    m.run_for(SimDuration::from_ps(10)).unwrap();
    assert_eq!(levels(&m), [Level::High; 3]);
    for h in hs {
        assert_eq!(m.model(h).seen(), []);
    }
}

/// The chain on a model-derived kernel clock (hclk -> half), its source high only once its clock runs: the
/// start's commit of clocks changes it.
#[derive(Composite)]
struct Clocked {
    z: Kclk,
    y: Kclk,
    x: Kclk,
    rate: Rate,
    half: Half,
}

/// A three-hop chain sampled on a clock the start's commit of clocks starts, wired in reverse slot order, with a
/// source whose value that commit changes: no reaction, and every input holds the source's value once sampled.
#[test]
fn a_reversed_chain_on_a_derived_kernel_clock_takes_the_clock_commits_value_without_a_reaction() {
    let c = chip(Clocked {
        z: Kclk::default(),
        y: Kclk::default(),
        x: Kclk::default(),
        rate: Rate::default(),
        half: Half::default(),
    });
    c.hclk.clock().to(c.parts.half.clk());
    for k in [&c.parts.x, &c.parts.y, &c.parts.z] {
        c.parts.half.out().to(k.kernel_clock());
    }
    c.parts.half.out().to(c.parts.rate.clk());
    c.parts.y.out().to(c.parts.z.inp());
    c.parts.x.out().to(c.parts.y.inp());
    c.parts.rate.out().to(c.parts.x.inp());
    let mut m = Machine::build(&c).unwrap();
    let hs = ["x", "y", "z"].map(|n| m.find::<Kclk>(&format!("parts.{n}")).unwrap());
    let levels = |m: &Machine| hs.map(|h| m.model(h).level_in());
    let at_build = levels(&m);
    assert_eq!(
        at_build,
        [Level::High; 3],
        "the clocks committed before the joins"
    );
    m.run_for(SimDuration::from_ps(10_000_000)).unwrap();
    assert_eq!(levels(&m), [Level::High; 3], "built with {at_build:?}");
    let seen = hs.map(|h| m.model(h).seen());
    assert_eq!(seen, [vec![], vec![], vec![]], "built with {at_build:?}");
}

/// A gated clock and a receiver sampled on it.
#[derive(Composite)]
struct Gated {
    src: Node,
    gate: Gate,
    k: Kclk,
}

/// An input joined while its sampling clock is stopped takes the join's sampling at the clock's first edge after
/// its start, with no reaction, not a change.
#[test]
fn an_input_joined_on_a_stopped_clock_takes_the_joins_sampling_without_a_reaction() {
    let c = chip(Gated {
        src: Node::of(Kind::High),
        gate: Gate::default(),
        k: Kclk::default(),
    });
    c.hclk.clock().to(c.parts.gate.clk());
    c.parts.gate.out().to(c.parts.k.kernel_clock());
    c.parts.src.out().to(c.parts.k.inp());
    let mut m = Machine::build(&c).unwrap();
    let h = m.find::<Kclk>("parts.k").unwrap();
    assert_eq!(m.model(h).level_in(), Level::High, "joined at the build");
    m.run_for(SimDuration::from_ps(5_000_000)).unwrap();
    assert_eq!(m.model(h).level_in(), Level::High);
    assert_eq!(
        m.model(h).seen(),
        [],
        "the join's sampling at the clock's start"
    );
}

/// As above, with a source that rises at 500 ps, while the sampling clock is still stopped: the input joined low,
/// and the clock's first edge after its start (1 ns) delivers the high level. The join's sampling holds (no
/// reaction), not the rule of a restarted clock (a level that differs at the restart reacts), since the clock never
/// ran (instants.md "The start").
#[test]
fn an_input_joined_on_a_stopped_clock_whose_source_changes_before_the_start() {
    let c = chip(Gated {
        src: Node::of(Kind::Rise),
        gate: Gate::default(),
        k: Kclk::default(),
    });
    c.hclk.clock().to(c.parts.gate.clk());
    c.parts.gate.out().to(c.parts.k.kernel_clock());
    c.parts.src.out().to(c.parts.k.inp());
    let mut m = Machine::build(&c).unwrap();
    let h = m.find::<Kclk>("parts.k").unwrap();
    assert_eq!(m.model(h).level_in(), Level::Low, "joined at the build");
    m.run_for(SimDuration::from_ps(5_000_000)).unwrap();
    assert_eq!(m.model(h).level_in(), Level::High);
    assert_eq!(
        m.model(h).seen(),
        [],
        "the join's sampling takes the change"
    );
}

// ---------------------------------------------------------------- clocks from values, pins

/// Its input clock, gated by its sampled input `en`; it logs its reactions to `en`.
#[sim_regs_macro::model]
pub mod gate2 {
    use sim_periph::time::ClockEnable;
    use sim_periph::time::Stamp;
    use sim_periph::{Clock, Level, Polled, Sampled, State};

    /// The gate's description.
    pub struct Gate2 {}

    struct Model {
        pub clk: Polled<Clock>,
        pub en: Sampled<Level>,
        seen: State<Vec<(u64, Level)>>,
        /// The instant of the last reaction.
        at: Stamp,
    }

    impl Model {
        #[on(en)]
        fn sampled(&mut self) {
            self.at.record();
            self.seen
                .push((self.at.expect("recorded").as_ps(), *self.en));
        }

        /// The gated clock.
        #[continuous]
        pub fn out(&self) -> Clock {
            Clock::from(*self.clk).gate(ClockEnable::from(self.en.is_high()))
        }
    }

    impl Model {
        /// The reactions to `en`, with the instant (ps).
        pub(crate) fn seen(&self) -> Vec<(u64, Level)> {
            self.seen.to_vec()
        }

        /// The value `en` holds.
        pub(crate) fn en_level(&self) -> Level {
            *self.en
        }
    }
}

/// High while its clock stands.
#[sim_regs_macro::model]
pub mod stall {
    use sim_periph::{Clock, Level, Polled};

    /// The stall's description.
    pub struct Stall {}

    struct Model {
        pub clk: Polled<Clock>,
    }

    impl Model {
        /// High while the clock stands.
        #[must_use]
        #[expect(
            unreachable_pub,
            reason = "a value output is a `pub` method of `Model` (ports.md), here of a model private to its test"
        )]
        pub fn out(&self) -> Level {
            Level::from(self.clk.freq().is_none())
        }
    }
}

/// A pin pair with a fixed drive whose level (polled, or sampled) is a value output.
#[sim_regs_macro::model]
pub mod pinned {
    use sim_iface::Drive;
    use sim_periph::{Level, Pin, Polled};

    /// The part's description.
    pub struct Pinned {
        drive: Drive,
    }

    struct Model {
        pub level: Pin<Polled<Level>>,
    }

    impl Model {
        /// Its drive.
        #[must_use]
        #[expect(
            unreachable_pub,
            reason = "a pin's drive is a `pub` method of `Model` (ports.md), here of a model private to its test"
        )]
        pub fn level(&self) -> Drive {
            *self.drive
        }

        /// The pin's level.
        #[must_use]
        #[expect(
            unreachable_pub,
            reason = "a value output is a `pub` method of `Model` (ports.md), here of a model private to its test"
        )]
        pub fn out(&self) -> Level {
            Level::from(self.level.is_high())
        }
    }

    impl Pinned {
        /// A part driving `drive`.
        pub(crate) fn of(drive: Drive) -> Self {
            Self::builder().drive(drive).build()
        }
    }
}

/// A pin pair with a sampled input half that drives the inverse of its level, and logs its reactions.
#[sim_regs_macro::model]
pub mod sring {
    use sim_iface::Drive;
    use sim_periph::time::Stamp;
    use sim_periph::{Level, Pin, Sampled, State};

    /// The ring's description.
    pub struct Sring {}

    struct Model {
        pub level: Pin<Sampled<Level>>,
        seen: State<Vec<(u64, Level)>>,
        /// The instant of the last reaction.
        at: Stamp,
    }

    impl Model {
        /// The inverse of its level.
        #[must_use]
        #[expect(
            unreachable_pub,
            reason = "a pin's drive is a `pub` method of `Model` (ports.md), here of a model private to its test"
        )]
        pub fn level(&self) -> Drive {
            Drive::from(!self.level.is_high())
        }

        #[on(level)]
        fn sampled(&mut self) {
            self.at.record();
            self.seen
                .push((self.at.expect("recorded").as_ps(), *self.level));
        }
    }

    impl Model {
        /// The reactions to `level`, with the instant (ps).
        pub(crate) fn seen(&self) -> Vec<(u64, Level)> {
            self.seen.to_vec()
        }

        /// The value `level` holds.
        pub(crate) fn level_in(&self) -> Level {
            *self.level
        }
    }
}

use gate2::Gate2;
use pinned::Pinned;
use sring::Sring;
use stall::Stall;

/// Two gated clocks: the first gated by a value, the second by a value derived from the first, and a receiver
/// sampled on the second, its input derived from it; slots in reverse order.
#[derive(Composite)]
struct TwoClocks {
    k: Kclk,
    r2: Rate,
    g2: Gate2,
    r1: Rate,
    g1: Gate2,
    src: Node,
}

/// A clock derived from a value input whose values feed a second clock settles at the build with no reaction: the
/// clock phase joins again only what read a moved clock.
#[test]
fn a_clock_derived_from_a_value_feeding_a_second_clock_settles_without_a_reaction() {
    let c = chip(TwoClocks {
        k: Kclk::default(),
        r2: Rate::default(),
        g2: Gate2::default(),
        r1: Rate::default(),
        g1: Gate2::default(),
        src: Node::of(Kind::High),
    });
    let p = &c.parts;
    c.hclk.clock().to(p.g1.clk());
    c.hclk.clock().to(p.g2.clk());
    p.src.out().to(p.g1.en());
    p.g1.out().to(p.r1.clk());
    p.r1.out().to(p.g2.en());
    p.g2.out().to(p.k.kernel_clock());
    p.g2.out().to(p.r2.clk());
    p.r2.out().to(p.k.inp());
    let mut m = Machine::build(&c).unwrap();
    let [g1, g2] = ["g1", "g2"].map(|n| m.find::<Gate2>(&format!("parts.{n}")).unwrap());
    let k = m.find::<Kclk>("parts.k").unwrap();
    let levels = |m: &Machine| {
        (
            m.model(g1).en_level(),
            m.model(g2).en_level(),
            m.model(k).level_in(),
        )
    };
    assert_eq!(
        levels(&m),
        (Level::High, Level::High, Level::High),
        "at the build"
    );
    m.run_for(SimDuration::from_ps(10_000_000)).unwrap();
    assert_eq!(levels(&m), (Level::High, Level::High, Level::High));
    assert_eq!(
        (m.model(g1).seen(), m.model(g2).seen(), m.model(k).seen()),
        (vec![], vec![], vec![])
    );
}

/// A value chain behind a rate whose clock is gated by a value: src -> g.en, g -> r.clk, r -> f -> k; slots in
/// reverse order.
#[derive(Composite)]
struct Behind {
    k: Node,
    f: Node,
    r: Rate,
    g: Gate2,
    src: Node,
}

/// The ordered pass joins the chain behind the rate while the rate's clock stands (low at every hop); the clock
/// phase joins the rate's wire again once the clock runs, and then the wire whose source reads the input it fed: every
/// hop holds high at the build, with no reaction.
#[test]
fn the_clock_phase_joins_again_the_items_reading_what_a_joined_again_item_feeds() {
    let c = chip(Behind {
        k: Node::of(Kind::Follow),
        f: Node::of(Kind::Follow),
        r: Rate::default(),
        g: Gate2::default(),
        src: Node::of(Kind::High),
    });
    let p = &c.parts;
    c.hclk.clock().to(p.g.clk());
    p.src.out().to(p.g.en());
    p.g.out().to(p.r.clk());
    p.r.out().to(p.f.inp());
    p.f.out().to(p.k.inp());
    let mut m = Machine::build(&c).unwrap();
    let hs = ["f", "k"].map(|n| m.find::<Node>(&format!("parts.{n}")).unwrap());
    let levels = |m: &Machine| hs.map(|h| m.model(h).level_in());
    assert_eq!(levels(&m), [Level::High; 2], "at the build");
    m.run_for(SimDuration::from_ps(10_000_000)).unwrap();
    assert_eq!(levels(&m), [Level::High; 2]);
    for h in hs {
        assert_eq!(m.model(h).seen(), []);
    }
}

/// A part with two inputs and two outputs: `all` reads both inputs, `second` only `b`.
#[sim_regs_macro::model]
pub mod both {
    use sim_periph::{Level, Sampled};

    /// The part's description.
    pub struct Both {}

    struct Model {
        pub a: Sampled<Level>,
        pub b: Sampled<Level>,
    }

    impl Model {
        /// High while both inputs are; it reads both, `a` first, whatever their levels.
        #[must_use]
        #[expect(
            unreachable_pub,
            reason = "a value output is a `pub` method of `Model` (ports.md), here of a model private to its test"
        )]
        pub fn all(&self) -> Level {
            let (a, b) = (*self.a, *self.b);
            Level::from(a.is_high() & b.is_high())
        }

        /// Its input `b`.
        #[must_use]
        #[expect(
            unreachable_pub,
            reason = "a value output is a `pub` method of `Model` (ports.md), here of a model private to its test"
        )]
        pub fn second(&self) -> Level {
            *self.b
        }
    }

    impl Model {
        /// The values `a` and `b` hold.
        pub(crate) fn levels(&self) -> (Level, Level) {
            (*self.a, *self.b)
        }
    }
}

use both::Both;

/// `x.all -> k`, `x.second -> x.a`, `z -> x.b`, in this slot order.
#[derive(Composite)]
struct Fan {
    x: Both,
    z: Node,
    k: Node,
}

/// The join of `x.all`'s wire finds the wires into `x.a` and `x.b` open, in this order; the join of the first joins
/// the second inside it (`x.second` reads `x.b`), which the outer join then leaves as joined: every input holds
/// high at the build, and nothing reacts.
#[test]
fn an_open_item_another_open_item_joined_inside_its_own_join_joins_once() {
    let c = chip(Fan {
        x: Both::default(),
        z: Node::of(Kind::High),
        k: Node::of(Kind::Follow),
    });
    let p = &c.parts;
    p.x.all().to(p.k.inp());
    p.x.second().to(p.x.a());
    p.z.out().to(p.x.b());
    let mut m = Machine::build(&c).unwrap();
    let both = m.find::<Both>("parts.x").unwrap();
    let node = m.find::<Node>("parts.k").unwrap();
    let levels = |m: &Machine| (m.model(both).levels(), m.model(node).level_in());
    assert_eq!(
        levels(&m),
        ((Level::High, Level::High), Level::High),
        "at the build"
    );
    m.run_for(SimDuration::from_ps(10)).unwrap();
    assert_eq!(levels(&m), ((Level::High, Level::High), Level::High));
    assert_eq!(m.model(node).seen(), []);
}

/// A clock gated by a sampled value whose source reads that clock.
#[derive(Composite)]
struct ClockLoop {
    g: Gate2,
    s: Stall,
}

/// The loop through a clock and a sampled value: the value wire's join reads the clock as the start's first commit of
/// clocks left it (stopped, `en` at its default), so `en` joins high; the clock phase does not join it again for the
/// clock it moved itself (the cut of a loop at the start). The first sampling takes the source's value (low) with no
/// reaction, and the loop oscillates from then on.
#[test]
fn a_loop_through_a_clock_and_a_sampled_value_keeps_the_value_computed_with_the_stopped_clock() {
    let c = chip(ClockLoop {
        g: Gate2::default(),
        s: Stall::default(),
    });
    c.hclk.clock().to(c.parts.g.clk());
    c.parts.g.out().to(c.parts.s.clk());
    c.parts.s.out().to(c.parts.g.en());
    let mut m = Machine::build(&c).unwrap();
    let g = m.find::<Gate2>("parts.g").unwrap();
    assert_eq!(m.model(g).en_level(), Level::High, "at the build");
    m.run_for(SimDuration::from_ps(1)).unwrap();
    assert_eq!(m.model(g).en_level(), Level::Low, "the join's sampling");
    assert_eq!(m.model(g).seen(), [], "no reaction at the join's sampling");
    m.run_for(SimDuration::from_ps(3)).unwrap();
    assert_eq!(
        m.model(g).seen(),
        [(2, Level::High), (3, Level::Low), (4, Level::High)],
        "one flip per sampling after it"
    );
}

/// Pin sources: a part reading its pulled lone pin, and one reading a wire another part drives.
#[derive(Composite)]
struct PinSources {
    pulled: Pinned,
    a: Node,
    reader: Pinned,
    driver: Pinned,
    b: Node,
}

/// A value source that reads a pin input reads the settled level at its join: a pulled lone pin and a wire
/// another part drives; no reaction at the first instant.
#[test]
fn a_value_source_reading_a_pin_reads_its_settled_level_at_its_join() {
    use sim_iface::Drive;
    let p = PinSources {
        pulled: Pinned::of(Drive::Weak(Level::High)),
        a: Node::of(Kind::Follow),
        reader: Pinned::of(Drive::Released),
        driver: Pinned::of(Drive::Strong(Level::High)),
        b: Node::of(Kind::Follow),
    };
    let bus = crate::PinNet::new("bus");
    p.reader.level().to(&bus);
    p.driver.level().to(&bus);
    p.pulled.out().to(p.a.inp());
    p.reader.out().to(p.b.inp());
    let mut m = Machine::build(&chip(p)).unwrap();
    let [a, b] = ["a", "b"].map(|n| m.find::<Node>(&format!("parts.{n}")).unwrap());
    let levels = |m: &Machine| (m.model(a).level_in(), m.model(b).level_in());
    assert_eq!(levels(&m), (Level::High, Level::High), "at the build");
    m.run_for(SimDuration::from_ps(10)).unwrap();
    assert_eq!(levels(&m), (Level::High, Level::High));
    assert_eq!((m.model(a).seen(), m.model(b).seen()), (vec![], vec![]));
}

/// A ring through a sampled pin input (a lone pin): as instants.md "The start" says, the drive is evaluated with the
/// level at its default (low), so the level joins high; the join's sampling takes low with no reaction, then it flips
/// at each sampling.
#[test]
fn a_ring_through_a_sampled_pin_builds_with_its_level_high_and_oscillates() {
    let ring = Sring::default();
    let mut m = Machine::build(&chip(ring)).unwrap();
    let h = m.find::<Sring>("parts").unwrap();
    assert_eq!(m.model(h).level_in(), Level::High, "at the build");
    m.run_for(SimDuration::from_ps(1)).unwrap();
    assert_eq!(m.model(h).level_in(), Level::Low, "the join's sampling");
    assert_eq!(m.model(h).seen(), []);
    m.run_for(SimDuration::from_ps(3)).unwrap();
    assert_eq!(
        m.model(h).seen(),
        [(2, Level::High), (3, Level::Low), (4, Level::High)]
    );
}

// ---------------------------------------------------------------- run-time rings of pin drives

/// The phase of a ring part: 0 before 1 ns (open), 1 from 1 ns to 3 ns (closed), 2 from 3 ns on (open).
fn phase(at_1: bool, at_3: bool) -> u8 {
    u8::from(at_1) + u8::from(at_3)
}

/// A pin pair on a wire whose drive is high (open), then the inverse of its polled level (closed, a run-time
/// ring of its drive alone), then low (open again).
#[sim_regs_macro::model]
pub mod flip {
    use sim_iface::Drive;
    use sim_periph::{Level, Pin, Polled, State};

    /// The part's description.
    pub struct Flip {}

    struct Model {
        pub level: Pin<Polled<Level>>,
        at_1: State<bool>,
        at_3: State<bool>,
    }

    impl Model {
        #[on(super::timer(super::ns(1)))]
        fn close(&mut self) {
            *self.at_1 = true;
        }

        #[on(super::timer(super::ns(3)))]
        fn open(&mut self) {
            *self.at_3 = true;
        }

        /// The drive of its phase.
        #[must_use]
        #[expect(
            unreachable_pub,
            reason = "a pin's drive is a `pub` method of `Model` (ports.md), here of a model private to its test"
        )]
        pub fn level(&self) -> Drive {
            match super::phase(*self.at_1, *self.at_3) {
                0 => Drive::Strong(Level::High),
                1 => Drive::from(!self.level.is_high()),
                _ => Drive::Strong(Level::Low),
            }
        }
    }

    impl Model {
        /// The level its pin reads.
        pub(crate) fn level_in(&self) -> Level {
            Level::from(self.level.is_high())
        }
    }
}

/// A pin pair on a wire whose drive is high (open), then the inverse of its polled value input `inp` (closed), then
/// low (open again).
#[sim_regs_macro::model]
pub mod adrv {
    use sim_iface::Drive;
    use sim_periph::{Level, Pin, Polled, State};

    /// The part's description.
    pub struct Adrv {}

    struct Model {
        pub level: Pin<Polled<Level>>,
        pub inp: Polled<Level>,
        at_1: State<bool>,
        at_3: State<bool>,
    }

    impl Model {
        #[on(super::timer(super::ns(1)))]
        fn close(&mut self) {
            *self.at_1 = true;
        }

        #[on(super::timer(super::ns(3)))]
        fn open(&mut self) {
            *self.at_3 = true;
        }

        /// The drive of its phase.
        #[must_use]
        #[expect(
            unreachable_pub,
            reason = "a pin's drive is a `pub` method of `Model` (ports.md), here of a model private to its test"
        )]
        pub fn level(&self) -> Drive {
            match super::phase(*self.at_1, *self.at_3) {
                0 => Drive::Strong(Level::High),
                1 => Drive::from(!self.inp.is_high()),
                _ => Drive::Strong(Level::Low),
            }
        }
    }

    impl Model {
        /// The value `inp` holds.
        pub(crate) fn inp_level(&self) -> Level {
            *self.inp
        }
    }
}

use adrv::Adrv;
use flip::Flip;

/// The warnings of `m`, without their times.
fn warned(m: &mut Machine) -> Vec<sim_periph::Warning> {
    m.take_warnings()
        .kept
        .into_iter()
        .map(|w| w.warning)
        .collect()
}

/// The warning of a cycle cut at an output of model `D`.
fn cut_at<D: sim_periph::model::Description>() -> sim_periph::Warning {
    sim_periph::Warning::DerivationCycle {
        model: std::any::type_name::<D::Model>(),
    }
}

/// A flip on its own wire `ring`.
fn flip_ring() -> Machine {
    let flip = Flip::default();
    flip.level().to(&crate::PinNet::new("ring"));
    Machine::build(&chip(flip)).unwrap()
}

/// A ring of one drive alone, closed at run time (1 ns): the search cuts the drive (its canonical edge, the only
/// cuttable node), warns, and the wire keeps its last level; opened at 3 ns, the drive comes back and is handed
/// once (low).
#[test]
fn a_run_time_ring_of_a_drive_alone_is_cut_at_the_drive_and_put_back_when_it_opens() {
    let mut m = flip_ring();
    let h = m.find::<Flip>("parts").unwrap();
    m.run_for(SimDuration::from_ps(2_000)).unwrap();
    assert_eq!(warned(&mut m), [cut_at::<Flip>()]);
    assert_eq!(
        m.model(h).level_in(),
        Level::High,
        "the wire keeps its level"
    );
    m.run_for(SimDuration::from_ps(2_000)).unwrap();
    assert_eq!(warned(&mut m), []);
    assert_eq!(m.model(h).level_in(), Level::Low, "put back, handed once");
}

/// A restore of a snapshot taken while the drive is cut cuts it again: one warning, the same levels.
#[test]
fn a_restore_while_a_drive_is_cut_cuts_it_again() {
    let mut cut = flip_ring();
    cut.run_for(SimDuration::from_ps(2_000)).unwrap();
    let _ = warned(&mut cut);
    let snapshot = cut.snapshot().expect("a quiet point");
    let mut fresh = flip_ring();
    fresh.restore(&snapshot).expect("the restore");
    assert_eq!(
        warned(&mut fresh),
        [cut_at::<Flip>()],
        "the restore closed the cycle"
    );
    let h = fresh.find::<Flip>("parts").unwrap();
    assert_eq!(fresh.model(h).level_in(), Level::High);
    for m in [&mut cut, &mut fresh] {
        m.run_for(SimDuration::from_ps(2_000)).unwrap();
    }
    assert_eq!(warned(&mut fresh), []);
    let h2 = cut.find::<Flip>("parts").unwrap();
    assert_eq!(
        (cut.model(h2).level_in(), fresh.model(h).level_in()),
        (Level::Low, Level::Low)
    );
}

/// A ring of a drive and a value net, drive first in slot order.
#[derive(Composite)]
struct DriveFirst {
    a: Adrv,
    b: Pinned,
}

/// A ring of a drive and a value net, value first in slot order.
#[derive(Composite)]
struct ValueFirst {
    b: Pinned,
    a: Adrv,
}

/// A run-time ring of a drive and a value net is cut at its first cuttable node in (slot, port) order: the drive
/// where its part comes first, else the value net; the warning names the cut node's model.
#[test]
fn a_run_time_ring_of_a_drive_and_a_value_net_is_cut_at_its_first_node_in_slot_order() {
    use sim_iface::Drive;
    let wire = |a: &Adrv, b: &Pinned| {
        let net = crate::PinNet::new("mix");
        a.level().to(&net);
        b.level().to(&net);
        b.out().to(a.inp());
    };
    let first = DriveFirst {
        a: Adrv::default(),
        b: Pinned::of(Drive::Released),
    };
    wire(&first.a, &first.b);
    let mut m = Machine::build(&chip(first)).unwrap();
    m.run_for(SimDuration::from_ps(2_000)).unwrap();
    assert_eq!(warned(&mut m), [cut_at::<Adrv>()], "the drive is cut");
    let a = m.find::<Adrv>("parts.a").unwrap();
    assert_eq!(m.model(a).inp_level(), Level::High, "the wire keeps high");
    m.run_for(SimDuration::from_ps(2_000)).unwrap();
    assert_eq!(warned(&mut m), []);
    assert_eq!(m.model(a).inp_level(), Level::Low, "put back, low");

    let second = ValueFirst {
        b: Pinned::of(Drive::Released),
        a: Adrv::default(),
    };
    wire(&second.a, &second.b);
    let mut m = Machine::build(&chip(second)).unwrap();
    m.run_for(SimDuration::from_ps(2_000)).unwrap();
    assert_eq!(warned(&mut m), [cut_at::<Pinned>()], "the value net is cut");
    let a = m.find::<Adrv>("parts.a").unwrap();
    assert_eq!(
        m.model(a).inp_level(),
        Level::High,
        "a keeps the value it had"
    );
    m.run_for(SimDuration::from_ps(2_000)).unwrap();
    assert_eq!(m.model(a).inp_level(), Level::Low, "put back, low");
}

// ---------------------------------------------------------------- a drive put back in the commit of clocks

/// A pin party that drives nothing and reads its pin; its clock output is half the root clock until 1 ns, from 1 ns
/// to 3 ns a quarter while its pin reads low (else half), and from 3 ns on a quarter without reading the pin.
#[sim_regs_macro::model]
pub mod slow {
    use sim_iface::Drive;
    use sim_periph::{Clock, Level, Pin, Polled, State};

    /// The part's description.
    pub struct Slow {}

    struct Model {
        pub level: Pin<Polled<Level>>,
        at_1: State<bool>,
        at_3: State<bool>,
    }

    impl Model {
        #[on(super::timer(super::ns(1)))]
        fn close(&mut self) {
            *self.at_1 = true;
        }

        #[on(super::timer(super::ns(3)))]
        fn open(&mut self) {
            *self.at_3 = true;
        }

        /// The clock of its phase.
        #[continuous]
        pub fn out(&self) -> Clock {
            let quarter = match super::phase(*self.at_1, *self.at_3) {
                0 => false,
                1 => !self.level.is_high(),
                _ => true,
            };
            Clock::root().divide(if quarter { 4 } else { 2 })
        }

        /// No drive.
        #[must_use]
        #[expect(
            unreachable_pub,
            reason = "a pin's drive is a `pub` method of `Model` (ports.md), here of a model private to its test"
        )]
        pub fn level(&self) -> Drive {
            Drive::Released
        }
    }

    impl Model {
        /// The level its pin reads.
        pub(crate) fn level_in(&self) -> Level {
            Level::from(self.level.is_high())
        }
    }
}

/// A pin party that drives its pin high while its clock input runs at a quarter of the root clock, else low.
#[sim_regs_macro::model]
pub mod quarter {
    use sim_iface::Drive;
    use sim_periph::{Clock, Freq, Level, Pin, Polled};

    /// The part's description.
    pub struct Quarter {}

    struct Model {
        pub level: Pin<Polled<Level>>,
        pub clk: Polled<Clock>,
    }

    impl Model {
        /// High at a quarter of the root clock.
        #[must_use]
        #[expect(
            unreachable_pub,
            reason = "a pin's drive is a `pub` method of `Model` (ports.md), here of a model private to its test"
        )]
        pub fn level(&self) -> Drive {
            let quarter = Freq::hz(250_000_000_000).ok();
            Drive::Strong(Level::from(self.clk.freq() == quarter))
        }
    }
}

use quarter::Quarter;
use slow::Slow;

/// A ring through a clock net, the clock's source first in slot order.
#[derive(Composite)]
struct ClockRing {
    a: Slow,
    b: Quarter,
}

/// A ring through a clock net closed at run time (1 ns: the clock reads the pin) is cut at its one cuttable node,
/// the drive, which goes high then; at 3 ns the clock stops reading the pin with the same clock, so only the commit
/// of clocks sees the ring open: it puts the drive back, and the instant goes on into a commit phase, where the
/// wire resolves to the drive's high level at 3 ns (no later change would resolve it).
#[test]
fn a_drive_put_back_in_the_commit_of_clocks_resolves_its_wire_in_the_instant() {
    let ring = ClockRing {
        a: Slow::default(),
        b: Quarter::default(),
    };
    ring.a.out().to(ring.b.clk());
    let net = crate::PinNet::new("ring");
    ring.a.level().to(&net);
    ring.b.level().to(&net);
    let mut m = Machine::build(&chip(ring)).unwrap();
    let h = m.find::<Slow>("parts.a").unwrap();
    assert_eq!(
        m.model(h).level_in(),
        Level::Low,
        "built at half the root clock"
    );
    m.run_for(SimDuration::from_ps(2_000)).unwrap();
    assert_eq!(warned(&mut m), [cut_at::<Quarter>()]);
    assert_eq!(
        m.model(h).level_in(),
        Level::Low,
        "cut: the wire keeps its level"
    );
    m.run_for(SimDuration::from_ps(2_000)).unwrap();
    assert_eq!(warned(&mut m), []);
    assert_eq!(
        m.model(h).level_in(),
        Level::High,
        "put back, resolved at 3 ns"
    );
}

/// Two flips in no net.
#[derive(Composite)]
struct Flips {
    a: Flip,
    b: Flip,
}

/// Each lone pin of the two flips is lazy (polled, no tap) and listed under its own part's slot only, so a register
/// read of a part visits only its own; a tap takes a pin off its part's list, and a slot with no lazy pin lists none.
#[test]
fn a_part_lists_only_its_own_lazy_pins() {
    let flips = Flips {
        a: Flip::default(),
        b: Flip::default(),
    };
    let mut m = Machine::build(&chip(flips)).unwrap();
    let slot = |m: &Machine, name| m.find::<Flip>(name).unwrap().slot().index() as usize;
    let (a, b) = (slot(&m, "parts.a"), slot(&m, "parts.b"));
    let pins = &m.sys.sh.pins;
    assert_eq!((pins.lazy_of(a).len(), pins.lazy_of(b).len()), (1, 1));
    assert_ne!(pins.lazy_of(a), pins.lazy_of(b));
    assert!(
        !pins.has_lazy(0) && !pins.has_lazy(b + 1),
        "the core, a slot past the last"
    );
    m.add_pin_tap(
        "parts.a.level",
        crate::PinRecorder::<sim_iface::Drive>::new(),
    )
    .unwrap();
    assert!(!m.sys.sh.pins.has_lazy(a), "tapped: eager");
    assert_eq!(m.sys.sh.pins.lazy_of(b).len(), 1);
}
