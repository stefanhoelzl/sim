# Feature 5's API drafts: the agenda, the timed filters, and the run loop

Status: drafts for the human, word for word, of [feature 5's note](agenda.md), with the design read's changes
(2026-12-13). The examples are doctests, which the
author makes compile without changing their claims. The public API is marked; the rest are temporary crate interfaces
until the public API for building machines, as `Target` is.

## Public API

### `sim::signal::Edges`
In `crates/sim/src/signal.rs`, beside `Input`; the module's text changes as [its draft](#simsignals-module-text) says.

```rust
/// The edges of a clock input counted from a start, across the clock's changes: how a consumer of a clock wakes at
/// edge `n` of the count ([`Edges::at`]) or every `k` edges ([`Edges::every`]), through its slot in the chip's agenda.
///
/// The count is of the edges whose instants lie after the start. A change of the clock at `c` ([`Edges::change`])
/// keeps the edges counted at or before `c` on the clock before it, and counts the edges after `c` on the clock after
/// it, on that clock's own grid: a timer on a switched clock counts the old clock's edges up to the switch and the new
/// one's after it. An instant is its edge's instant, the exact value rounded up ([`Clock`](crate::time::Clock)). A
/// change divides once; the instant of an edge of the count multiplies.
///
/// ```
/// use core::num::NonZeroU64;
/// use sim::signal::{Change, Edges};
/// use sim::time::{Clock, Freq, Instant};
///
/// let ps = Instant::from_ps;
/// let mhz48 = Clock::new(Freq::from_hz(48_000_000)?, ps(0));
/// // A timer started at 1 000 ps on 48 MHz, an edge every 20 833 1/3 ps from 0: its first edge at 20 834 ps.
/// let mut edges = Edges::new(mhz48, ps(1_000));
/// assert_eq!((edges.at(1), edges.at(3)), (Some(ps(20_834)), Some(ps(62_500))));
/// assert_eq!((edges.count(ps(62_499)), edges.count(ps(62_500))), (2, 3));
/// // Every 2 edges: the first after 41 667 ps whose number is even, edge 4.
/// let two = NonZeroU64::new(2).ok_or("2 is not 0")?;
/// assert_eq!(edges.every(two, ps(41_667)), Some(ps(83_334)));
/// // At 50 000 ps the clock switches to 120 MHz, an edge every 8 333 1/3 ps from 0: two edges counted on 48 MHz, then
/// // 120 MHz's after 50 000 ps, its edge 6 at 50 000 ps not among them.
/// let mhz120 = Clock::new(Freq::from_hz(120_000_000)?, ps(0));
/// edges.change(Change { at: ps(50_000), before: mhz48, after: mhz120 });
/// assert_eq!((edges.count(ps(50_000)), edges.at(2), edges.at(3)), (2, None, Some(ps(58_334))));
/// assert_eq!(edges.every(two, ps(50_000)), Some(ps(66_667)));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Edges { /* private: the clock since the last change, its first edge after it, and the edges counted */ }

impl Edges {
    /// The edges of `clock` after `start`, none counted.
    #[must_use]
    pub fn new(clock: Clock, start: Instant) -> Self;

    /// The edges counted whose instants lie at or before `t`, a `t` at or after the last change: the count keeps no
    /// edge from before it. A debug build panics for a `t` before it.
    #[must_use]
    pub fn count(&self, t: Instant) -> u64;

    /// The instant of edge `n` of the count, the `n`-th edge after the start: at edge `n`. `None` for an edge counted
    /// at or before the last change, edge 0 among them, or past the last instant.
    #[must_use]
    pub fn at(&self, n: u64) -> Option<Instant>;

    /// The instant of the first edge after `t` whose number in the count is a multiple of `k`: every `k` edges. `None`
    /// past the last instant.
    #[must_use]
    pub fn every(&self, k: NonZeroU64, t: Instant) -> Option<Instant>;

    /// The clock changed as `change` says: the edges at or before its instant stay counted on the clock before it,
    /// and the count goes on with the edges of the clock after it whose instants lie after it.
    pub fn change(&mut self, change: Change<Clock>);
}
```

### `CortexM::run_until`
In `crates/sim-model-cortex-m/src/lib.rs:195-199`, the text in place of today's; the signature stays.

```rust
/// Runs the core and the chip's models until `t`: returns the instant it reached, the edge of its cycle count at or
/// after `t` (the overshoot of the last instruction), or `t` for a stopped core, also one that stops in this run. A
/// sleeping core spends the time and stays asleep.
///
/// Every model of the chip due at or before the core's now wakes, at its instant, before the core's instructions at
/// it; then the core runs to the head of the chip's agenda, the earliest wake-up of its models, the first instruction
/// that starts at or after the head not included, and again. So a model's event at an instant is visible to the
/// core's accesses at it: an access whose callback finds a model due at or before its instant wakes it first. An
/// access whose callback moves a wake-up before the run's end, or changes an input of the core, ends the run at the
/// boundary after its instruction, the loaded pc for one that loads the pc, and the core runs on from there. A run is
/// on the clock the core's clock input holds when it starts; on another clock than the last run's, its first cycle is
/// that clock's first edge at or after the run's start, so a clock changed during a run switches the core at the
/// boundary after the access that changed it. When it returns, every model due at or before the core's now has
/// woken.
///
/// ```
/// use sim::memory::{Access, Bus, BusFault, CallbackRange, Chip, MemoryView, Model, Shape, Target, View, Width};
/// use sim::signal::Input;
/// use sim::time::{Clock, Freq, Instant, SimDuration};
/// use sim_engine::Translator;
/// use sim_model_bench::memory::Flash;
/// use sim_model_cortex_m::{CortexM, CortexMChip, CortexMConfig};
///
/// /// A one-shot timer: a write of its first word arms it that many picoseconds later; its second word counts firings.
/// #[derive(Clone, Debug, PartialEq)]
/// struct OneShot;
///
/// impl MemoryView for OneShot {
///     const SIZE: u32 = 8;
///     const BACKED: u32 = 8;
///     const RANGES: &'static [CallbackRange] = &[CallbackRange { start: 0, end: 4, read: false, write: true }];
///
///     fn read(&mut self, _: &mut View<'_>, _: usize, _: Access) -> Result<u32, BusFault> {
///         Err(BusFault::new())
///     }
///
///     fn write(&mut self, view: &mut View<'_>, _: usize, access: Access, value: u32) -> Result<(), BusFault> {
///         view.wake_at(Some(access.instant() + SimDuration::from_ps(u64::from(value))));
///         Ok(())
///     }
/// }
///
/// #[derive(Clone, Debug, PartialEq)]
/// struct Board {
///     flash: Flash<20>,
///     timer: OneShot,
///     clock: Input<Clock>,
/// }
///
/// impl Chip for Board {
///     type State = Self;
///     const TARGETS: &'static [Target<Self>] = &[
///         Target {
///             base: 0,
///             shape: Shape::of::<Flash<20>>(),
///             read: |b, view, access| sim::memory::read(&mut b.flash, view, access),
///             write: |b, view, access, value| sim::memory::write(&mut b.flash, view, access, value),
///         },
///         Target {
///             base: 0x4000_0000,
///             shape: Shape::of::<OneShot>(),
///             read: |b, view, access| sim::memory::read(&mut b.timer, view, access),
///             write: |b, view, access, value| sim::memory::write(&mut b.timer, view, access, value),
///         },
///     ];
///     // The wake-up: one more firing in the second word.
///     const MODELS: &'static [Model<Self>] = &[Model {
///         target: Some(0x4000_0000),
///         wake: |_, view, _| {
///             let fired = view.load(4, Width::W32).unwrap_or(0);
///             let _ = view.store(4, Width::W32, fired + 1);
///         },
///     }];
/// }
///
/// impl CortexMChip for Board {
///     const CLOCK: fn(&Self) -> &Input<Clock> = |b| &b.clock;
/// }
///
/// // The vector table, then at 8: movs r0, #100; ldr r1, [pc, #4]; str r0, [r1]; b .; the timer's address.
/// let mut flash: Vec<u8> = [0x400_u32, 9].iter().flat_map(|w| w.to_le_bytes()).collect();
/// flash.extend([0x2064_u16, 0x4901, 0x6008, 0xE7FE].iter().flat_map(|h| h.to_le_bytes()));
/// flash.extend(0x4000_0000_u32.to_le_bytes());
/// let clock = Input::new(Clock::new(Freq::from_hz(160_000_000)?, Instant::from_ps(0)));
/// let mut bus = Bus::<Board>::new(Board { flash: Flash, timer: OneShot, clock });
/// bus.view_mut(0).ok_or("the flash has a view")?.copy_from_slice(&flash);
/// let mut core = CortexM::new(CortexMConfig { vtor: 0, halting_debug: true }, bus, Translator::new()?);
/// // The store arms the timer 100 ps after it; the core loops on, and the timer fires once, at its instant.
/// core.run_until(Instant::from_ps(1_000_000));
/// assert_eq!((core.bus().fetch(0x4000_0004, Width::W32), core.bus().head()), (Ok(1), None));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
```

### `Progress::cycles`
In `crates/sim/src/budget.rs:20-24`, the field's text:

```rust
    /// The cycles the code spent: at least the budget's, by the rest of the last instruction, where the core runs on
    /// and no access ended the run early; those through the instruction of the access that ended it, where one did
    /// ([`Bus::ENDS_RUNS`](crate::memory::Bus::ENDS_RUNS)); what it ran, where it stopped.
```

### `CoreState::Running`
In `crates/sim/src/budget.rs:31`, the variant's text:

```rust
    /// It runs on: the run spent its budget, also where the core sleeps, or an access ended it early
    /// ([`Progress::cycles`]).
```

### `Translator::run`
In `crates/sim-engine/src/lib.rs:392-396`, the text in place of today's; the signature stays.

```rust
    /// Runs `core` from its pc with `budget`: until its cycles are spent, at the first instruction boundary at or after
    /// them, the core then running, also where it sleeps, which spends them; until an access ends the run early, at the
    /// boundary after its instruction, the exception's entry where the instruction faulted, the core running
    /// ([`Bus::ENDS_RUNS`](sim::memory::Bus::ENDS_RUNS)); or until the core stops, as its ISA answers
    /// ([`Translate::execution`]), at its start too. Each access gets the instant of its instruction's first cycle, the
    /// budget's clock's edge of the cycles the run spent before it. A core that holds another key of its code than the
    /// cache flushes the cache first.
```

### `sim::signal`'s module text
In `crates/sim/src/signal.rs:6-7`, a producer's operations, in place of "a bus callback, or its reaction to a change of
one of its inputs.":

```rust
//! operations: a bus callback, its wake-up at the instant of its slot in the chip's agenda
//! ([`Model`](crate::memory::Model)), or its reaction to a change of one of its inputs.
```

And one sentence after the first paragraph: "A consumer of a clock counts its edges with [`Edges`], and wakes at them
through its slot in the chip's agenda."

### run-interface.md
In `specs/planned/exceptions/run-interface.md:101-102`, the sentence in place of "A run that ends `Running` spent the
budget and the rest of its last instruction; one that ends `Stopped` spent what it ran.":

> A run that ends `Running` spent the budget and the rest of its last instruction, or, where an access ended it
> early, the cycles through that access's instruction (connections feature 5, 2026-12-13); one that ends `Stopped`
> spent what it ran.

### `Clock::edges_before`, not built
Not built ([Decisions](agenda.md#decisions), 9). The draft, in `crates/sim/src/time.rs` beside
`edges_through`:

```rust
    /// The edges after edge 0 whose instants lie before `t`: what a sample at `t` sees.
    #[must_use]
    pub fn edges_before(self, t: Instant) -> CycleCount;
```

## Crate interfaces

### `Model` and `Chip::MODELS`
In `crates/sim/src/memory.rs`, beside `Target`; `Chip` gains its item after `CONNECTIONS`.

```rust
/// A model of a chip with a slot in the chip's agenda: the instant of its next wake-up, which its operations set
/// through the view they get ([`View::wake_at`]), and its wake-up at that instant.
///
/// The model merges its own timers into its one slot, and handles everything due when it wakes. Its callbacks, its
/// reactions, and its wake-up get views that hold its slot: a callback of `target`, a reaction of a connection whose
/// `TO` is `target`, and its wake-up, which gets the view of `target`'s bytes. The slot is empty when the wake-up
/// starts and at [`Bus::new`]. A temporary crate interface, until the public API for building machines.
///
/// ```
/// use sim::memory::{Access, Bus, BusFault, CallbackRange, Chip, MemoryView, Model, Shape, Target, Transfer, View, Width};
/// use sim::time::{Instant, SimDuration};
///
/// /// A one-shot timer: a write of its first word arms it that many picoseconds later; its second word counts firings.
/// #[derive(Clone, Debug, PartialEq)]
/// struct OneShot;
///
/// impl MemoryView for OneShot {
///     const SIZE: u32 = 8;
///     const BACKED: u32 = 8;
///     const RANGES: &'static [CallbackRange] = &[CallbackRange { start: 0, end: 4, read: false, write: true }];
///
///     fn read(&mut self, _: &mut View<'_>, _: usize, _: Access) -> Result<u32, BusFault> {
///         Err(BusFault::new())
///     }
///
///     fn write(&mut self, view: &mut View<'_>, _: usize, access: Access, value: u32) -> Result<(), BusFault> {
///         view.wake_at(Some(access.instant() + SimDuration::from_ps(u64::from(value))));
///         Ok(())
///     }
/// }
///
/// /// The wake-up: one more firing in the second word.
/// fn fire(_: &mut OneShot, view: &mut View<'_>, _: Instant) {
///     let fired = view.load(4, Width::W32).unwrap_or(0);
///     let _ = view.store(4, Width::W32, fired + 1);
/// }
///
/// struct Board;
///
/// impl Chip for Board {
///     type State = OneShot;
///     const TARGETS: &'static [Target<OneShot>] = &[Target {
///         base: 0x100,
///         shape: Shape::of::<OneShot>(),
///         read: sim::memory::read,
///         write: sim::memory::write,
///     }];
///     const MODELS: &'static [Model<OneShot>] = &[Model { target: Some(0x100), wake: fire }];
/// }
///
/// let mut bus = Bus::<Board>::new(OneShot);
/// let (word, ps) = (Transfer::new(0x100, Width::W32).ok_or("aligned")?, Instant::from_ps);
/// bus.write(word, 500, || ps(1_000))?;
/// assert_eq!(bus.head(), Some(ps(1_500)));
/// // A wake-up due at 1 500 ps runs once the instant is reached: before the accesses at 1 500 ps.
/// bus.wake(ps(1_499));
/// assert_eq!(bus.fetch(0x104, Width::W32), Ok(0));
/// bus.wake(ps(1_500));
/// assert_eq!((bus.fetch(0x104, Width::W32), bus.head(), bus.now()), (Ok(1), None, ps(1_500)));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
pub struct Model<S> {
    /// The base of the model's target in [`Chip::TARGETS`], whose views hold its slot; `None` for a model with no
    /// target, whose wake-up alone sets its slot, with a view of no bytes.
    pub target: Option<u32>,
    /// The wake-up at the slot's instant, with the view of the target's bytes.
    pub wake: fn(&mut S, &mut View<'_>, Instant),
}

pub trait Chip: 'static {
    // ...
    /// The chip's models that have a slot in its agenda, none by default. A model whose `target` no target has, two
    /// models of one target, or more than [`MAX_TARGETS`] models don't compile.
    const MODELS: &'static [Model<Self::State>] = &[];
}
```

`Model` implements `Clone`, `Copy`, and `Debug` by hand, as `Connection` does.

### `View::wake` and `View::wake_at`
In `crates/sim/src/memory/view.rs`; a view made by `View::of` holds no slot, one made by `View::with_wake` the test's.

```rust
    /// The instant of the next wake-up of the view's model, its slot in the chip's agenda; `None` where it has none,
    /// or where the view holds no slot.
    #[must_use]
    pub fn wake(&self) -> Option<Instant>;

    /// Sets the slot of the view's model to `at`, an instant at or after the operation's, or empties it: the model
    /// wakes at `at`, before the core's accesses at it; a wake-up sets a later instant than its own. A slot moved
    /// before the end of the core's run ends that run at the boundary after the access's instruction. A view that
    /// holds no slot keeps nothing, and a debug build panics: the model is missing from [`Chip::MODELS`].
    pub fn wake_at(&mut self, at: Option<Instant>);

    /// The view of `bytes` whose slot is `wake`, for a model's tests: what the bus hands a callback of a model with a
    /// slot, so that the test sees the instants the model sets.
    pub fn with_wake(bytes: &'a mut [u8], wake: &'a mut Option<Instant>) -> Self;
```

### `Bus`
In `crates/sim/src/memory.rs`, beside `Bus::now`:

```rust
    /// Whether an access may end the core's run early: the chip has a model ([`Chip::MODELS`]) or a connection to a
    /// consumer with no target, the core. Where not, no leaf, helper, or block tests for it.
    pub const ENDS_RUNS: bool;

    /// The head of the agenda: the earliest slot of the chip's models; `None` where every slot is empty.
    #[must_use]
    pub fn head(&self) -> Option<Instant>;

    /// Wakes every model due at or before `through`, in the order of their instants: the models due at one instant
    /// wake in the list's order, each with its slot emptied first, and then the bus delivers along the connections
    /// from all of them, in waves, at that instant, its now. The record ([`Bus::changed`]) holds every byte they
    /// stored. A wake-up at `w` sets its own slot after `w` or empties it; a debug build panics otherwise.
    pub fn wake(&mut self, through: Instant);

    /// Sets the end of the core's next run and clears the end an access reported: an operation that moves a slot
    /// before `end`, or changes an input of the core, ends the run ([`Change::ends_run`]). At [`Bus::new`] the end is
    /// [`Instant::MAX`].
    pub fn end_run_at(&mut self, end: Instant);

    /// Whether an operation ended the core's run since the last [`Bus::end_run_at`] or call of this, which clears
    /// it: what a faulted access's helper reads, whose answer carries no [`Change`].
    pub fn take_end(&mut self) -> bool;
```

`Change` gains `ends_run(self) -> bool`, the third bit of `Packed` or a value of its own as the spike's report names
([agenda.md](agenda.md#the-spike)); `Bus`'s `Clone` includes the agenda and the end, and its `PartialEq` the agenda's
slots, not the run's end and its flag, which are run state, not chip state ([agenda.md](agenda.md#decisions), 21).

### `Core::wake`
In `crates/sim-engine/src/lib.rs`, beside `Core::bus_mut`:

```rust
    /// Wakes the models of the core's chip due at or before `through` ([`Bus::wake`]) and sets the end of its next run
    /// to the earlier of the agenda's head after it and `t` ([`Bus::end_run_at`]), which it returns. Where a wake-up
    /// stored into code the core translated, the core takes a fresh key, as a store of its own does; it keeps what it
    /// translated otherwise.
    pub fn wake(&mut self, through: Instant, t: Instant) -> Instant;
```

### The exit
`ExitReason::Ended` in `crates/sim/src/exec/block.rs`: "An access ended the run: the run left at the next instruction,
the boundary's word in the context, from which [`Translate::stopped`] completes the state; the engine ends the run."
`Layout` gains `ends_runs: bool`, [`Bus::ENDS_RUNS`] of the chip, as it has `reads_change`; the helpers' result a bit
beside `SLOW_FAULT`, which leads into the instruction's cold copy; the context a word `ended`, which `execute` clears
at each entry and the helpers' fault arms set from [`Bus::take_end`], and after which `Engine::ended` ends the run at
a `Fault` exit.
