//! Counts asked at an access of a target with neither a model nor a connection, whose quick path checks the listed one
//! (specs/architecture/signals.md, "A count at an access"): a chip that lists one of two counts, and the same state on a
//! chip that lists none. The program reads and writes both counters, and a store switches the core from 160 to 48 MHz
//! and back in the middle of the run. Every count is compared with the exact number of edges, from the instant the
//! callback saw, and every access is made once.

use sim::memory::{
    Access, Bus, BusFault, CallbackRange, Chip, Connection, Consumer, Counted, MemoryView, ModelId,
    Producer, Shape, Target, View,
};
use sim::signal::{Digital, Edges, Input, Outputs};
use sim::time::{AccessInstant, Clock, Freq, Instant};
use sim_arch_armv8m::Fpu;
use sim_engine::Translator;
use sim_model_cortex_m::{CortexM, CortexMChip};

use crate::agenda::{ldr, mov32, str};
use crate::{BKPT, ENTRY, FLASH, Flash, config};

/// The bases of the counter whose count one chip lists, of the one no chip lists, and of the core's clock switch.
const LISTED: u32 = 0x4000_0000;
const OTHER: u32 = 0x4000_1000;
const SWITCH: u32 = 0x4000_2000;

/// The core's two clocks, in turn.
const CORE: [u64; 2] = [160_000_000, 48_000_000];

/// The clock of `hz` anchored at 0.
fn clock(hz: u64) -> Digital {
    let freq = Freq::from_hz(hz).expect("a frequency");
    Digital::clock(Clock::new(freq, Instant::from_ps(0)))
}

/// The direction of an access.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Way {
    Read,
    Write,
}

/// A counter: its count from instant 0, and per access its direction, its instant in ps, and the count then.
#[derive(Clone, Debug, PartialEq)]
struct Counter {
    edges: Edges,
    seen: Vec<(Way, u64, u64)>,
}

impl Counter {
    /// The count at `at`, kept.
    fn see(&mut self, way: Way, at: AccessInstant<'_>) -> u64 {
        let count = self.edges.count(at);
        self.seen.push((way, at.as_ps(), count));
        count
    }
}

/// The ranges of a model of one word, a callback both ways.
const WORD: &[CallbackRange] = &[CallbackRange {
    start: 0,
    end: 4,
    read: true,
    write: true,
}];

impl MemoryView for Counter {
    const SIZE: u32 = 4;
    const BACKED: u32 = 0;
    const RANGES: &'static [CallbackRange] = WORD;

    fn read(&mut self, _: &mut View<'_>, _: usize, access: Access) -> Result<u32, BusFault> {
        Ok(u32::try_from(self.see(Way::Read, access.instant())).expect("a short count"))
    }

    fn write(
        &mut self,
        _: &mut View<'_>,
        _: usize,
        access: Access,
        _: u32,
    ) -> Result<(), BusFault> {
        self.see(Way::Write, access.instant());
        Ok(())
    }
}

/// The switch of the core's clock: a write gives the core its other one.
#[derive(Clone, Debug, PartialEq)]
struct Switch {
    core: Outputs<Digital, 1>,
}

impl MemoryView for Switch {
    const SIZE: u32 = 4;
    const BACKED: u32 = 0;
    const RANGES: &'static [CallbackRange] = WORD;

    fn read(&mut self, _: &mut View<'_>, _: usize, _: Access) -> Result<u32, BusFault> {
        Err(BusFault::new())
    }

    fn write(&mut self, _: &mut View<'_>, _: usize, _: Access, _: u32) -> Result<(), BusFault> {
        let [one, other] = CORE.map(clock);
        let now = self.core.values()[0];
        self.core.set(0, if now == one { other } else { one });
        Ok(())
    }
}

/// The chips' state: the flash, the two counters, the switch, and the core's clock input.
#[derive(Clone, Debug, PartialEq)]
struct Counting {
    flash: sim_model_bench::memory::Flash<0x1000>,
    counters: [Counter; 2],
    switch: Switch,
    clock: Input<Digital>,
}

/// The target of counter `N`.
const fn counter<const N: usize>() -> Target<Counting> {
    Target {
        base: [LISTED, OTHER][N],
        shape: Shape::of::<Counter>(),
        read: |c, view, access| sim::memory::read(&mut c.counters[N], view, access),
        write: |c, view, access, value| sim::memory::write(&mut c.counters[N], view, access, value),
    }
}

const TARGETS: [Target<Counting>; 4] = [
    Target {
        base: FLASH,
        shape: Shape::of::<sim_model_bench::memory::Flash<0x1000>>(),
        read: |c, view, access| sim::memory::read(&mut c.flash, view, access),
        write: |c, view, access, value| sim::memory::write(&mut c.flash, view, access, value),
    },
    counter::<0>(),
    counter::<1>(),
    Target {
        base: SWITCH,
        shape: Shape::of::<Switch>(),
        read: |c, view, access| sim::memory::read(&mut c.switch, view, access),
        write: |c, view, access, value| sim::memory::write(&mut c.switch, view, access, value),
    },
];

/// The switch's output, the core's clock.
struct Switched;

impl<C: Chip<State = Counting>> Producer<C> for Switched {
    type Outputs = Outputs<Digital, 1>;
    const MODEL: Option<ModelId> = Some(ModelId::Target(SWITCH));
    const OUTPUTS: fn(&mut Counting) -> &mut Self::Outputs = |c| &mut c.switch.core;
}

/// The switch's clock into the core's clock input, on either chip.
struct CoreClock;

impl<C: Chip<State = Counting>> Consumer<C> for CoreClock {
    type Value = Digital;
    const MODEL: Option<ModelId> = None;
    const INPUT: fn(&mut Counting) -> &mut Input<Digital> = |c| &mut c.clock;
}

/// The chip that lists the first counter's count, and the one that lists none.
struct Lists;
struct ListsNone;

impl Chip for Lists {
    type State = Counting;
    const TARGETS: &'static [Target<Counting>] = &TARGETS;
    const CONNECTIONS: &'static [Connection<Self>] = &[Connection::of::<Switched, 0, CoreClock>()];
    const COUNTS: &'static [Counted<Counting>] = &[Counted {
        target: LISTED,
        edges: |c| &mut c.counters[0].edges,
    }];
}

impl Chip for ListsNone {
    type State = Counting;
    const TARGETS: &'static [Target<Counting>] = &TARGETS;
    const CONNECTIONS: &'static [Connection<Self>] = &[Connection::of::<Switched, 0, CoreClock>()];
}

impl CortexMChip for Lists {
    const FPU: Fpu = Fpu::NONE;
    const CLOCK: fn(&Counting) -> &Input<Digital> = |c| &c.clock;
}

impl CortexMChip for ListsNone {
    const FPU: Fpu = Fpu::NONE;
    const CLOCK: fn(&Counting) -> &Input<Digital> = |c| &c.clock;
}

/// The turns of the program.
const TURNS: usize = 6;

/// `r2` the first counter, `r6` the second, `r5` the switch; [`TURNS`] times: a read and a write of each counter, a
/// store that switches the core, and a read and a write of each; then a halt.
fn program() -> Vec<u16> {
    let mut program = mov32(2, LISTED).to_vec();
    program.extend(mov32(6, OTHER));
    program.extend(mov32(5, SWITCH));
    let both = [ldr(1, 2, 0), str(0, 2, 0), ldr(1, 6, 0), str(0, 6, 0)];
    for _ in 0..TURNS {
        program.extend(both);
        program.push(str(0, 5, 0));
        program.extend(both);
    }
    program.push(BKPT);
    program
}

/// A core of the chip `C` with the program, at reset, the core on 160 MHz and the counts on the clock of `hz`.
fn core<C: CortexMChip<State = Counting>>(hz: u64) -> CortexM<C> {
    let counter = Counter {
        edges: Edges::new(clock(hz), Instant::from_ps(0)),
        seen: Vec::new(),
    };
    let mut bus = Bus::<C>::new(Counting {
        flash: sim_model_bench::memory::Flash,
        counters: [counter.clone(), counter],
        switch: Switch {
            core: Outputs::new([clock(CORE[0])]),
        },
        clock: Input::new(clock(CORE[0])),
    });
    bus.view_mut(FLASH)
        .expect("the flash has a view")
        .copy_from_slice(&Flash::table().code(ENTRY, &program()).0);
    CortexM::new(
        config(FLASH, true),
        bus,
        Translator::new().expect("the translator builds"),
    )
}

/// The end of the runs, past the halt.
const END: Instant = Instant::from_ps(100_000_000);

/// A run on the chip `C` from reset to the halt, the counts on the clock of `hz`.
fn whole<C: CortexMChip<State = Counting>>(hz: u64) -> CortexM<C> {
    let mut core = core::<C>(hz);
    core.run_until(END);
    assert!(core.stop().is_some(), "the core halted");
    core
}

/// `counter` saw each access of the program once, a read and a write in turn, each at a later instant than the one
/// before, with the exact count `floor(t × hz / 10^12)`.
fn check(counter: &Counter, hz: u64) {
    assert_eq!(counter.seen.len(), 4 * TURNS);
    let mut before = 0;
    for (k, &(way, ps, count)) in counter.seen.iter().enumerate() {
        assert_eq!(way, [Way::Read, Way::Write][k % 2], "access {k}");
        assert!(ps > before, "access {k}: {ps} after {before}");
        let exact = u128::from(ps) * u128::from(hz) / 1_000_000_000_000;
        assert_eq!(u128::from(count), exact, "access {k} at {ps}");
        before = ps;
    }
}

/// The counts of both counters are exact across the core's changes, and the run is the one of the chip that lists none:
/// on 160 MHz, one to one with the core's first clock and not with its second, and on 120 MHz, with neither.
#[test]
fn counts_of_plain_targets_are_exact_across_changes_of_the_core_s_clock() {
    for hz in [160_000_000, 120_000_000] {
        let core = whole::<Lists>(hz);
        let state = core.bus().state();
        for counter in &state.counters {
            check(counter, hz);
        }
        let none = whole::<ListsNone>(hz);
        assert_eq!(state, none.bus().state());
        assert_eq!((core.stop(), core.cycles()), (none.stop(), none.cycles()));
        // Six switches: the core's last clock is its first, from a later instant.
        assert_eq!(state.clock.value(), clock(CORE[0]));
        assert_ne!(state.clock.last().at, Instant::from_ps(0));
    }
}

/// A run cut at every instruction boundary sees every access once, with the counts and the instants of the whole run.
#[test]
fn a_run_cut_at_every_boundary_makes_each_access_once() {
    let whole = whole::<Lists>(CORE[0]);
    let mut cut = core::<Lists>(CORE[0]);
    let mut runs = 0;
    let mut reached = Instant::from_ps(0);
    while cut.stop().is_none() {
        reached = cut.run_until(Instant::from_ps(reached.as_ps() + 1));
        runs += 1;
    }
    assert!(runs > 9 * TURNS, "{runs}");
    assert_eq!(cut.bus().state(), whole.bus().state());
    assert_eq!((cut.stop(), cut.cycles()), (whole.stop(), whole.cycles()));
}
