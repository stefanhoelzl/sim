//! Counts asked at an access through the bus, across changes of the count's clock and of the core's
//! (specs/architecture/signals.md, "A count at an access"): a chip that lists a count, one that isn't listed beside it,
//! and the same state on a chip that lists none, whose counts go by the instant. A store switches the core from 160 to
//! 48 MHz and back in the middle of a run; an `LDM` counts, changes both clocks, and counts again. Every count is
//! compared with the exact number of edges, from the instant the callback saw.

use sim::memory::{
    Access, Bus, BusFault, CallbackRange, Chip, Connection, Consumer, Counted, MemoryView, ModelId,
    Producer, Shape, Target, View,
};
use sim::signal::{Change, Digital, Edges, Input, Outputs};
use sim::time::{Clock, Freq, Instant};
use sim_arch_armv8m::Fpu;
use sim_engine::Translator;
use sim_model_cortex_m::{CortexM, CortexMChip};

use crate::agenda::{ldr, mov32, str};
use crate::{BKPT, ENTRY, FLASH, Flash, config};

/// The bases of the counter whose count one chip lists, and of the one no chip lists.
const LISTED: u32 = 0x4000_0000;
const OTHER: u32 = 0x4000_1000;

/// A counter's registers: a read of any answers the count; one of `RECLOCK`, then changes the count's clock and, at the
/// first counter, the core's; a write of `SWITCH` changes the core's.
const RECLOCK: u32 = 4;
const SWITCH: u32 = 12;

/// The core's two clocks, in turn, and the counts'.
const CORE: [u64; 2] = [160_000_000, 48_000_000];
const COUNT: [u64; 2] = [160_000_000, 120_000_000];

/// The clock of `hz` whose edge 0 falls at `anchor` ps.
fn clock(hz: u64, anchor: u64) -> Digital {
    let freq = Freq::from_hz(hz).expect("a frequency");
    Digital::clock(Clock::new(freq, Instant::from_ps(anchor)))
}

/// The other clock of `pair` than `now`.
fn other(pair: [u64; 2], now: Digital) -> Digital {
    let [one, other] = pair.map(|hz| clock(hz, 0));
    if now == one { other } else { one }
}

/// What a counter saw: a read's instant in ps and the count it answered, or a change of the count's clock at one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Seen {
    Count(u64, u64),
    Change(u64),
}

/// A counter: its count from instant 0, the count's clock, what it saw, and the clock it gives the core.
#[derive(Clone, Debug, PartialEq)]
struct Counter {
    edges: Edges,
    on: Digital,
    seen: Vec<Seen>,
    core: Outputs<Digital, 1>,
}

impl Counter {
    /// The counter at reset.
    fn new() -> Self {
        let on = clock(COUNT[0], 0);
        Self {
            edges: Edges::new(on, Instant::from_ps(0)),
            on,
            seen: Vec::new(),
            core: Outputs::new([clock(CORE[0], 0)]),
        }
    }

    /// The core on its other clock.
    fn switch(&mut self) {
        self.core.set(0, other(CORE, self.core.values()[0]));
    }
}

impl MemoryView for Counter {
    const SIZE: u32 = 0x10;
    const BACKED: u32 = 0;
    const RANGES: &'static [CallbackRange] = &[CallbackRange {
        start: 0,
        end: 0x10,
        read: true,
        write: true,
    }];

    fn read(&mut self, _: &mut View<'_>, _: usize, access: Access) -> Result<u32, BusFault> {
        let count = self.edges.count(access.instant());
        let ps = access.instant().as_ps();
        self.seen.push(Seen::Count(ps, count));
        if access.offset() == RECLOCK {
            let (before, after) = (self.on, other(COUNT, self.on));
            self.edges.change(Change {
                at: access.instant().into(),
                before,
                after,
            });
            self.on = after;
            self.seen.push(Seen::Change(ps));
            self.switch();
        }
        Ok(u32::try_from(count).expect("a short count"))
    }

    fn write(
        &mut self,
        _: &mut View<'_>,
        _: usize,
        access: Access,
        _: u32,
    ) -> Result<(), BusFault> {
        if access.offset() == SWITCH {
            self.switch();
        }
        Ok(())
    }
}

/// The chips' state: the flash, the two counters, and the core's clock input.
#[derive(Clone, Debug, PartialEq)]
struct Counting {
    flash: sim_model_bench::memory::Flash<0x1000>,
    counters: [Counter; 2],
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

const TARGETS: [Target<Counting>; 3] = [
    Target {
        base: FLASH,
        shape: Shape::of::<sim_model_bench::memory::Flash<0x1000>>(),
        read: |c, view, access| sim::memory::read(&mut c.flash, view, access),
        write: |c, view, access, value| sim::memory::write(&mut c.flash, view, access, value),
    },
    counter::<0>(),
    counter::<1>(),
];

/// The listed counter's output, the core's clock.
struct Switch;

impl<C: Chip<State = Counting>> Producer<C> for Switch {
    type Outputs = Outputs<Digital, 1>;
    const MODEL: Option<ModelId> = Some(ModelId::Target(LISTED));
    const OUTPUTS: fn(&mut Counting) -> &mut Self::Outputs = |c| &mut c.counters[0].core;
}

/// The first counter's clock into the core's clock input, on either chip.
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
    const CONNECTIONS: &'static [Connection<Self>] = &[Connection::of::<Switch, 0, CoreClock>()];
    const COUNTS: &'static [Counted<Counting>] = &[Counted {
        target: LISTED,
        edges: |c| &mut c.counters[0].edges,
    }];
}

impl Chip for ListsNone {
    type State = Counting;
    const TARGETS: &'static [Target<Counting>] = &TARGETS;
    const CONNECTIONS: &'static [Connection<Self>] = &[Connection::of::<Switch, 0, CoreClock>()];
}

impl CortexMChip for Lists {
    const FPU: Fpu = Fpu::NONE;
    const CLOCK: fn(&Counting) -> &Input<Digital> = |c| &c.clock;
}

impl CortexMChip for ListsNone {
    const FPU: Fpu = Fpu::NONE;
    const CLOCK: fn(&Counting) -> &Input<Digital> = |c| &c.clock;
}

/// The state at reset, the core on 160 MHz.
fn reset() -> Counting {
    Counting {
        flash: sim_model_bench::memory::Flash,
        counters: [Counter::new(), Counter::new()],
        clock: Input::new(clock(CORE[0], 0)),
    }
}

/// `r2` the first counter and `r6` the second; five times: a read of each count, a store that switches the core, a
/// read of each, `LDM.W r2, {r3, r4, r5}` (T2, §C2.4.75) and the same of `r6`, whose second access changes the count's
/// clock and, at `r2`, the core's; then a halt.
fn program() -> Vec<u16> {
    let mut program = mov32(2, LISTED).to_vec();
    program.extend(mov32(6, OTHER));
    for _ in 0..5 {
        program.extend([ldr(1, 2, 0), ldr(1, 6, 0), str(0, 2, 12)]);
        program.extend([ldr(1, 2, 0), ldr(1, 6, 0)]);
        program.extend([0xE892, 0x0038, 0xE896, 0x0038]);
    }
    program.push(BKPT);
    program
}

/// A core of the chip `C` with the program, on `state`.
fn core<C: CortexMChip<State = Counting>>(state: Counting) -> CortexM<C> {
    let mut bus = Bus::<C>::new(state);
    bus.view_mut(FLASH)
        .expect("the flash has a view")
        .copy_from_slice(&Flash::table().code(ENTRY, &program()).0);
    CortexM::new(
        config(FLASH, true),
        bus,
        Translator::new().expect("the translator builds"),
    )
}

/// Every count `counter` answered is the exact number of edges: `floor(t × hz / 10^12)` through `t`, less those through
/// the last change, plus those counted before it. The counts it checked.
fn check(counter: &Counter) -> usize {
    let edges = |ps: u64, hz: u64| u128::from(ps) * u128::from(hz) / 1_000_000_000_000;
    let (mut on, mut since, mut before, mut checked) = (0, 0, 0, 0);
    for &seen in &counter.seen {
        let count = |t| before + edges(t, COUNT[on]) - edges(since, COUNT[on]);
        match seen {
            Seen::Count(t, answered) => {
                assert_eq!(u128::from(answered), count(t), "at {t}");
                checked += 1;
            }
            Seen::Change(t) => (before, on, since) = (count(t), 1 - on, t),
        }
    }
    checked
}

/// The end of the runs, past the halt.
const END: Instant = Instant::from_ps(100_000_000);

/// A run on the chip `C` from reset to the halt.
fn whole<C: CortexMChip<State = Counting>>() -> CortexM<C> {
    let mut core = core::<C>(reset());
    core.run_until(END);
    assert!(core.stop().is_some(), "the core halted");
    core
}

/// The counts of the listed and the unlisted counter are exact, five times five each, and the same on the chip that
/// lists none; the core ran on both its clocks.
#[test]
fn counts_through_the_bus_are_exact_across_changes_of_both_clocks() {
    let core = whole::<Lists>();
    let state = core.bus().state();
    assert_eq!(state.counters.each_ref().map(check), [25, 25]);
    let none = whole::<ListsNone>();
    assert_eq!(state, none.bus().state());
    assert_eq!(core.stop(), none.stop());
    // The core's clock changed twice a turn, at the store and in the first LDM: its last is its first.
    assert_eq!(state.clock.value(), clock(CORE[0], 0));
    assert_ne!(state.clock.last().at, Instant::from_ps(0));
}

/// A run cut at every instruction boundary sees every count and every instant that the whole run sees.
#[test]
fn a_run_cut_at_every_boundary_counts_as_one_run() {
    let whole = whole::<Lists>();
    let mut cut = core::<Lists>(reset());
    let mut runs = 0;
    let mut reached = Instant::from_ps(0);
    while cut.stop().is_none() {
        reached = cut.run_until(Instant::from_ps(reached.as_ps() + 1));
        runs += 1;
    }
    // 4 instructions before the loop's, 7 in each of its turns, and the halt.
    assert!(runs > 35, "{runs}");
    assert_eq!(cut.bus().state(), whole.bus().state());
    assert_eq!((cut.stop(), cut.cycles()), (whole.stop(), whole.cycles()));
}

/// The chip's state moves to another core, on 120 MHz from the first core's halt on: its counts go on, exact.
#[test]
fn counts_go_on_exact_on_another_core_of_another_clock() {
    let first = whole::<Lists>();
    let halt = first.stop().expect("the core halted").at;
    let mut state = first.bus().state().clone();
    let on = clock(120_000_000, halt.as_ps());
    state.clock = Input::new(on);
    state.counters[0].core = Outputs::new([on]);
    let mut second = core::<Lists>(state);
    second.run_until(END);
    let counters = &second.bus().state().counters;
    assert_eq!(counters.each_ref().map(check), [50, 50]);
    let Some(&Seen::Count(at, _)) = counters[0].seen.get(30) else {
        panic!("the second core's first read is a count");
    };
    assert!(at > halt.as_ps());
}

/// Host code sets the core's clock between runs, first to 48 MHz and on to 120 MHz, then to 48 MHz: every count stays
/// exact. The core reads its clock input at a run's start, so only the last clock set there starts a stretch.
#[test]
fn counts_are_exact_where_host_code_sets_the_core_s_clock_between_runs() {
    let mut core = core::<Lists>(reset());
    for (until, clocks) in [
        (100_000, &[48_000_000, 120_000_000][..]),
        (200_000, &[48_000_000]),
    ] {
        core.run_until(Instant::from_ps(until));
        for &hz in clocks {
            core.drive(|c| c.counters[0].core.set(0, clock(hz, 0)));
        }
    }
    core.run_until(END);
    assert!(core.stop().is_some(), "the core halted");
    let counters = &core.bus().state().counters;
    assert_eq!(counters.each_ref().map(check), [25, 25]);
}
