# Timelines

Crates: `sim-periph`, `sim-regs-macro`, `sim-time`, `sim-machine`, `sim-periph-stm32`, `sim-periph-generic`,
`sim-cortex-m`
Read first: [ports](ports.md), [time model](time-model.md), [laziness](laziness.md),
[peripheral model](peripheral-model.md)

A model keeps time-dependent state as a description of how its values change over time, a timeline, not as a
value it updates. A counter register is a counter over a clock, a flag set by its wraps is a latch over the counter,
and an interrupt line is the latch mapped to a level. The framework evaluates a timeline at the instant it needs:
a register read at the read's instant, an output at its next change, a trigger at the instant its timeline
changes. No model code runs at a change nobody observes, and a model never reads the current instant. The API for
model authors is the reference page [time](../../docs/reference/model/time.md); this page states how the framework
builds it.

```text
 cells (State, Stamp, field cells, inputs) ──► views (&self)
   │                                              │ a form: Clock, Counter, Latch
   │                                              ▼
   │                                 #[continuous] accessor ──► Anchored<T>: Timeline + Seek
   │                                              │
   ├─► read method ──► value at the read, expiry ◄┤
   ├─► value output ──► value now, next change ◄──┤ ──► the slot's timer queue
   └─► #[on(timeline)] ──► next change ◄──────────┘     │ at the instant: the value is delivered,
                                                        ▼ or the trigger's action runs
```

The picture shows how cells become timelines: views build forms from the cells, the `#[continuous]` accessor
anchors them, and read methods, value outputs, and triggers evaluate the anchored values, each with its next change
in the slot's timer queue.

## Concepts
- **Timeline** (`Timeline`): a value over time with two questions, `value_at(t)` and `next_change(t)`, the first
  instant after `t` at which the value may change (`None`: never). A reported change at which the value stays the
  same is valid; the framework compares the values before it fires a trigger or delivers an output.
- **Seek timeline** (`Seek`): a timeline that also finds a value ahead of time, `seek_from(t, v)`. The counter
  queries `wraps()`, `reaches(v)`, and `below(v)` are seek timelines, and so is a `Step`.
- **Form**: a `Clock`, `Counter`, or `Latch` built by an expression, such as `Clock::root().divide(62_500)`. A form
  composes but has no count, so it isn't a timeline. A clock form holds a ratio to the root clock and up to two
  pairs of a gate and a prescaler after it; a counter form holds its clock, its wrap value, its direction, and its
  width (`Counter::on(clock).wrap(top)`, 32 bits by default).
- **Anchored value** (`Anchored<T>`): a form with the anchor the framework gives it, the count and phase where the
  current form began. Only an anchored clock, counter, or latch is a `Timeline`; its `Deref` gives its form, so an
  operation on it, such as `self.kernel_clock.gate(..)`, starts a form whose source continues the anchored
  edges. `Anchored<Clock>` also gives its current rate as an exact `Freq` (`freq()`, none while stopped).
- **`#[continuous]` method**: `#[continuous] fn cnt(&self) -> Counter` returns a form whose shape changes at run
  time. `#[model]` generates the accessor `cnt(&self) -> Anchored<Counter>` and the handle `cnt_mut()` for
  `load(v)` on a counter and `restart()` on a clock. The anchors live in framework cells of the model.
  `Continuous` is the trait of what a continuation
  carries: an anchored value for a clock or counter, the set instant for a latch.
- **Stamp** (`Stamp`): a cell of the instant of an event, with no `DerefMut`; an action writes it with `record()`,
  `record_after(d)`, or `record_after_edges(&clock, n)`. It keeps the event's place in the order of its instant:
  the bus accesses first, then the hardware actions; the framework's bookkeeping runs at the last numbered place
  and numbers nothing ([instants](instants.md#the-order-of-actions-in-one-instant)).
- **Step** (`Step`): a timeline from known changes: `Step::now(v)`, `.then_at(instant, w)`,
  `.then_at_count(clock, count, w)`, and `Step::events(&stamp)`. `left()` and `right()` of `TimelineExt` join two
  timelines of one value type as an `Either`; `map` and `zip` build a timeline from others.
- **Latch** (`Latch`): a flag set by a `LatchSource` (a rise of a seek timeline of `bool`, a wrap, a stamp's
  event, or `either` of two sources) since the clear recorded in a `Stamp`. A latch is always the result of a
  `#[continuous]` method, so it stays set across each re-anchor of its source.
- **`fx.value`**: how an action asks for a value at its instant: `fx.value(&timeline)`, with `fx: &mut Effects`,
  a parameter of reactions, trigger actions, `#[catch_up]` methods, and the read and write methods.
  A `#[catch_up]` method of a deferred writer also has its `CatchUpRequest`.
- **Expiry**: the instant until which a result holds. `fx.value(&timeline)` records the timeline's next change
  as the expiry of the evaluation it runs in, and a memo with an expiry goes red when its instant comes.
- **Trigger**: `#[on(<timeline>[, when = <guard>])]` on a method runs it at each change of the timeline while the
  guard holds; the action takes `&mut self` and optionally `fx`, `change: &Change<T>`, and, in the models that
  master the bus, `bus`.

## How it works

### Values in handlers and the expiry
An action reads time only through `fx.value`, with the one exception that
[peripheral model](peripheral-model.md#actions-and-what-they-take) names. The framework sets the recorder's instant
(`sim_types::track`) at each entry that runs model code, an operation of the instance, a pure read, or a peek, and
`fx` reads it there.
`fx.value(&tl)` calls `track::expire` with `tl.next_change(now)`: each open frame and walk keeps the earliest
expiry recorded in it, and at its close the expiry folds into the level it opened over, so a result that used an
inner result expires with it. A memo stores the expiry beside its read set and turns red at that instant, so a
memo that read a timeline needs no event at the change: it recomputes at its next use after it.

The core's resume point ([the core boundary](core-machine.md#the-core-boundary)) and GPDMA's beat engine are the
product users of the hidden `fx.instant()`, a read of the instant that names no
timeline and so gives no expiry: a memo that reads it turns direct ([memos](peripheral-model.md#memos)). Test-only
models in the framework's and the machine's tests also read it, a bus master or a logging model that needs its
access instant. The gate check `hidden-seams` (statement 7) holds the list of the files that may call it and fails
at a call in any other file, and at a listed file without a call.

### Read methods that return timelines
A read method of a field or a register may return `impl Timeline<Value = V>` instead of a value, for example TIM's
`#[read(SR.UIF)] fn uif(&self) -> impl Timeline<Value = bool>`. The generated dispatch evaluates it at the read's
instant in the memo's frame, so the memo stores the response and the expiry, and the next reads
before the expiry answer from the memo without a call. A `&self` method of a single register may return an
`Anchored<Counter>` (TIM's `CNT`), which the dispatch serves from a formula slot
([register DSL](register-dsl.md#register-methods)).

### Triggers on timelines
`#[model]` turns the expression of `#[on(..)]` and its guard into hidden views of the model, each a memo. At the
commit of an instant `t`, the framework evaluates each trigger with a red memo (a cell its guard or its timeline
read changed, or its scheduled instant came): while the guard is false the framework schedules nothing; else the
trigger's entry in the slot's timer queue moves to `next_change(t)`. A free-running counter without a trigger on it
costs nothing per wrap.

The first operation of a slot at an instant `s` opens the instant: it takes the entries due at `s` and decides each
on the state before `s`, before any action of `s` changes it. An entry whose value changes at `s`
(`value_at(s - 1 ps)` differs from `value_at(s)`) stays decided; any other moves to its next change and runs
nothing. The decided actions then run at their place in the order of the instant, on the current state, so a bus
write at `s` that re-anchors the trigger's counter doesn't cancel a change of the form that ran up to `s`. A
filtered trigger's action runs only where its filter passes the change from `value_at(s - 1 ps)` to `value_at(s)` on
the current state, also where its entry runs after `s`
([ports](../../docs/reference/model/ports.md#watch-guards-and-filters)).

A change at `t` that an action of `t` itself causes, such as a `Step::events` over a stamp recorded for `t`, has no
entry yet. Nothing fires at `Instant::ZERO`, which has no instant before it: the values there are the start state.
Every action at 0 belongs to it, so a `Step::events` over a stamp recorded for 0, a latch set at 0, or a step that
turns true at 0 (a `then_at(Instant::ZERO, ..)`) runs no trigger there. At any
later instant `t`, a trigger on a timeline that an earlier action of the instant changes at that instant runs once,
after that action, in the single pass of `t` ([instants](instants.md)); a trigger runs at most once per instant. A
load, a restart, or a continuation makes no change at its own instant, so a
counter load starts no trigger.

### Timeline outputs
A value output may return `impl Timeline<Value = V>`. After an action, the refresh evaluates each red consumed
output at the instant: its value goes to the output's last value, and the framework
schedules its next change in the timer queue like a trigger's. At that instant the framework delivers the value
without calling the model, if it differs from the value delivered before. An unconsumed output is never evaluated.

### Anchors and continuation
The anchor cells hold one cell per `#[continuous]` method with the carried part of its last result, and the
instant's queued loads and restarts. The accessor is pure: it evaluates the method's form in the caller's frame
and continues it from the stored part, so a reader records every cell the accessor reads and goes red when one
changes. Only the commit writes the anchors: when a cell a `#[continuous]` method read changed at `t`, the commit
recomputes the form and continues it from the previous value at `t`, then applies the loads and restarts, in the
order of their actions. A `PSC` change, a `CEN` write, or a mux switch thus never makes a count jump, and an
explicit `load` wins over a continuation in the same instant. A latch over a counter re-anchored at `t` counts the
step the counter's old motion took at `t`, because the anchor keeps that step; whether the step sets the latch comes
from the source built from the cells after `t`'s accesses, so a write at a wrap's instant decides that wrap's set.
The recomputed latch keeps every set before the hardware's place at `t`.

A counting clock, `Clock::counting(&input, predicate)`, has no edges ahead: its form holds what the evaluation read
of the input, and the commit at `t` that recomputes it after a change of the input counts the change's edges
against the value before, one per passing change or one per new item of a stream. Those edges come at `t`, so the
anchor keeps how many of its count came at its own instant, and which `#[continuous]` method anchored it. A form
whose source is that anchored clock, or a counter on it, takes them at `t` when its source before was the same
clock (the same method) with a count within them, and feeds them through its gates and prescalers; a second
recompute in the same instant finds them counted. A mux that switches to the clock at `t` takes none of them: they
came before it followed the clock. A mux that leaves the clock at `t` takes them through the old arm, as it takes a
grid clock's edge at `t`: a delivery with a reaction is two operations, the delivery and then the reaction, and
between them the model's red `#[continuous]` methods store their continuation at the delivery, so a mux or a gate
the reaction moves, in a method of its own or inline in a counter's form, has counted the old arm's step. A trigger
that runs at `t` ahead of the first sampling of `t` takes the delivery and that commit first, so a mux it moves
counts the step through the old arm too. Their memos stay red, and the commit at the quiet point evaluates them
once more from what they stored. A ratio has no grid for such edges: a ratio over a counting clock never ticks.

The framework keeps a memo of each `#[continuous]` method, which the commit records. When an evaluation over the
model starts (a memo's evaluation or the open of an instant), the framework hands the recorder the set of these
memos that are green without an expiry, the served set. An accessor whose method is in that set, and whose read
cells no write touched since the last take of the row, hands out the value the commit stored instead of rebuilding
the clock's or counter's form; for a latch it builds the form, but doesn't continue it. The reader then records
the words the stored value depends on, as if the accessor had evaluated the method, so it goes red at the same
writes. The served path changes no result: the stored value is the one the evaluation would give again.

### One source per clock
A clock output is `#[continuous] pub fn name(&self) -> Clock`. Its anchored clock is the one source of that
clock: the producer computes it, and every consumer holds a copy of the same value, so the producer's counts and its
receivers' counts fall on one grid of edges by construction.

```text
 producer (for example RCC)                          machine
 #[continuous] pub fn ..() -> Clock
   │ commit of clocks: anchors continue
   ▼
 changed, consumed clock ──► (port, Anchored<Clock>) ──► every clock input of its wire
                                                         ├─► a Sampled<Clock>'s sampling
                                                         └─► the run loop's cycle times (CpuClock)
```

The picture shows a clock from its producer to its consumers: the commit of clocks continues the producer's anchor,
and the machine hands the changed clock to every clock input of its wire and to the run loop.

1. Actions change model state in the single pass of the instant; the commit takes their changes.
2. At the commit of clocks, the quiet point of the instant, each touched slot with `#[continuous]` methods commits
   its anchors (`commit_clocks` of the instance) and hands each consumed clock output whose anchored clock changed
   to the machine, once.
3. The machine delivers each handed clock to every clock input of its wire as a framework write of the input's
   cell, so the delivery touches the consumer and its memos that read the input go red. An input that holds the
   clock already takes no delivery. Every input stores its clock before any reaction runs.
4. A `Polled<Clock>` has no reaction. A `Sampled<Clock>` reacts at its sampling, to a change of the clock's form
   only, after the framework continued the consumer's anchored clocks and counters.

A clock input holds `Anchored<Clock>`, not the form: the sealed `Sampleable` maps `Clock` to what its inputs hold,
the value itself for every other value type. The CPU's run loop keeps its cycle times (`CpuClock`) as its fast path
and rebuilds them from the delivered processor clock. A board's oscillators are `FixedClock` models, so they produce
their clocks like any producer; the machine computes no clock. In a `Harness`, `h.clock(port, freq)` delivers a clock
of a frequency to a clock input: a change keeps the count and starts its grid at the change, and a clock turned off
holds its count.

### Snapshots
A snapshot stores the cells, the stamps, and the anchors cells; the framework derives the timer queue from them.
After a restore at `t`, the framework schedules each trigger whose guard holds at its `next_change(t)` and each
consumed output's next change, all strictly after `t`, so a restored run gives the same triggers at the same
instants as the run without the restore ([snapshots](snapshots.md)).

### An example
A counter of a clock input that wraps every 10 edges, a flag set by each wrap, a trigger that clears it at count 5,
and an interrupt line from the flag:

```rust
# use sim_machine::{BuildError, Harness};
# use sim_periph::{Freq, Level, SimDuration};
#[sim_regs_macro::model]
pub mod ticker {
    use sim_periph::time::{Counter, Latch, LatchSource, Stamp, TimelineExt};
    use sim_periph::{Clock, Level, Polled, Timeline};

    /// The ticker's description.
    pub struct Ticker {}

    struct Model {
        pub kernel_clock: Polled<Clock>,
        cleared: Stamp,
    }

    impl Model {
        #[continuous]
        fn cnt(&self) -> Counter {
            Counter::on(*self.kernel_clock).wrap(9)
        }

        #[continuous]
        fn flag(&self) -> Latch<impl LatchSource> {
            Latch::since(self.cnt().wraps(), &self.cleared)
        }

        #[on(self.cnt().reaches(5))]
        fn clear(&mut self) {
            self.cleared.record();
        }

        /// The interrupt line.
        pub fn irq(&self) -> impl Timeline<Value = Level> {
            self.flag().map(Level::from)
        }
    }
}
# fn main() -> Result<(), BuildError> {

let ticker = ticker::Ticker::default();
let (kernel_clock, irq) = (ticker.kernel_clock(), ticker.irq());
let mut h = Harness::default().join(ticker).build()?;
h.clock(&kernel_clock, Freq::hz(100_000_000).ok()); // one edge per 10 ns
let ns = |n| SimDuration::from_ns(n).unwrap_or(SimDuration::ZERO);
h.advance(ns(90));
assert_eq!(h.output(&irq), Level::Low, "no wrap before edge 10");
h.advance(ns(20));
assert_eq!(h.output(&irq), Level::High, "the wrap at edge 10 sets the flag");
h.advance(ns(50));
assert_eq!(h.output(&irq), Level::Low, "count 5 clears it");
# Ok(())
# }
```

## Details and edge cases
- The trigger order: the entries due at one instant run for the slots that master the bus first, then the others,
  each group in slot order; within one model, its reactions and triggers in the source order of their methods, then
  the next changes of its outputs in port order. The key comes from state, so a split run and a restored run give
  the same order ([the order of actions](instants.md#the-order-of-actions-in-one-instant)).
- A gate in front of a prescaler stops it, so the period starts over when the gate opens; a gate behind it only
  hides its edges. A model writes its chain in the hardware's order. A chain longer than a form holds folds its
  extra prescaler into the one before the gate, which changes only the phase across that gate's restart.
- Counting up, a counter value greater than `top` counts on to the top of its width and rolls over to 0; the
  roll-over is no wrap, so `wraps()` changes only where the count passes `top`.
- `record_after_edges` on a stopped clock records `Instant::MAX`, an instant that never comes; `Instant` and
  `SimDuration` operators saturate past their range ([time model](time-model.md)).
- In a clear's own instant, a latch set by hardware (a wrap, a reach, a hardware action) stays set, because it comes
  after every bus access; the clear wins over a set an earlier action of that instant recorded.
- A clock change delivered at `t` takes effect at the commit of clocks, the end of the instant: an access at
  exactly `t` sees the clock before the change, and one at `t` + 1 ps the changed one.
- While the core stays halted, time stands still: no trigger runs and no output changes.

## Guarantees
- A timeline's value and next change depend only on the cells and the anchors, never on host state or on what
  else runs at the instant.
- Split runs and a restore at any instant give the same triggers and deliveries (`sim-periph` `tests/triggers.rs`,
  `src/time/timeline_tests.rs`; `sim-periph-stm32` `src/tim/tests.rs`).
- Every framework timeline keeps the timeline contract (`sim-periph` `tests/props/time.rs`, through
  `check_timeline` and `check_seek`).
- A producer's counts and its receivers' counts fall on one grid: there is one anchored clock, copied, never
  recomputed (`sim-machine` `tests/machine/clock_net.rs`).

## Performance
- A free-running TIM with its interrupt off or its outputs unwired makes no event per wrap; while a trigger's
  guard is false, the framework watches no change of its timeline (`sim-periph-stm32` `src/tim/tests.rs`).
- A memo that read a timeline stays green until its expiry, so a polled counter or flag register answers from the
  memo until the value can change.
- The commit evaluates only the triggers and outputs with a red memo, so a model schedules nothing after a
  handler that wrote nothing they read.

## Invariants not enforced by types
- **`timeline-value-and-next-change-agree`**: for every implementation of `Timeline`, `value_at` and `next_change`
  agree: the value is constant from `t` up to, not including, `next_change(t)`, which is after `t`, and with `None`
  it never changes after `t`; a `Seek` implementation's `seek_from(t, v)` is the first instant at or after `t` with
  the value `v`. Not enforced: the trait is open, so that models can implement their own timelines, and no type
  ties two methods of arbitrary code. Guard: `check_timeline` and `check_seek` of `sim_periph::time::check`
  (feature `check`), unit-tested with broken timelines in `sim-periph` `src/time/check_tests.rs` and run on every
  framework timeline in `tests/props/time.rs`. Exit: every model timeline a composition of framework timelines and
  the trait sealed, a human decision.

The light catch-up of a deferred writer keeps its own exception, **`light-catch-up`**
([instants and nets](instants.md#invariants-not-enforced-by-types)).

## Limits
- A guard reads cells only.
- An anchored clock holds at most 2^32 - 1 edges that came at its own instant: past that, such as a stream with
  more items in one instant, a form on it takes none of that instant's edges.
- `Periodic` (a stream output at `phase + i·period`) and `Waveform` (a repeating level pattern, for PWM onto a pin)
  aren't built.

## Decisions
- A model describes values over time as timelines, and the framework evaluates them. Why: one source for a value
  and its schedule, and no model code runs at a change nobody observes.
- Only an anchored clock, counter, or latch is a timeline, and the framework owns every anchor. Why: a count from a
  form rebuilt at each evaluation would jump after any change of its form.
- An action reads time only through `fx.value` (the one exception:
  [peripheral model](peripheral-model.md#actions-and-what-they-take)) and records instants only in a `Stamp`. Why:
  every read of time names its timeline, so every memoized result knows its expiry.
- A clock output's anchored clock is the one source of its clock, delivered by copy. Why: two lines kept equal by
  timing rules alone drifted apart ([FAILED_APPROACHES.md](../../FAILED_APPROACHES.md)).
- A trigger's decision uses the state before its instant. Why: a change of the form that ran up to the instant
  counts, whatever a bus access of that instant does.
- `Anchored<T>` has a `Deref` to its form, a named case of `C-DEREF` ([coding guidelines](coding-guidelines.md)).
  Why: it's a typed view that adds only the framework's anchor, so every method of the form is valid on it.
