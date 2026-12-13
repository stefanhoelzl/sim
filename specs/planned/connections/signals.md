# Feature 4: signals and the wiring

Superseded (2026-12-13): the human narrowed the milestone to internal connections with change events
([concept](concept.md#decisions)); this note is rewritten for the new scope.

Status: design note, the human's answers folded in (2026-12-13, [Decisions](#decisions)); four choices still open
([For the human](#for-the-human)); the API drafts ([signals-api.md](signals-api.md)) wait for the human's word.
Milestone: [connections](README.md). Concept: [signals](concept.md#signals),
[wiring](concept.md#wiring), [the core](concept.md#the-core). It builds on feature 3 ([clocks.md](clocks.md)) at
39c0e27c5, and takes the backlog item `A-model-connections` in part.

Oracle tests: 39c0e27c5 `tests/vectors/thumb/` `crates/sim-isa-armv8m/tests/isa/main.rs`
`crates/sim-model-cortex-m/tests/benchmarks/` `crates/sim-model-bench/tests/benchmarks/`
`bench/firmware/coremark-port/expected.txt` `bench/firmware/membench/expected.txt`
`bench/firmware/irqbench/expected.txt` `crates/sim-engine/tests/unit/instants.rs`

## Goal
Models of one chip connect by signals: a producer holds a waveform known ahead in an output and revises it at the
instant of one of its operations; the chip's connections, const data of the `Chip` type, deliver the revision at that
instant to each consumer of the same value type, which samples the waveform at its own instants and sees the value
from before an edge at its instant. The core is a consumer like every other: its clock is an input in the chip's
state. Done when:
- `sim::signal` holds the waveform trait, `Signal<T, F>`, `Output<T, F>`, `Input<T, F>`, `Level`, and the forms
  `Constant<T>` and `EdgeList`, and `sim::time::Clock` has `edges_before`, their texts word for word as the human
  agrees them ([Public API](#public-api));
- `Chip::CONNECTIONS` and `Connection` are in `sim::memory`; the bus delivers after each callback of a producing
  target, and `Bus::new` and `Bus::drive` along every connection ([Crate interfaces](#crate-interfaces));
- `CortexM` runs on the clock its chip's input holds, and `CortexMConfig` has no clock;
- the [tests](#tests-that-decide-done) pass on toy models, and the oracle tests with their data and assertions
  unedited, only the [lines below](#tests-that-change) changed as the human approves them;
- the 59 benchmarks stay within 2 % ([Speed](#speed)); `./x gate` passes.

Out, feature 5's ([below](#the-line-to-feature-5)): the agenda, a model waking by time, the run's end at the agenda's
head, the check on the callback path, the loop that replaces `CortexM::run_until`. Out of the milestone: analog
values, decoders, gating ([README](README.md#decisions)).

## How it works
```text
 bus access at t ──► Target.write: producer's callback ──► Output::revise(t, form)
                        │ after the callback, whatever it answered
                        ▼
            each Connection from the target: deliver(state, t)
                        │                 └──► consumer: Input::take ──► old signal: catch up to t
                        │ true: it took one                             new signal: read from t on
                        ▼
            each Connection from the consumer's target, at t (a cascade)

 host, between runs: Bus::drive(t, f) ──► f revises ──► every Connection in order, with cascades
 Bus::new ──► every Connection at instant 0: each input starts with its producer's signal
 CortexM::run_until ──► the CLOCK input: before(b), next_change(b) ──► one Budget per clock
```
- **A signal** is a form and the instant of its last revision; before that instant it answers the value just before
  it. A sample at `t` sees the value just before `t`; a change at `t` is seen from `t + 1 ps` on
  (`FAILED_APPROACHES.md`, "A transfer step made visible at its own instant"). So the order in which models run at one
  instant changes no result, with no commit phase ("A commit phase that goes slot by slot").
- **A revision** at `t`, the instant of the producer's operation, keeps the value before `t` and takes the new form
  from `t` on; changes later than `t` are in the form, known ahead (a frame's edges, a timer's pulses). A form equal to
  the current one is no revision, so a loop of models ends where nothing changes ("A trigger memo that reads no
  cells": changed is decided by value). An instant before the signal's last revision panics: the past never changes.
- **Delivery** is at the revision's instant, along the connections: after a callback of a target, the bus runs the
  connections from that target, and after each that delivered, those from its consumer's target. No scan over the
  chip ("Polled interrupt lines read by a scan"; "Interest decided by a scan per deadline"): a target with no
  connection runs nothing more. The instant is the one the callback's `Access` holds already ("An access's instant
  the optimizer can't drop").
- **A consumer** takes a revision in its own method, which the connection calls: `Input::take` gives back the old
  signal, with which the model brings itself up to `t` (a timer counts its old clock's edges), capturing at `t` what
  it needs ("A lazy value converted at read time with the current clock"); the input then holds the new signal, which
  the model reads at its own instants. The framework adds no synchronizer ("Framework synchronizers").
- **A signal is generic over its form**, `Signal<T, F>` with `F: Waveform<T>`, and holds it by value: a form is
  `Copy`, a value of fixed size that owns no memory elsewhere. A revision writes the new form into the producer's
  output; a delivery copies the signal into each consumer's input and gives back the old one it replaces. No heap, no
  reference count, no dynamic call: the const wiring fixes each connection's form at compile time.
- **Forms are open** (the concept's decision): anyone writes a new `F`. A consumer's input names its producer's form
  (`Input<Level, EdgeList>`), and a connection whose value type or form differs doesn't compile. An output keeps one
  form for its life, so a producer whose level is sometimes held and sometimes toggles uses `EdgeList` throughout, an
  empty list for a held level. A form computes each instant of a clock's edge through `sim::time::Clock`. `EdgeList`
  is the level form on a clock's grid: a UART frame, a timer's output, a trigger's pulses, and a burst of a width table
  are each one list. A clock's signal is `Signal<Clock, Constant<Clock>>`, its value the anchored clock in effect; a
  divider is `Clock::divided`, a switch a revision to another source's anchored clock ("A clock mux over unanchored
  helper forms").
- **A level signal is no model state** ("Timeline forms for discrete state", R43): it is the interface between two
  models; a model's state stays in fields.
- **The core** reads its clock input at the boundary `b` a run starts at: it runs on `before(b)` and ends the run at
  the first boundary after `next_change(b)`. On a new clock its first cycle starts at that clock's first edge at or
  after the boundary (`first_at_or_after`), so each run's `Budget` holds one anchored clock; the wait is no cycle.

### The sample before an edge
`edges_before(t)` counts the edges after edge 0 whose instants lie before `t`, the cycles a sample at `t` has seen:
on one integer time line, `edges_through(t - 1 ps)`, and 0 at instant 0. At 48 MHz from 0 (edge 1 at 20 834 ps,
edge 2 at 41 667, edge 3 at 62 500; [clocks.md](clocks.md#how-a-clock-is-exact)):

| `t` | 20 833 | 20 834 | 20 835 | 41 667 | 41 668 | 62 500 | 62 501 |
|---|---|---|---|---|---|---|---|
| `edges_through(t)` | 0 | 1 | 1 | 2 | 2 | 3 | 3 |
| `edges_before(t)` | 0 | 0 | 1 | 1 | 2 | 2 | 3 |

So `edges_before(edge(n))` is `n - 1` for `n` from 1: a sample at an edge's instant doesn't see it. `EdgeList` and a
sampling consumer use it; feature 7's bench models count with `edges_through`, as the C model does
([sigbench-competitors.md](sigbench-competitors.md#time-and-clocks)).

## The line to feature 5
Feature 4 builds what happens at the instant of an operation that exists today: a bus callback (in a run or from host
code), a consumer's delivery, a host operation between runs, and reading any waveform at any time. A chip of feature 4
works where its models compute at accesses and revisions, as feature 2's C models do. Feature 5 adds what happens at an
instant nothing else reaches: the agenda's slots, a model waking by time, the run's end at the agenda's head, the check
on the callback path that ends a run (a slot moved earlier, a core input revised), the order at one instant (the
core's access before the models due), and the loop that replaces `CortexM::run_until`. It also measures a wake per
revision against a delivery that only updates the consumer's state and slot ([concept](concept.md#signals)); in
feature 4 a consumer's method does its work at delivery. If the slot update wins, a consumer catches up after the
revision, which needs a signal that keeps more of its past ([Decisions](#decisions)): feature 5's change.
Until then, a callback that revises the core's clock during a run reaches the core at its next run; no chip of feature
4 does it, and no test.

## Public API
The drafts, word for word for the human, are in [signals-api.md](signals-api.md); the examples are doctests, which
the author makes compile without changing their claims. The items, and where each lives:
- [the module `sim::signal`](signals-api.md#the-module-simsignal), `crates/sim/src/signal.rs`: `Waveform<T>`,
  `Level`, `Constant<T>`, `EdgeList`, `Signal<T, F>`, `Output<T, F>`, and `Input<T, F>`;
- [`Clock::edges_before`](signals-api.md#clockedges_before), `crates/sim/src/time.rs`, after `edges_through`;
- [`CortexMConfig` and `CortexM::run_until`'s text](signals-api.md#cortexmconfig-and-cortexmrun_until),
  `crates/sim-model-cortex-m/src/lib.rs`.

## Crate interfaces
Temporary crate interfaces until the public API for building machines, as `Target` is; their drafts are in
[signals-api.md](signals-api.md#crate-interfaces):
- [`Chip::CONNECTIONS` and `Connection`](signals-api.md#chipconnections-and-connection), `crates/sim/src/memory.rs`;
- [`Bus::drive` and the delivery texts of `Bus`](signals-api.md#bus), `crates/sim/src/memory.rs`;
- [`CortexMChip`](signals-api.md#cortexmchip), `crates/sim-model-cortex-m/src/lib.rs`;
- [`TestMachine`](signals-api.md#testmachine), `crates/sim-model-bench/src/cpu_only.rs`.

The leaves `ReadLeaf` and `WriteLeaf` (`memory.rs:787-847`) deliver after the target's callback, before its answer's
`?`, along the target's connections, a constant of the chip's type per target as the layout is (`Leaf::<C, N>`,
`:709-715`); a chip of no connection compiles to today's leaves. `CortexM` (`lib.rs:115-123`) keeps, in place of its
fixed `clock`, the clock it runs on, that clock renumbered from its segment's first edge, and the cycles at the
segment's start; `now` (`:241-243`) is the segment's edge of the cycles since. `run_until` (`:174-192`) runs one
budget per clock, reading the input through `C::CLOCK`.

## Tests that decide done
- **The forms** (`crates/sim/tests/unit/signals.rs`): `Constant`, `EdgeList`, and `Signal` against a reference in the
  test that samples each picosecond, over windows around a list's edges, for 160 MHz, 48 MHz, and 32.768 kHz clocks
  anchored at 0 and at an odd instant, lists with and without a period and an edge 0: `before(t)` equals the
  reference, and `next_change(t)` is the least `e >= t` with `before(e) != before(e + 1)`; `EdgeList::new`'s `None`
  cases (unsorted, 33 edges, an odd count, an edge at the period).
- **`edges_before`**, in feature 3's arithmetic test: the table above, and `edges_before(t) == edges_through(t - 1)`
  for every clock and edge that test takes, 0 at instant 0.
- **Revisions**: a revision at `r` answers the old value at and before `r` and the new form after it; two at one
  instant keep the value before it; one to an equal form returns `false`, and `take` gives `None`; one before the last
  panics; `take` gives back the signal the input held.
- **The sample before an edge** (`crates/sim/tests/unit/connections.rs`, toy models as targets of toy chips): a flop
  model whose input changes at one of its own clock's edges sees it at its next edge; two flops in a chain on one
  clock change one cycle apart; the waveforms are the same for both orders of the chip's connections.
- **One producer, many consumers**: a write to the producer reaches three consumers at the access's instant, each
  holding the same signal; a write that revises nothing calls each consumer once, and none takes a revision; a read
  callback that revises delivers; a callback that revises and then faults delivers.
- **Cascades and loops**: a revision cascades through a consumer that revises its own output, at the same instant;
  two models whose outputs feed each other, as two UARTs' lines do, end where nothing changes.
- **Host code**: `Bus::new` delivers at instant 0; `Bus::drive` delivers a producer with no target.
- **Compile tests** (`crates/sim/tests/compile/fail/`): `connection_of_two_types.rs`, an
  `Output<Level, Constant<Level>>` taken into an `Input<Clock, Constant<Clock>>` in `deliver`;
  `connection_of_two_forms.rs`, an `Output<Level, EdgeList>` taken into an `Input<Level, Constant<Level>>`;
  `connection_from_no_target.rs` and `connection_to_no_target.rs`.
- **No allocation** (`crates/sim/tests/unit/allocations.rs`, with `sim_test_support::allocations`, as coding
  guidelines' [Runtime hygiene](../../architecture/coding-guidelines.md#runtime-hygiene) asks for a hot path): on a
  toy chip whose producing target has three consumers, of `Constant<Level>` and of `EdgeList`, after one write that
  warms it, 1 000 writes that revise and deliver, writes that revise nothing, `Output::revise` and `Input::take`
  called directly, a cascade, and `Bus::drive` count 0. In `clock_input.rs` below, runs across changes of the core's
  clock input count 0.
- **The core as a consumer** (`crates/sim-model-cortex-m/tests/unit/clock_input.rs`, with its exact reference): a
  toy chip whose target records each access's instant, as in `crates/sim-engine/tests/unit/instants.rs`; its clock
  driven by `Bus::drive` from 160 MHz to 48 MHz and back between runs, at the core's instant, an earlier one, and one
  within the next run: each access on the old clock through the first boundary after the change and on the new clock
  from its first edge at or after that boundary, and the reached instants and `cycles()`; a core whose input never
  changes runs as today.
- The oracle tests pass unedited but for the lines below.

### Tests that change
Drafted by the author uncommitted, taken over by the lead, agreed by the human; no value or assertion changes:
- `CortexMConfig` loses `clock`, and the chip gains its input and `CortexMChip`:
  `crates/sim-model-cortex-m/src/breakpoints.rs:89` and `:238`, `tests/unit/instants.rs:87` and `:156`,
  `tests/unit/main.rs:73-74` and `:179`, `tests/unit/machine.rs:48`, `tests/unit/run.rs:241`.
- `TestMachine::reset` takes the clock: `crates/sim-model-bench/tests/benchmarks/u585p.rs:44-48`, an oracle file
  whose state gains the input, agreed in principle by the human ([Decisions](#decisions)), its lines drafted by the
  author and approved by the human; and the callers of `reset()` in `crates/sim-model-bench/src/` and `tests/unit/`.
- The `.stderr` of `crates/sim/tests/compile/fail/chip_*.rs` where a constant of the connections joins the notes on
  `Bus::new`'s path; the `mod` lines of the new test files.

## Speed
- **The 59 benchmarks** use no connection: their chips compile to today's leaves, and `run_until` reads the clock input
  once per run (two calls of its form and a comparison of two clocks), never per access or instruction. **Target:** the
  59 windows within 2 %, as the gate's speed check reports; a miss is a design finding.
- **A revision**, estimated: 60 to 150 host instructions, with no allocation and no release: the comparison of the
  new form with the current one, the old signal's value before the instant (for an `EdgeList`, one division by the
  clock's numerator), and the copy of the form into the output. Per consumer, 40 to 100 for `take` beside the
  consumer's own work: a comparison of two signals, the copy of the new one in, and the old one out. The copies and
  comparisons grow with the form's size: a `Constant<Level>` is a few bytes, an `EdgeList` of 32 edges about 330.
  A callback of a producing target that revised nothing costs a call and a comparison per connection from it. The
  author reports both in callgrind instructions on a toy chip with one and three consumers; feature 7 measures them on
  the kernels ([targets](README.md#targets)), whose K5 revises about 13 000 times a second.
- `EdgeList` and a sampling consumer divide by the clock's numerator once per sample, per model operation, never per
  access ("A u128 division per clock conversion").

## Risks
- `memory.rs:806` and `:837`: the callback's `?` returns on a fault; delivery runs before it, since a callback may
  revise and then refuse.
- `memory.rs:928-938`: the access's instant is computed for the callback already; delivery reads it from the `Access`,
  so a target without connections computes nothing more.
- Cascades recurse along the connections, as deep as the longest chain; models that revise to a new form at every
  delivery in a loop never end, a model's bug as a ring oscillator is a circuit's.
- One producer per input and a `deliver` that reaches the right models aren't checked, as a target's functions
  aren't (`memory.rs:355-365`); the public API for building machines checks them.
- A signal answers exactly only from its last revision: a consumer that doesn't catch up at delivery reads a wrong
  past ([The line to feature 5](#the-line-to-feature-5)).
- An output keeps one form for its life: a producer whose waveform needs another form than its output's writes a form
  of its own that holds both, and its consumers name it.
- `cpu_only.rs:48-55`: `CpuOnly` derives `Default`, which a state with a clock input can't keep; it keeps `Copy`,
  since an input of `Constant<Clock>` is `Copy`.
- `sim-model-cortex-m/src/lib.rs:174-192`: `run_until` splits at a change of its input; feature 3's 48 MHz and
  120 MHz runs have an input that never changes, and run as they do.
- Feature 7's bench rule acts on a trigger at its source event's instant
  ([sigbench-competitors.md](sigbench-competitors.md#time-and-clocks)): the consumer reads the trigger's edges with
  `next_change` and acts at their instants; a sample at its own edge would add a cycle.

## Mechanisms added, each with what it replaces
`sim::signal`, `Chip::CONNECTIONS` with the bus's delivery after a callback, and `Bus::drive` are new beside the
targets; nothing of sim did this. `Clock::edges_before` is new. `CortexMChip::CLOCK`, the core's clock input, replaces
`CortexMConfig::clock` and `CortexM`'s fixed clock. A revision and its delivery are a hot path: the author adds them,
with their test, to the coding guidelines' list
([Runtime hygiene](../../architecture/coding-guidelines.md#runtime-hygiene)), as that section asks of the change that
builds one. Nothing else.

## What it deletes
`CortexMConfig::clock` and its line in `CortexM::new` (`lib.rs:146`); `CortexM`'s fixed `clock` (`:118-119`); the
`Default` derive of `CpuOnly`.

## For the human
Not among the answers of 2026-12-13; each choice the human agrees or changes, the recommendation first:
1. **The trait's methods**: `before(t)` the value just before `t`; `next_change(t)` the first change at or after
   `t`, which a sample at `t` doesn't see. Alternative: the first instant at which a sample sees another value, a
   picosecond after the change.
2. **The forms**: `Level`, `Constant<T>`, and one level form on a clock's grid, `EdgeList`, of at most 32 edges and
   an optional period, an empty list a held level; a clock is `Signal<Clock, Constant<Clock>>`, and the core's clock
   input `Input<Clock, Constant<Clock>>`, so that a producer of the core's clock produces that form. Alternative: a
   form for a frame and one for pulses, which, with a form per type, a producer of both can't switch between; or
   fewer edges, since each delivery copies the list.
3. **A consumer does its work at delivery**, in its method the connection calls; feature 5 measures the delivery
   that only updates state and slot.
4. **Host code revises through `Bus::drive`**, which delivers along every connection; `Bus::new` delivers at
   instant 0. Alternative: inputs made with their producer's signal by the chip's reset, and a drive that names its
   producer.

## Decisions
The human's, 2026-12-13:
- No trait objects, no reference count, no allocation: a signal is generic over its form, `Signal<T, F>` with
  `F: Waveform<T>` a small value of fixed size (`Copy`); the const wiring fixes each connection's form at compile time;
  a revision writes the new form into the producer's output, and a delivery copies it by value into each consumer's
  input beside the old one it replaces. Forms stay open: anyone writes a new `F`; a consumer's input names its
  producer's form, and a connection whose value type or form differs doesn't compile. Why: the coding guidelines' "No
  allocation on a hot path", and revisions run inside callbacks, K5's about 13 000 a second.
- One wiring mechanism: the core's clock input lives in the chip's state (`CortexMChip::CLOCK`), wired as any model's
  input; `CortexMConfig` loses `clock`, `TestMachine::reset` takes it, and the oracle file `u585p.rs`'s state gains
  the input, no value or assertion changing, agreed in principle, its lines drafted by the author and approved by the
  human. Why: the core is a model like every other, and a second mechanism for its inputs would be one more thing to
  build and check.
- The API drafts live in [signals-api.md](signals-api.md), word for word, and this note lists them. Why: the note
  stays under about 400 lines, as the writing style asks.
- A revision to a form equal to the signal's is none. Why: a loop of models ends where nothing changes; changed is
  decided by value ("A trigger memo that reads no cells").
- A revision before the signal's last one panics. Why: the past never changes, and such a revision is a model's bug.
- A signal keeps its past back to its last revision only; consumers catch up when they take a revision, and feature 5
  decides on its measurement whether a signal keeps more. Why: nothing of feature 4 reads an earlier past, and the
  slot update that would need it isn't measured yet.
- `Clock::edges_before`, as feature 3 assigned. Why: the sample before an edge is one call, which `EdgeList` and every
  sampling consumer need.
- A connection is one output to one input: a `deliver` function the chip writes, its ends named by their targets'
  bases; the bus delivers after a callback along its target's connections and cascades through the consumer's. Why:
  delivery follows the connections from the target whose callback ran, with no scan over the chip.
- The core's first cycle on a new clock starts at that clock's first edge at or after the boundary. Why: each run's
  `Budget` keeps one anchored clock, with no change of `Budget`.
- Public API: `sim::signal`, `edges_before`, `CortexMConfig`, and `run_until`'s text; crate interfaces: `Connection`,
  `Chip::CONNECTIONS`, `Bus::drive`, the delivery texts of `Bus`, `CortexMChip`, and `TestMachine`. Why: what a user
  of the framework writes against is public; how a chip is wired stays temporary until the public API for building
  machines, as `Target` is.
