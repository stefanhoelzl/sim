//! The agenda (specs/architecture/agenda.md, "Guarantees"): toy models of toy chips, driven through
//! the bus at instants. A model wakes at its slot's instant, before the accesses at it; the models due at one instant
//! are one operation, whose deliveries follow every wake-up; a reaction that sets a slot at its own instant wakes its
//! model there. `sigbench`'s hand-worked "a switch", "a bus timer's update under `SWF`", and "a full capture FIFO"
//! (specs/architecture/bench-peripherals.md, "The hand-worked cases") give their table's values, a bench cycle
//! 6 250 ps.

use core::num::NonZeroU64;

use sim::memory::{
    Access, Bus, BusFault, CallbackRange, Chip, Connect, Connection, MemoryView, Model, Producer,
    Shape, Target, Transfer, View, Width,
};
use sim::signal::{Change, Digital, Edges, Input, Outputs};
use sim::time::{Clock, CycleAt, Freq, Instant, SimDuration};
use sim_test_support::allocations;

/// The instant of `ps` picoseconds.
const fn ps(ps: u64) -> Instant {
    Instant::from_ps(ps)
}

/// The instant of bench cycle `n`, 6 250 ps each.
const fn cycle(n: u64) -> Instant {
    Instant::from_ps(6_250 * n)
}

/// The word transfer at `addr`.
fn word(addr: u32) -> Transfer {
    Transfer::new(addr, Width::W32).expect("an aligned word transfer")
}

/// A window of 16 words, one callback range both ways, no bytes: a peripheral's registers.
struct Regs;

impl MemoryView for Regs {
    const SIZE: u32 = 0x40;
    const BACKED: u32 = 0;
    const RANGES: &'static [CallbackRange] = &[CallbackRange {
        start: 0,
        end: 0x40,
        read: true,
        write: true,
    }];

    fn read(&mut self, _: &mut View<'_>, _: usize, _: Access) -> Result<u32, BusFault> {
        Err(BusFault::new())
    }

    fn write(&mut self, _: &mut View<'_>, _: usize, _: Access, _: u32) -> Result<(), BusFault> {
        Err(BusFault::new())
    }
}

/// A word of plain bytes.
struct Plain;

impl MemoryView for Plain {
    const SIZE: u32 = 4;
    const BACKED: u32 = 4;
    const RANGES: &'static [CallbackRange] = &[];

    fn read(&mut self, view: &mut View<'_>, _: usize, access: Access) -> Result<u32, BusFault> {
        view.load(access.offset(), access.width())
    }

    fn write(
        &mut self,
        view: &mut View<'_>,
        _: usize,
        access: Access,
        value: u32,
    ) -> Result<(), BusFault> {
        view.store(access.offset(), access.width(), value)
    }
}

/// A one-shot model as a model's own test drives it: a write arms it `value` ps later.
struct OneShot;

impl MemoryView for OneShot {
    const SIZE: u32 = 4;
    const BACKED: u32 = 0;
    const RANGES: &'static [CallbackRange] = &[CallbackRange {
        start: 0,
        end: 4,
        read: false,
        write: true,
    }];

    fn read(&mut self, _: &mut View<'_>, _: usize, _: Access) -> Result<u32, BusFault> {
        Err(BusFault::new())
    }

    fn write(
        &mut self,
        view: &mut View<'_>,
        _: usize,
        access: Access,
        value: u32,
    ) -> Result<(), BusFault> {
        view.wake_at(Some(
            access.instant() + SimDuration::from_ps(u64::from(value)),
        ));
        Ok(())
    }
}

/// A pulse of 1 ps from `at` on.
fn pulse(at: Instant) -> Digital {
    Digital::pulse(Clock::new(Freq::MAX, at), CycleAt::ZERO)
}

/// A model's unit test through `View::with_wake` sees the instant its callback sets, and the view's `wake` gives it.
#[test]
fn a_model_s_unit_test_sees_the_instant_its_callback_sets() {
    let mut slot = None;
    let mut bytes = [0; 0];
    let mut view = View::with_wake(&mut bytes, &mut slot);
    let access = Access::new(0, Width::W32, ps(1_000));
    assert_eq!(
        sim::memory::write(&mut OneShot, &mut view, access, 250),
        Ok(())
    );
    assert_eq!(view.wake(), Some(ps(1_250)));
    assert_eq!(slot, Some(ps(1_250)));
    assert_eq!(View::of(&mut []).wake(), None);
}

/// Two models, each a word of bytes, the first's wake-up pulsing a line into the second, whose reaction records what
/// both wake-ups stored: the state of [`Pair`] and [`Swapped`].
#[derive(Clone, Debug, PartialEq)]
struct Duo {
    pulse: Outputs<Digital, 1>,
    pulses: Input<Digital>,
    /// What the second's reaction saw of the two wake-ups: the first's and the second's count.
    seen: Vec<(Instant, u32, u32)>,
    first: u32,
    second: u32,
    /// The instant the first's reaction sets the second's slot to, if any.
    again: bool,
}

/// The first model's wake-up: one more, its word stored, a pulse.
fn first(duo: &mut Duo, view: &mut View<'_>, at: Instant) {
    duo.first += 1;
    let _ = view.store(0, Width::W32, duo.first);
    duo.pulse.set(0, pulse(at));
}

/// The second model's wake-up: one more, its word stored.
fn second(duo: &mut Duo, view: &mut View<'_>, _: Instant) {
    duo.second += 1;
    let _ = view.store(0, Width::W32, 0x100 + duo.second);
}

/// A target at `base` whose write arms its model at the instant `value`, in ps.
const fn armed(base: u32) -> Target<Duo> {
    Target {
        base,
        shape: Shape::of::<Plain>(),
        read: |_, view, access| sim::memory::read(&mut Plain, view, access),
        write: |_, view, _, value| {
            view.wake_at(Some(ps(u64::from(value))));
            Ok(())
        },
    }
}

/// The first's output, its pulses.
struct First;

impl<C: Chip<State = Duo>> Producer<C> for First {
    type Outputs = Outputs<Digital, 1>;
    const BASE: Option<u32> = Some(0x100);
    const OUTPUTS: fn(&mut Duo) -> &mut Self::Outputs = |d| &mut d.pulse;
}

/// The first's pulses into the second.
struct Pulse;

impl<C: Chip<State = Duo>> Connect<C> for Pulse {
    type Value = Digital;
    type From = First;
    const LINE: usize = 0;
    const TO: Option<u32> = Some(0x200);
    const INPUT: fn(&mut Duo) -> &mut Input<Digital> = |d| &mut d.pulses;
    const REACTION: fn(&mut Duo, &mut View<'_>, Change<Digital>) = |d, view, change| {
        d.seen.push((change.at, d.first, d.second));
        if d.again {
            d.again = false;
            view.wake_at(Some(change.at));
        }
    };
}

/// The duo, its models listed first then second.
struct Pair;

impl Chip for Pair {
    type State = Duo;
    const TARGETS: &'static [Target<Duo>] = &[armed(0x100), armed(0x200)];
    const CONNECTIONS: &'static [Connection<Self>] = &[Connection::of::<Pulse>()];
    const MODELS: &'static [Model<Duo>] = &[
        Model {
            target: 0x100,
            wake: first,
        },
        Model {
            target: 0x200,
            wake: second,
        },
    ];
}

/// The duo, its models listed second then first.
struct Swapped;

impl Chip for Swapped {
    type State = Duo;
    const TARGETS: &'static [Target<Duo>] = &[armed(0x100), armed(0x200)];
    const CONNECTIONS: &'static [Connection<Self>] = &[Connection::of::<Pulse>()];
    const MODELS: &'static [Model<Duo>] = &[
        Model {
            target: 0x200,
            wake: second,
        },
        Model {
            target: 0x100,
            wake: first,
        },
    ];
}

/// The duo of chip `C`, both models armed at `s`, woken through `s`, `again` whether the reaction sets the second's
/// slot at its own instant.
fn duo<C: Chip<State = Duo>>(s: u64, again: bool) -> Bus<C> {
    let mut bus = Bus::<C>::new(Duo {
        pulse: Outputs::new([Digital::LOW]),
        pulses: Input::new(Digital::LOW),
        seen: Vec::new(),
        first: 0,
        second: 0,
        again,
    });
    let arm = u32::try_from(s).expect("a short instant");
    for base in [0x100, 0x200] {
        let _ = bus.write(word(base), arm, || ps(0));
    }
    bus.wake(ps(s));
    bus
}

/// Two models due at one instant, one of whose wake-ups changes the other's input, give the same inputs, changes, and
/// bytes with the list swapped, and the reaction runs after both wake-ups.
#[test]
fn the_wake_ups_of_one_instant_are_one_operation_in_either_order() {
    let (pair, swapped) = (duo::<Pair>(1_000, false), duo::<Swapped>(1_000, false));
    assert_eq!(pair.state(), swapped.state());
    assert_eq!(pair.state().seen, [(ps(1_000), 1, 1)]);
    for base in [0x100, 0x200] {
        assert_eq!(
            pair.fetch(base, Width::W32),
            swapped.fetch(base, Width::W32)
        );
    }
    assert_eq!(pair.fetch(0x200, Width::W32), Ok(0x101));
    assert_eq!((pair.now(), pair.head()), (ps(1_000), None));
}

/// A reaction that sets its model's slot at its own instant wakes the model at that instant, in the same wake.
#[test]
fn a_reaction_that_sets_its_slot_at_its_instant_wakes_its_model_there() {
    let bus = duo::<Pair>(1_000, true);
    assert_eq!(bus.state().second, 2);
    assert_eq!(bus.fetch(0x200, Width::W32), Ok(0x102));
    assert_eq!(bus.head(), None);
}

/// A chip of one model whose wake-up sets its own slot at its instant.
struct Stuck;

impl Chip for Stuck {
    type State = Duo;
    const TARGETS: &'static [Target<Duo>] = &[armed(0x100)];
    const MODELS: &'static [Model<Duo>] = &[Model {
        target: 0x100,
        wake: |_, view, at| view.wake_at(Some(at)),
    }];
}

/// `wake-moves-on`: a wake-up that sets its own slot at its instant panics in a debug build.
#[test]
#[should_panic(expected = "a wake-up sets its own slot after its instant, or empties it")]
fn a_wake_up_that_sets_its_own_slot_at_its_instant_panics() {
    let _ = duo::<Stuck>(1_000, false);
}

/// `wake-has-a-slot`: a view that holds no slot told to wake panics in a debug build.
#[test]
#[should_panic(expected = "a view that holds no slot is told to wake")]
fn a_view_that_holds_no_slot_told_to_wake_panics() {
    View::of(&mut []).wake_at(Some(ps(1)));
}

/// A callback that sets its model's slot at its own instant panics in a debug build (`wake-not-before-now`).
#[test]
#[should_panic(expected = "a callback sets its model's slot after its instant")]
fn a_callback_that_sets_its_slot_at_its_instant_panics() {
    let mut bus = duo::<Pair>(1_000, false);
    let _ = bus.write(word(0x100), 2_000, || ps(2_000));
}

/// The end of the run is the last instant at `Bus::new`, so the first slot an access sets ends the run, in its answer
/// and in the flag `take_end` clears; a slot set at or after the end ends none; a slot due at an access's instant
/// wakes first, its store in the access's record.
#[test]
fn an_access_that_moves_a_slot_before_the_end_ends_the_run() {
    let mut bus = duo::<Pair>(1, false);
    let change = bus.write(word(0x100), 5_000, || ps(1_000)).expect("taken");
    assert_eq!(change.map(sim::memory::Change::ends_run), Some(true));
    assert_eq!((bus.take_end(), bus.take_end()), (true, false));
    bus.end_run_at(ps(5_000));
    let change = bus.write(word(0x200), 6_000, || ps(1_000)).expect("taken");
    assert_eq!(change, None);
    assert!(!bus.take_end());
    bus.end_run_at(ps(5_001));
    let (value, change) = bus.read(word(0x100), || ps(5_000)).expect("taken");
    assert_eq!(value, 2);
    assert_eq!(change.map(sim::memory::Change::recorded), Some(true));
    assert_eq!(bus.changed(), &(0x100..0x104));
}

/// Wake-ups, slot moves, and `Edges::change` allocate nothing once warm (coding-guidelines.md, "Runtime hygiene"):
/// 1 000 of each.
#[test]
fn wake_ups_slot_moves_and_edges_changes_allocate_nothing() {
    let mut bus = duo::<Pair>(1_000, false);
    bus.drive(|duo| duo.seen.reserve(2_000));
    let mut t = 1_000;
    let mhz = |hz| Digital::clock(Clock::new(Freq::from_hz(hz).expect("a frequency"), ps(0)));
    let mut edges = Edges::new(mhz(48_000_000), ps(0));
    let counted = allocations(|| {
        for k in 0..1_000_u64 {
            t += 1_000;
            let at = u32::try_from(t + 500).expect("short");
            let _ = bus.write(word(0x100), at, || ps(t));
            bus.wake(ps(t + 500));
            let (before, after) = if k % 2 == 0 {
                (mhz(48_000_000), mhz(120_000_000))
            } else {
                (mhz(120_000_000), mhz(48_000_000))
            };
            edges.change(Change {
                at: ps(t),
                before,
                after,
            });
        }
    });
    assert_eq!(counted, 0);
    assert_eq!(bus.state().first, 1_001);
}

// sigbench's timers and clock block.

/// A timer's outputs: its line, high from each period's start to its match, and its update.
const OUT: usize = 0;
const UPDATE: usize = 1;

/// A timer: counting from its start the ticks of the bench clock or of the clock block's bus clock, an update at
/// `ARR` + 1 ticks, a match at `CCR`; its output high from each period's start to its match.
#[derive(Clone, Debug, PartialEq)]
struct Timer {
    arr: u64,
    ccr: u64,
    /// The count of its source's edges since its start, none while stopped.
    edges: Option<Edges>,
    /// Whether it counts the bus clock.
    bus: bool,
    outs: Outputs<Digital, 2>,
    clock: Input<Digital>,
}

/// The bench clock, 160 MHz, its edge 0 at 0.
fn bench() -> Clock {
    Clock::new(Freq::from_hz(160_000_000).expect("160 MHz"), ps(0))
}

/// 48 MHz and 120 MHz, edge 0 at 0.
fn mhz48() -> Clock {
    Clock::new(Freq::from_hz(48_000_000).expect("48 MHz"), ps(0))
}

fn mhz120() -> Clock {
    Clock::new(Freq::from_hz(120_000_000).expect("120 MHz"), ps(0))
}

impl Timer {
    fn new() -> Self {
        Self {
            arr: 0xFFFF_FFFF,
            ccr: 0,
            edges: None,
            bus: false,
            outs: Outputs::new([Digital::LOW; 2]),
            clock: Input::new(Digital::clock(mhz48())),
        }
    }

    /// The count at `t`.
    fn count(&self, t: Instant) -> u64 {
        self.edges.map_or(0, |edges| edges.count(t))
    }

    /// The instant of its next update or match after `t`.
    fn next(&self, t: Instant) -> Option<Instant> {
        let edges = self.edges?;
        let period = self.arr + 1;
        let update = edges.every(NonZeroU64::new(period).expect("a period"), t);
        let count = edges.count(t);
        let mut at = count / period * period + self.ccr;
        if at <= count {
            at += period;
        }
        let matched = (self.ccr != 0).then(|| edges.at(at)).flatten();
        match (update, matched) {
            (Some(u), Some(m)) => Some(u.min(m)),
            (u, m) => u.or(m),
        }
    }

    /// A write at `access` of `value`: `CTRL` (0) starts it, bit 0, on the bus clock where bits 2:1 are 3; `ARR` (8),
    /// `CCR` (0x18).
    fn write(&mut self, view: &mut View<'_>, access: Access, value: u32) {
        let at = Instant::from(access.instant());
        match access.offset() {
            0 => {
                self.bus = value >> 1 & 3 == 3;
                let source = if self.bus {
                    self.clock.value()
                } else {
                    Digital::clock(bench())
                };
                self.edges = Some(Edges::new(source, at));
                self.outs.set(OUT, Digital::HIGH);
            }
            8 => self.arr = u64::from(value),
            _ => self.ccr = u64::from(value),
        }
        view.wake_at(self.next(at));
    }

    /// Its wake-up at `at`: an update, a pulse and the output high; a match, the output low.
    fn wake(&mut self, view: &mut View<'_>, at: Instant) {
        let count = self.count(at) % (self.arr + 1);
        if count == 0 {
            self.outs.set(UPDATE, pulse(at));
            self.outs.set(OUT, Digital::HIGH);
        } else if count == self.ccr {
            self.outs.set(OUT, Digital::LOW);
        }
        view.wake_at(self.next(at));
    }

    /// Its reaction to a change of the bus clock: the count across it.
    fn clocked(&mut self, view: &mut View<'_>, change: Change<Digital>) {
        if self.bus
            && let Some(edges) = &mut self.edges
        {
            edges.change(change);
            view.wake_at(self.next(change.at));
        }
    }
}

/// The capture timer: its FIFO's count of the previous timer's output's edges, at most 32, and its status.
#[derive(Clone, Debug, PartialEq)]
struct Capture {
    on: bool,
    n: u32,
    sr: u32,
    input: Input<Digital>,
}

/// The clock block: a switch pending, its status, its bus clock, and the updates of `TIM3` and `TIM0`.
#[derive(Clone, Debug, PartialEq)]
struct Clk {
    pending: Option<(u32, u32)>,
    src: u32,
    div: u32,
    sr: u32,
    clock: Outputs<Digital, 1>,
    tim3: Input<Digital>,
    tim0: Input<Digital>,
}

impl Clk {
    /// At `TIM3`'s update: a pending switch takes effect, `SWF` and the source in use in `SR`.
    fn switch(&mut self) {
        if let Some((src, div)) = self.pending.take() {
            (self.src, self.div) = (src, div);
            let source = if src == 1 { mhz120() } else { mhz48() };
            let k = NonZeroU64::new(u64::from(div) + 1).expect("a divider");
            let clock = Digital::clock(source.divided(k, CycleAt::new(0)));
            self.clock.set(0, clock);
            self.sr |= 1 | src << 1;
        }
    }
}

/// The bench's state: `TIM0`, `TIM1`, `TIM3`, and the clock block.
#[derive(Clone, Debug, PartialEq)]
struct Sig {
    tim0: Timer,
    tim1: Capture,
    tim3: Timer,
    clk: Clk,
}

/// The outputs of `TIM0`, `TIM3`, and the clock block.
struct Tim0;
impl Producer<Bench> for Tim0 {
    type Outputs = Outputs<Digital, 2>;
    const BASE: Option<u32> = Some(0x0000);
    const OUTPUTS: fn(&mut Sig) -> &mut Self::Outputs = |s| &mut s.tim0.outs;
}

struct Tim3;
impl Producer<Bench> for Tim3 {
    type Outputs = Outputs<Digital, 2>;
    const BASE: Option<u32> = Some(0x3000);
    const OUTPUTS: fn(&mut Sig) -> &mut Self::Outputs = |s| &mut s.tim3.outs;
}

struct Block;
impl Producer<Bench> for Block {
    type Outputs = Outputs<Digital, 1>;
    const BASE: Option<u32> = Some(0x8000);
    const OUTPUTS: fn(&mut Sig) -> &mut Self::Outputs = |s| &mut s.clk.clock;
}

/// The connections: `TIM0`'s update into the clock block, its output into `TIM1`; `TIM3`'s update into the clock
/// block; the bus clock into `TIM0`.
struct Tim0Update;
impl Connect<Bench> for Tim0Update {
    type Value = Digital;
    type From = Tim0;
    const LINE: usize = UPDATE;
    const TO: Option<u32> = Some(0x8000);
    const INPUT: fn(&mut Sig) -> &mut Input<Digital> = |s| &mut s.clk.tim0;
    const REACTION: fn(&mut Sig, &mut View<'_>, Change<Digital>) = |s, _, _| {
        if s.clk.sr & 1 != 0 && s.tim0.bus {
            s.clk.sr |= 0x100;
        }
    };
}

struct Tim0Output;
impl Connect<Bench> for Tim0Output {
    type Value = Digital;
    type From = Tim0;
    const LINE: usize = OUT;
    const TO: Option<u32> = Some(0x1000);
    const INPUT: fn(&mut Sig) -> &mut Input<Digital> = |s| &mut s.tim1.input;
    const REACTION: fn(&mut Sig, &mut View<'_>, Change<Digital>) = |s, _, _| {
        if s.tim1.on {
            if s.tim1.n == 32 {
                s.tim1.sr |= 0x100;
            } else {
                s.tim1.n += 1;
            }
        }
    };
}

struct Tim3Update;
impl Connect<Bench> for Tim3Update {
    type Value = Digital;
    type From = Tim3;
    const LINE: usize = UPDATE;
    const TO: Option<u32> = Some(0x8000);
    const INPUT: fn(&mut Sig) -> &mut Input<Digital> = |s| &mut s.clk.tim3;
    const REACTION: fn(&mut Sig, &mut View<'_>, Change<Digital>) = |s, _, _| s.clk.switch();
}

struct BusClock;
impl Connect<Bench> for BusClock {
    type Value = Digital;
    type From = Block;
    const LINE: usize = 0;
    const TO: Option<u32> = Some(0x0000);
    const INPUT: fn(&mut Sig) -> &mut Input<Digital> = |s| &mut s.tim0.clock;
    const REACTION: fn(&mut Sig, &mut View<'_>, Change<Digital>) =
        |s, view, change| s.tim0.clocked(view, change);
}

/// The bench chip.
struct Bench;

impl Chip for Bench {
    type State = Sig;
    const TARGETS: &'static [Target<Sig>] = &[
        Target {
            base: 0x0000,
            shape: Shape::of::<Regs>(),
            read: |s, _, access| {
                Ok(
                    u32::try_from(s.tim0.count(access.instant().into()) % (s.tim0.arr + 1))
                        .unwrap_or(0),
                )
            },
            write: |s, view, access, value| {
                s.tim0.write(view, access, value);
                Ok(())
            },
        },
        Target {
            base: 0x1000,
            shape: Shape::of::<Regs>(),
            read: |s, _, access| {
                Ok(match access.offset() {
                    0x10 => core::mem::take(&mut s.tim1.sr),
                    _ => s.tim1.n,
                })
            },
            write: |s, _, _, value| {
                s.tim1.on = value >> 4 & 3 == 2;
                Ok(())
            },
        },
        Target {
            base: 0x3000,
            shape: Shape::of::<Regs>(),
            read: |s, _, access| {
                Ok(u32::try_from(s.tim3.count(access.instant().into())).unwrap_or(0))
            },
            write: |s, view, access, value| {
                s.tim3.write(view, access, value);
                Ok(())
            },
        },
        Target {
            base: 0x8000,
            shape: Shape::of::<Regs>(),
            read: |s, _, _| Ok(core::mem::take(&mut s.clk.sr)),
            write: |s, _, access, value| {
                let (src, div) = (s.clk.src, s.clk.div);
                s.clk.pending = Some(match access.offset() {
                    0 => (value, div),
                    _ => (src, value),
                });
                Ok(())
            },
        },
    ];
    const CONNECTIONS: &'static [Connection<Self>] = &[
        Connection::of::<Tim0Update>(),
        Connection::of::<Tim0Output>(),
        Connection::of::<Tim3Update>(),
        Connection::of::<BusClock>(),
    ];
    const MODELS: &'static [Model<Sig>] = &[
        Model {
            target: 0x0000,
            wake: |s, view, at| s.tim0.wake(view, at),
        },
        Model {
            target: 0x3000,
            wake: |s, view, at| s.tim3.wake(view, at),
        },
    ];
}

/// The bench at reset.
fn sig() -> Bus<Bench> {
    Bus::new(Sig {
        tim0: Timer::new(),
        tim1: Capture {
            on: false,
            n: 0,
            sr: 0,
            input: Input::new(Digital::LOW),
        },
        tim3: Timer::new(),
        clk: Clk {
            pending: None,
            src: 0,
            div: 0,
            sr: 0,
            clock: Outputs::new([Digital::clock(mhz48())]),
            tim3: Input::new(Digital::LOW),
            tim0: Input::new(Digital::LOW),
        },
    })
}

/// `@t W addr v` and `@t R addr` of a case.
fn w(bus: &mut Bus<Bench>, t: u64, addr: u32, value: u32) {
    bus.write(word(addr), value, || cycle(t)).expect("taken");
}

fn r(bus: &mut Bus<Bench>, t: u64, addr: u32) -> u32 {
    bus.read(word(addr), || cycle(t)).expect("taken").0
}

/// "a switch": `@0 W TIM0.CTRL 7`, `@0 W TIM3.ARR 99`, `@0 W TIM3.CTRL 1`, `@50 W CLK.SRC 1`, `@99 R CLK.SR`,
/// `@100 R CLK.SR`, `@200 R TIM0.CNT`: 0, 3, 105 (30 ticks at 48 MHz to 100, 75 at 120 MHz after).
#[test]
fn sigbench_s_switch_gives_its_table_s_values() {
    let mut bus = sig();
    w(&mut bus, 0, 0x0000, 7);
    w(&mut bus, 0, 0x3008, 99);
    w(&mut bus, 0, 0x3000, 1);
    w(&mut bus, 50, 0x8000, 1);
    let reads = [
        r(&mut bus, 99, 0x8008),
        r(&mut bus, 100, 0x8008),
        r(&mut bus, 200, 0x000C),
    ];
    assert_eq!(reads, [0, 3, 105]);
}

/// "a bus timer's update under `SWF`": `@0 W TIM0.ARR 29`, `@0 W TIM0.CTRL 7`, `@0 W TIM3.ARR 49`, `@0 W TIM3.CTRL 1`,
/// `@0 W CLK.DIV 0`, `@100 R CLK.SR`: `0x101` (the switch at 50, `TIM0`'s update at 100).
#[test]
fn sigbench_s_bus_timer_update_under_swf_gives_its_table_s_value() {
    let mut bus = sig();
    w(&mut bus, 0, 0x0008, 29);
    w(&mut bus, 0, 0x0000, 7);
    w(&mut bus, 0, 0x3008, 49);
    w(&mut bus, 0, 0x3000, 1);
    w(&mut bus, 0, 0x8004, 0);
    assert_eq!(r(&mut bus, 100, 0x8008), 0x101);
}

/// "a full capture FIFO": `@0 W TIM1.CTRL 0x21`, `@0 W TIM0.ARR 9`, `@0 W TIM0.CCR 5`, `@0 W TIM0.CTRL 1`,
/// `@155 R TIM1.SR`, `@155 R TIM1.CAPN`, `@160 R TIM1.SR`, `@160 R TIM1.CAPN`: 0, 32, `0x100`, 32 (an edge every 5
/// cycles from 0: the 33rd at 160).
#[test]
fn sigbench_s_full_capture_fifo_gives_its_table_s_values() {
    let mut bus = sig();
    w(&mut bus, 0, 0x1000, 0x21);
    w(&mut bus, 0, 0x0008, 9);
    w(&mut bus, 0, 0x0018, 5);
    w(&mut bus, 0, 0x0000, 1);
    let reads = [
        r(&mut bus, 155, 0x1010),
        r(&mut bus, 155, 0x1020),
        r(&mut bus, 160, 0x1010),
        r(&mut bus, 160, 0x1020),
    ];
    assert_eq!(reads, [0, 32, 0x100, 32]);
}
