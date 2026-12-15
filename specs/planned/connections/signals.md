# Feature 4: signals and the wiring

Status: design note, the design read and the human's answers folded in ([Changes after the design
read](#changes-after-the-design-read)); the former "For the human" list and the API drafts
([signals-api.md](signals-api.md), [signals-wiring-api.md](signals-wiring-api.md)) agreed by the human
([Decisions](#decisions)).
Milestone: [connections](README.md). Concept:
[signals](concept.md#signals), [wiring](concept.md#wiring), [the core](concept.md#the-core). It builds on feature 3
([clocks.md](clocks.md)), at 52f1676ee, and takes the backlog item `A-model-connections` in part.

Oracle tests: 52f1676ee `tests/vectors/thumb/` `crates/sim-isa-armv8m/tests/isa/main.rs`
`crates/sim-model-cortex-m/tests/benchmarks/` `crates/sim-model-bench/tests/benchmarks/`
`bench/firmware/coremark-port/expected.txt` `bench/firmware/membench/expected.txt`
`bench/firmware/irqbench/expected.txt` `crates/sim-engine/tests/unit/instants.rs`

## Goal
Models of one chip connect by signals: a signal is a value of type `Level`, `Clock`, or `Pulses` that changes at
instants. A producer sets its output's value during one of its operations; the chip's connections, const data of the
`Chip` type, deliver the change (its instant, the value before, the value after) at that instant to each consumer's
input and to its reaction, which gets its target's `View`. The core is a model like every other: its clock is an input
in the chip's state. Done when:
- `sim::signal` holds `Value`, `Level`, `Pulses`, `Change`, `Output`, and `Input`, their texts word for word as the
  human agrees them ([Public API](#public-api));
- `Connect`, `Connection`, and `Chip::CONNECTIONS` are in `sim::memory`; the bus delivers in waves after each callback
  of a producing target that set an output (feature 7, [bench-models.md](bench-models.md#decisions)), `Bus::new` at
  instant 0, and `Bus::drive` at the bus's now
  ([Crate interfaces](#crate-interfaces));
- `CortexM` runs on the clock its chip's input holds, `CortexMConfig` has no clock, and `CortexM::drive` reaches the
  bus between runs at the core's now;
- the [tests](#tests-that-decide-done) pass on toy models, and the oracle tests with their data and assertions
  unedited, only the [lines below](#tests-that-change) changed as the human approves them;
- the 59 benchmarks stay within 2 % ([Speed](#speed)); `./x gate` passes.

Out: what feature 5 builds ([below](#the-line-to-feature-5)), and what [concept.md](concept.md#out-of-scope) leaves out.

## How it works
```text
 access at t ──► target's callback: Output::set ──► leaf, before the answer's ?
                                                       │ wave 1: each Connection from the target
                                                       ▼
 ┌──► commit, each Connection of the wave: output's value == input's? ──yes──► no change
 │                     │ no
 │                     ▼
 │    input takes Change { at: t, before, after }
 │                     │ once every commit of the wave is done
 │                     ▼
 │    react: REACTION(state, consumer's View, change), in the list's order
 │                     │ stores join the access's record
 │                     ▼
 └─── next wave at t: each Connection from a target whose reaction ran; none ──► answer

 host, between runs: Bus::drive(f) at Bus::now ──► f sets outputs ──► wave 1: every Connection
 Bus::new ──► wave 1 at instant 0: every Connection
 CortexM::run_until(t) ──► CLOCK input's value at the run's start ──► one Budget on it
```
- **A value, not a waveform.** An `Output<T>` holds the value its producer sets during an operation; the value it
  holds when the operation ends is delivered at the operation's instant, which the bus knows. So `set` takes no
  instant, and a value set and set back within one operation is no change.
- **Three value types**, `Value` sealed to them: `Level` for a line (an interrupt line, an enable, a reset), `Clock`
  for `sim::time`'s anchored clock, and `Pulses` for a trigger: a running count, a wrapping `u32`, that the producer
  adds to (`Output::pulse`), whose change carries how many pulses came (`Change::pulses`), so two in one operation
  are one change ("Interest keyed on 'line disabled' loses pulses"). A `u32`: fewer than 2^32 pulses come between
  two changes, since each operation that adds one delivers, and four bytes compare as one word.
- **A connection** is a type implementing `Connect<C>`: its value type, the producer's and the consumer's targets by
  base (`FROM`, `TO`), and function constants that reach the output, the input, and the reaction in the chip's state.
  `OUTPUT` and `INPUT` name one `Self::Value`, so a connection of two value types doesn't compile; a `const` assertion
  beside the list's order rejects a `FROM` or `TO` that no target's base is. `Connection::of::<W>()` erases it to a
  function pointer of the framework's delivery instantiated at `W`: no `dyn`, no `unsafe`, no form parameter.
- **The delivery** is the framework's, in waves at the operation's instant, breadth first ("A commit phase that goes
  slot by slot"). A wave is a set of connections. It first commits: each connection of the wave compares its output's
  value with its input's, and where they differ, the input takes the `Change`. No reaction of the wave has run yet, so
  the inputs are the wave's one snapshot, with no copy: each holds the value its producer's operation ended with. Then
  the wave reacts: the reactions of the inputs that changed run, in the list's order, each with the `View` of `TO`'s
  bytes. The connections from the targets whose reactions ran make the next wave. A value equal to the input's is no
  change ("A trigger memo that reads no cells"), so a loop of models ends at the first wave that changes no input; no
  chip code decides whether the bus goes on.
- **The list's order changes no result**, loops included: every input of a wave takes its value before any of the
  wave's reactions runs, and the outputs a reaction sets are read only by the next wave, so the list decides only the
  order of one wave's reactions, which no result sees while `reactions-are-local`
  ([Invariants](#invariants-not-enforced-by-types)) holds. A consumer that a change reaches along two paths takes it
  from the shorter one in an earlier wave. A loop back into the producer, as K6's `TIM3` into the clock block, whose
  switch changes `TIM3`'s bus clock, is one wave more.
- **A loop that never settles never ends**: models that set a new value in every wave of a loop are a model's bug, as
  a ring oscillator is a circuit's, and the bus counts no waves ([Decisions](#decisions), 5).
- **Where it runs:** after a callback of a target, the leaf runs the first wave over the target's connections, a
  constant range of the list, since the list is sorted by producer as `TARGETS` is by base. No scan over the chip
  ("Polled interrupt lines read by a scan"): a target with no connection compiles to today's leaf, and a wave in which
  no reaction runs is the last, so a callback that changed no value costs its range's compares. The leaf delivers
  before the callback's `?`, so that a callback that sets a value and then refuses still delivers.
- **The waves' sets** are two arrays of `MAX_CONNECTIONS` bits, 1 024 bits or 128 bytes each, on the stack of a
  delivery: this wave's and the next's. Setting the sets up clears their 256 bytes once per delivery; the waves'
  loops then touch only the words that the chip's list fills, a constant of the chip, and the next wave's bits only
  where a reaction ran. One bit per connection, not per output: the list
  numbers its connections, while an output is a function constant that no `const` code can compare, so outputs have
  no index; a bit per connection says which connections commit, and, cleared where the commit found no change, which
  reactions run. A fixed array: a stable Rust array can't take its length from a generic chip's constant, so the
  layout holds `MAX_TARGETS` slots (`memory.rs:671`), and the list's length is checked against `MAX_CONNECTIONS` at
  compile time, as the targets' is against `MAX_TARGETS`.
- **A reaction's stores** are bytes of its target's view, which firmware reads with no callback. Each delivery turns
  the view's record into addresses and joins it to the access's record; where a reaction stored, the access answers a
  recorded `Change`, and the core's `Code::touched` (`sim-engine/src/code.rs:136-143`) tests a recorded change
  against every target it translated from, not only the access's, so that code in a consumer's bytes is discarded.
  An access that faults answers no `Change`: on the fault's cold path (`sim-engine/src/native.rs:684`, `:768`), the
  core tests `Bus::changed` against every translated target before `faulted`, for a chip with a connection only. A
  target's own record lies in its own window, so the tests answer as today for every chip without connections.
- **A sample at `t` sees the value just before `t`** (`Input::sample`): an input keeps its last change and the value
  it held before that change's instant, so a change at `t` is seen from `t + 1 ps` on ("A transfer step made visible
  at its own instant"). An input knows its past back to its last change only.
- **Host code changes a value at the current instant only**: `Bus::drive` at the bus's now, the latest instant it
  delivered at or was advanced to (`Bus::now`, `Bus::advance`); `CortexM::drive` advances the bus to the core's now.
- **A consumer does its work at delivery**, in its reaction, with no synchronizer of the framework's ("Framework
  synchronizers"); a timer on a switched clock counts the old clock's edges up to the change and the new one's after.

### The core's clock
`CortexMChip::CLOCK` reaches the core's clock input in the chip's state, wired as any model's input; the core has no
target and no reaction. `CortexM::new` starts on the clock the input holds, its first segment from that clock's first
edge at or after instant 0, its cycles at 0. A run reads the input's value once, at its start: the segment's clock
runs on; another clock starts a segment whose first cycle is its first edge at or after the run's start
(`first_at_or_after`), so each `Budget` holds one anchored clock and the wait is no cycle. Every change lies at or
before the run's start (`changes-in-order`): the clock switches only at a run's boundary. `CortexM` keeps, in place
of its fixed clock, the clock it runs on, that clock renumbered from its segment's first edge, and the cycles at the
segment's start; `now` is the segment's edge of the cycles since. `CortexM::drive` reaches `Bus::advance`, to the
core's now, and then `Bus::drive` through `Core::bus_mut`, so the core forgets what it translated, as after any
change of its bus outside a run. `run_until(t)` and then a drive switches the clock where the run ended.

## The line to feature 5
Feature 4 builds what happens at the instant of an operation that exists today: a callback, a reaction, and a host
operation between runs. Feature 5 adds what happens at an instant nothing else reaches: the agenda, a model waking by
time, the subscriptions at edge n and every k edges of a clock, the run's end at the agenda's head, the check on the
callback path that ends a run, the order at one instant, the loop that replaces `CortexM::run_until`, and the measure
of a reaction per change ([concept](concept.md#signals)). Until then, a callback that changes the core's clock during
a run reaches the core at its next run, which `clock_input.rs` pins and feature 5 changes. `Clock::edges_before`
([clocks.md](clocks.md#how-a-clock-is-exact)) has no user here and goes to feature 5.

Feature 7's [bench models](sigbench-competitors.md#behavior-the-models-share) need only these signals: `Pulses` for
`TIM0`'s update into `TIM1` and the converter and `TIM3`'s into the clock block; `Level` for `TIM1`'s output into
`TIM2` and each `ENR` bit; `Clock` for the clock block's clocks into the timers, its switch a wave after `TIM3`'s.

## Public API
The drafts, word for word for the human, are in [signals-api.md](signals-api.md) and
[signals-wiring-api.md](signals-wiring-api.md); the examples are doctests, which the author makes compile without
changing their claims:
- [the module `sim::signal`](signals-api.md#the-module-simsignal), `crates/sim/src/signal.rs`: `Value`, `Level`,
  `Pulses`, `Change<T>`, `Output<T>`, and `Input<T>`, with `From<Output<T>>` into each value type, as the coding
  guidelines' [Type-driven design](../../architecture/coding-guidelines.md#type-driven-design) types a port by its
  value type;
- [`CortexMConfig` and `CortexM`](signals-wiring-api.md#cortexmconfig-and-cortexm),
  `crates/sim-model-cortex-m/src/lib.rs`:
  the config without `clock`, the example, the texts of `new`, `run_until`, and `cycles`, and `CortexM::drive`.

## Crate interfaces
Temporary crate interfaces until the public API for building machines, as `Target` is; their drafts are in
[signals-wiring-api.md](signals-wiring-api.md#crate-interfaces):
- [`Connect`, `Connection`, `Chip::CONNECTIONS`, and
  `MAX_CONNECTIONS`](signals-wiring-api.md#connect-connection-and-chipconnections), `crates/sim/src/memory.rs`;
  `Connection` implements `Clone`, `Copy`, and `Debug` by hand, since a derive bounds `C: Debug` and
  `missing_debug_implementations` is denied;
- [`Bus::drive`, `Bus::now`, `Bus::advance`, and the texts of `Bus` and
  `Change`](signals-wiring-api.md#bus-and-change), `crates/sim/src/memory.rs`;
- [`CortexMChip`](signals-wiring-api.md#cortexmchip), `crates/sim-model-cortex-m/src/lib.rs`, the bound of
  `CortexM<C>`, of
  `__private::translator` (`:27`), and of the `Debug` impl (`:126-136`), whose fields become the core, the translator,
  the clock, the segment's clock, the segment's first cycle, the cycles, and the stop;
- [`TestMachine` and `CpuOnly`](signals-wiring-api.md#testmachine-and-cpuonly),
  `crates/sim-model-bench/src/cpu_only.rs`;
  `BenchMachine` (`machine.rs:333-345`) implements `CortexMChip`; the examples' helpers bound by `Chip`
  (`sim-model-bench/examples/shared/halt.rs:12`, `:24`) take `CortexMChip`.

The leaves `ReadLeaf` and `WriteLeaf` (`memory.rs:797-810`, `:828-845`) run the first wave after the target's
callback, before its answer's `?`, over the target's range of the list, a constant of the chip's type per target as
the layout is (`Leaf::<C, N>`, `:707-723`); a later wave reads a constant table of the ranges per target index,
computed as `All::<C>::LAYOUT` is (`:678-704`).

## Tests that decide done
Toy models as targets of toy chips, in `crates/sim/tests/unit/signals.rs` unless named:
- **A change at its instant**: a write at `t` to a producer reaches its consumer's reaction once, with
  `Change { at: t, before, after }`; the input's `last()` is that change, and `sample` answers the value before at `t`
  and after at `t + 1 ps`; two changes at one instant (a later wave back to the first value) give two reactions, and
  a sample at that instant sees the value before both. `Level`'s `!` and `From<bool>`; `From<Output<T>>` for each type.
- **Pulses**: one write that pulses twice is one change whose `pulses()` is 2, a pulse set and counted in one
  operation is never lost, and a count across the wrap gives the pulses between.
- **The view**: a reaction's stores into its target's view are what a plain `Bus::read`, `Bus::fetch`, and `Bus::view`
  see; the access's answer is a recorded change whose record holds them, also when the callback stored nothing and
  when it stored bytes of its own target. In a file beside `crates/sim-engine/tests/unit/callbacks.rs`: firmware's
  store into a producer whose reaction rewrites code the core ran from, in another target, discards it at the next
  instruction, for a write, a read callback (`Bus::READS_CHANGE`), and a callback that sets the value and faults.
- **One producer, many consumers**: a write reaches three consumers at the access's instant, each with the same
  change; a write that leaves the value as it was calls no reaction; a read callback that changes the value delivers;
  a callback that changes it and then faults delivers; a target with no connection answers as today.
- **Waves, loops, and order**: a consumer that sets its own output in its reaction delivers it in the next wave, at
  the same instant; a consumer that a producer reaches directly and through another consumer takes the direct change
  in the first wave and the other in the second; a reaction that reads another consumer's input in its wave sees that
  input's change of the wave, whichever reaction runs first; two models whose outputs feed each other end where nothing
  changes; a loop back into the producer that changes its output leaves every consumer with the output's last value.
  With their connections in the list swapped, each of these gives the same changes at each input, the same inputs,
  and the same bytes: a fan-out of one producer to three consumers, one of which reaches a further consumer and one of
  which samples another's input in its reaction; and K6's shape, a timer's `Pulses` into a clock block whose `Clock`
  feeds back into that timer and into a second one.
- **Host code**: `Bus::new` delivers at instant 0, with a reaction only where an input's value differs from its
  producer's; `Bus::drive` delivers from a producer with no target at the bus's now: at `t` after a delivery at `t`,
  at `u` after `Bus::advance(u)`, and an earlier `advance` changes nothing; `Bus::state_mut` delivers nothing.
- **No allocation** (`crates/sim/tests/unit/allocations.rs`, as [Runtime
  hygiene](../../architecture/coding-guidelines.md#runtime-hygiene) asks): a producer with consumers of `Level`,
  `Pulses`, and `Clock`, warmed by one write, then 1 000 writes that deliver, writes that change nothing, a loop of
  three waves, and `Bus::drive` count 0; in `clock_input.rs`, runs across changes of the core's clock count 0.
- **Compile tests** (`crates/sim/tests/compile/fail/`): `connection_of_two_types.rs`, a `Connect` whose `OUTPUT` is an
  `Output<Level>` and whose `INPUT` an `Input<Clock>`; `connection_from_no_target.rs` and
  `connection_to_no_target.rs`, a base that no target has; `connections_out_of_order.rs`, two chips, one with two
  producers' targets out of order and one with a producer with no target after one with a target;
  `too_many_connections.rs`, a list of `MAX_CONNECTIONS` + 1.
- **The core's clock** (`crates/sim-model-cortex-m/tests/unit/clock_input.rs`, with its exact reference): a toy chip
  whose target records each access's instant, as `crates/sim-engine/tests/unit/instants.rs` does, and whose clock
  source, a producer with no target, feeds the core's input. `CortexM::drive` switches it from 160 MHz to 48 MHz and
  back between runs: each access is on the old clock through the run's end and on the new clock from its first edge
  at or after the next run's start, and so are the reached instants and `cycles()`. A write callback that sets a
  clock output into the core's input during a run: the run ends on the old clock, the next runs on the new. A clock
  anchored at 1 000 ps starts the core at its edge 0; a core whose input never changes runs as today.
- The oracle tests pass unedited but for the lines below.

### Tests that change
Drafted by the author uncommitted, taken over by the lead, agreed by the human; no value or assertion changes. Each test
chip of a `CortexM` gains its clock input and `impl CortexMChip`, and its config loses `clock`:
- `crates/sim-model-cortex-m/src/breakpoints.rs:24-28`, `:89-93`, `:94-97`, `:190-193`, `:238`;
- `crates/sim-model-cortex-m/tests/unit/main.rs:73-79`, `:118-121`, `:131-135`, `:179`;
- `crates/sim-model-cortex-m/tests/unit/instants.rs:55-60`, `:87`, `:156-165`;
- `crates/sim-model-cortex-m/tests/unit/run.rs:235-239`, `:241`, `:287-290`, and the bounds `sim::memory::Chip` of
  `:26`, `:56`, and `:407`, which become `CortexMChip`;
- `crates/sim-model-cortex-m/tests/unit/machine.rs:16-21` (`cpu_only` takes the clock), `:33`, `:48-53`, `:81`.

`TestMachine::reset` takes the clock:
- `crates/sim-model-bench/tests/benchmarks/u585p.rs:10-17`, `:38-48`, and an `impl CortexMChip for U585p` beside
  `:134`: an oracle file whose state gains the input, agreed in principle by the human ([Decisions](#decisions)), its
  lines drafted by the author and approved by the human;
- `crates/sim-model-bench/tests/unit/cpu_only.rs:59`, `:110`, `:118`; `tests/unit/main.rs:51`, `:77`;
  `tests/unit/answers.rs:13`, `:29`; `src/cpu_only.rs:192`, `:210`; `src/peripherals/tests.rs:143`, `:152`; the
  doctest at `src/machine.rs:25`.

Beside them: the `.stderr` of `crates/sim/tests/compile/fail/chip_*.rs` where a constant of the connections joins the
notes on `Bus::new`'s path; the list of cases in `crates/sim/tests/compile/main.rs:5-14`; the `mod` lines of the new
test files.

## Speed
- **The 59 benchmarks** use no connection: their leaves compile to today's, since a target's range of connections is
  an empty constant; the fault's cold path tests the record only for a chip with a connection; `run_until` reads the
  clock input once per run (its value, compared with the segment's clock), never per access or instruction;
  `Code::touched` adds a loop over the translated targets on the recorded path only, one or two targets. **Target:**
  the 59 windows within 2 %, as the gate's speed check reports; a miss is a design finding.
- **A change, per consumer**, estimated: 10 to 20 host instructions where the value didn't change, a `Level` (one
  byte), `Pulses` (four), or `Clock` (48) compared in place with the input's; 40 to 80 where it changed, beside the
  reaction's own work; per wave, a word of each set per 64 connections. The author reports both in callgrind
  instructions on a toy chip with one and three consumers, and with a second wave; feature 7 measures them on the
  kernels ([targets](README.md#targets)).
- **Measured** ([signals-report.md](signals-report.md)): the 59 windows within +0.06 %; a change per consumer, in a
  chip of three, about 52 host instructions where the value didn't change and about 130 where it changed, a reaction
  of about 20 among them, over the estimate; the human recorded them for feature 7 ([Decisions](#decisions)).

## Invariants not enforced by types
- **`output-changes-by-set`** (feature 7, [bench-models.md](bench-models.md#decisions)): an output's value changes only
  by `Output::set` or `Output::pulse`, each of which counts a set, so that a callback whose output no set reached since
  the last delivery changes no input and the bus delivers nothing after it. No type carries it: an output in a model's
  state can be replaced in place, by `Output::new` or an assignment of another output, whose count may equal the input's.
  Exit: a change no consumer takes until the producer's next set. Site: `pending` in `memory.rs`, where a debug build
  panics for an output that no set reached and whose value differs from its input's. Test: `memory.rs`'s
  `an_output_changed_without_a_set_panics`.
- **`from-is-the-producer`**: a connection's `FROM` is the base of the target whose model holds `OUTPUT`, and a model
  sets an output only in a callback of that target or in a reaction of a connection whose `TO` is it. No type carries
  it: `FROM` and `OUTPUT` are two constants of the chip's author, as a target's base and functions are
  (`memory.rs:355-365`). Exit: an output set elsewhere is delivered at the next operation of `FROM`'s target, or never.
  Tests: none can find a breach from outside; the toy chips and the doctest keep it.
- **`changes-in-order`**: an input's changes arrive in instant order: a run's accesses come in instant order,
  `CortexM::drive` advances the bus to the core's now, at or after every access of its runs, and `Bus::drive` delivers
  at the bus's now, at or after every delivery. No type carries it: an access's instant is the core's, a closure the
  bus calls. Exit: a delivery checks nothing, since a panic reachable from an access costs every access a frame
  (`memory.rs:732-735`); an earlier instant is taken as given. Tests: `clock_input.rs` and the host code tests.
- **`reactions-are-local`**: a reaction changes only its consumer's model (its state, its view's bytes, its outputs)
  and reads another model only through an input; where one consumer takes two changes in one wave, its reactions to
  them commute. No type carries it: a reaction gets the whole state, as a target's functions do. Exit: a breach makes
  the results of that wave depend on the list's order. Tests: the list swapped, in the toy chips and K6's shape.
- **`region-is-the-layout`** ([views.md](../memory-access/views.md)), one site more: a delivery makes the consumer's
  view from the bus's region as a leaf does; where the region ends before the layout, a bug of sim, the input takes
  no change and no reaction runs, an access answers a bus fault, and `Bus::new` and `Bus::drive` skip the delivery.
  Tests: those of the entry in views.md.

## Risks
- `memory.rs:806` and `:837`: the callback's `?` returns on a fault; delivery runs before it, after the callback's
  record is read (`:807`, `:838-843`), since the delivery needs the region.
- `memory.rs:890-903`: `answer` builds the change from one view's record; the record of an access with deliveries is
  the hull of every view's, which may span targets: `Change` names the access's target, and `Code::touched` tests the
  hull against every translated range, a false hit costing a discard.
- `memory.rs:956-972`: `READS_CHANGE` holds where a target that backs bytes has a read callback, and with connections
  also where a producer's target has a read callback and a consumer's target backs bytes; its loads then pass their
  changes (`sim-engine/src/native.rs:932`).
- The waves' two sets, 256 bytes, sit on the stack of a delivery; where the leaf's frame grows for a target with
  connections, the author moves the waves after the first out of line, and reports the frame.
- Waves iterate, with no recursion: the stack holds the two sets, however long a chain is. A clock set to another and
  back at one instant through a loop is two changes, which a consumer that restarts a grid at each takes twice
  (`FAILED_APPROACHES.md`, "A rule with two users changes in both"). A consumer with no target starts no wave.
- `cpu_only.rs:49`: `CpuOnly` loses `Default` (`Clock` has none). `sim-engine/src/lib.rs:153-156`: `CortexM::drive`
  goes through `Core::bus_mut`, which discards every translation, a cost only tests pay in this milestone.

## Mechanisms added, each with what it replaces
`sim::signal`, `Connect` and `Connection` with the delivery in waves, `MAX_CONNECTIONS`, and `Bus::drive` at the
bus's now are new; nothing of sim did this. `CortexMChip::CLOCK` replaces `CortexMConfig::clock` and `CortexM`'s
fixed clock; `CortexM::drive` is new. The record of an access widens to every store of the access, in place of one
view's, and the fault's cold path tests it. The author adds the delivery, a hot path, with its test to the list of
[Runtime hygiene](../../architecture/coding-guidelines.md#runtime-hygiene). Nothing else.

## What it deletes
`CortexMConfig::clock` and its line in `CortexM::new` (`lib.rs:146`); `CortexM`'s fixed `clock` (`:118-119`); the
`Default` derive of `CpuOnly` (`cpu_only.rs:49`).

## Changes after the design read
1. Host code changes a value at the current instant only, the run's split on a future change gone (the human).
2. Each target's connections deliver from one snapshot of its outputs, with a test of the list swapped (the human).
3. `Pulses`, a third value type, carries a trigger, and `Level`'s text names none (the human).
4. A fault after a reaction stored code bytes: the fault's cold path tests `Bus::changed`, with a test.
5. [Invariants](#invariants-not-enforced-by-types) `from-is-the-producer`, `changes-in-order`, `region-is-the-layout`.
6. A test that a clock changed by a callback through a connection during a run reaches the core at its next run.
7. `connections_out_of_order.rs` covers a producer with no target after one with a target.
8. `__private::translator` (`lib.rs:27`) and the `Debug` impl (`:126-136`) of `CortexM` named.
9. `Connection`'s hand-written `Clone`, `Copy`, and `Debug`.
10. `From<Output<T>>` into `Level`, `Clock`, and `Pulses`.
11. `READS_CHANGE` holds only where a producer's target has a read callback and a consumer's target backs bytes.
12. What `CortexM::new` starts in: the input's clock, from its first edge at or after instant 0, cycles at 0.
13. `Bus::drive`'s text names the list's order, not the description's.
14. Breadth-first waves replace the depth-first cascades and the snapshot per target, with no cap on waves, the
    invariant `reactions-are-local`, `MAX_CONNECTIONS`, and K6's loop in the swapped-list test (the human).
15. `Bus::now` and `Bus::advance` decided; `CortexM::drive` advances the bus's now first (the human).
16. The API drafts split: [signals-api.md](signals-api.md) and [signals-wiring-api.md](signals-wiring-api.md) (the
    human).

## Decisions
The human's, 2026-12-13, on the author's report:
1. **The earlier features' tests** change as the author drafted them, the oracle file `u585p.rs` included: each test
   chip of a `CortexM` gains its clock input, and `TestMachine::reset` takes the clock.
2. **160 MHz** is the clock of the tests that only read a test machine's memories, as of every test machine, so that
   they read as a real machine.
3. **The costs per consumer are recorded for feature 7**: over the estimate, about 52 host instructions where the value
   didn't change and about 130 where it changed after the diff read's fixes (33 and about 120 before them;
   [signals-report.md](signals-report.md)); feature 7 measures them on the
   kernels, beside the change that only updates the consumer's state and its slot.

The human's, 2026-12-13: the former "For the human" list accepted as recommended, and the public texts of
[signals-api.md](signals-api.md) and [signals-wiring-api.md](signals-wiring-api.md) agreed word for word:
1. **`MAX_CONNECTIONS`, 1 024**, a crate-interface constant beside `MAX_TARGETS`, which the waves' fixed sets need
   ([How it works](#how-it-works)). Recommended: 1 024, 128 bytes a set, above the STM32U585's lines as the author
   counts them for feature 7's chip. Alternative: `MAX_TARGETS`, 512, one constant fewer and a tighter limit.
2. **The order within one wave.** The waves make the list's order invisible only while `reactions-are-local` holds:
   a consumer whose two inputs change in one wave takes its reactions in the list's order, which the list fixes only
   between producers. Recommended: the invariant, a model's own matter, as in hardware the two changes are
   simultaneous. Alternative: one reaction per consumer and wave with all its changes, a change of `Connect`.
3. **`Bus::now` between runs** lags the core: `CortexM::bus().now()` answers the last delivery's instant until a drive
   advances it, since keeping it current per run would go through `Core::bus_mut`, which discards every translation,
   or need a new item of `sim-engine`. Recommended: as written, `CortexM::drive` the one way that needs it current.

The human's, 2026-12-13, on the design read; 1 and 2 replace former choices 9 and 7 where they differ, and 5 to 7 are
the answers to the note's questions:
1. **Host code changes a value at the core's current instant only**: `Bus::drive(f)` and `CortexM::drive(f)` take no
   instant, and the core's clock switches only at a run's boundary. Why: an input keeps only its last change, so drives
   ahead lose changes; the concept has host code change a value at the current instant; `run_until(t)` and then a
   drive gives the same switch.
2. **Snapshot delivery**: each target's connections deliver from one snapshot of its outputs taken before any cascade;
   cascades stay depth first, each from its own snapshot. Why: `FAILED_APPROACHES.md`, "A commit phase that goes slot
   by slot": deliver the committed value, not the current one. Replaced (2026-12-13) in its depth-first part by the
   waves of 5, each wave's inputs its one snapshot.
3. **`Pulses`, a third value type** for triggers, a running count whose change carries the pulses that came; `Value`
   is sealed to `Level`, `Clock`, and `Pulses`. Why: a one-cycle pulse as a `Level` set and cleared in one operation
   is no change ("Interest keyed on 'line disabled' loses pulses").
4. **The `const` assertion that each connection's `FROM` and `TO` names a target's base**, beside the list's order
   ([coding guidelines](../../architecture/coding-guidelines.md#type-driven-design)). Why: a wrong base would deliver
   along no range or make a view of no target, and no design without run-time cost rules it out.
5. **Breadth-first waves** at one instant: a wave commits every change of its connections before any reaction runs,
   the connections from the targets whose reactions ran make the next wave, and the last wave changes no input; the
   sets are one bit per connection in two fixed arrays. Why: `FAILED_APPROACHES.md`, "A commit phase that goes slot
   by slot": one snapshot of all pending changes, commit them all, then deliver the committed value; the list's order
   then changes no result, loops included. No cap on waves, chosen in the note as the human asked. Why: no count
   tells a loop that settles late from one that never does, so a cap with a panic ends a correct chip, and a cap that
   stops leaves changes pending past their instant ("A deferred effect must survive every early exit"); a loop that
   never settles is a model's bug, as a ring oscillator, which hangs at one instant, the same on every run, where its
   test's timeout finds it.
6. **`Bus::now` and `Bus::advance`**, crate interfaces, which `CortexM` keeps current: `CortexM::drive` advances the
   bus to the core's now before it drives. Why: `Bus::drive` then works and is tested on a bus with no core, at an
   instant the bus knows instead of one its caller passes; the bus keeps no instant today.
7. **The API drafts in two files**: [signals-api.md](signals-api.md), `sim::signal`'s types;
   [signals-wiring-api.md](signals-wiring-api.md), the wiring, the bus's texts, and the core. Why: the one file had 478
   lines, over the writing style's 400; the split puts the public module apart from the crate interfaces and the core.

The human's, 2026-12-13, the note's former choices as recommended, each with its reason:
- A connection is a type implementing `Connect<C>`, erased by `Connection::of::<W>()`: the chip names only the ends
  and the reaction. The event is `sim::signal::Change<T>`, the concept's word, beside `sim::memory::Change`.
- An output holds only its value, `set` without an instant; an input holds its last change and the value before it:
  the bus knows the operation's instant, which a model could get wrong.
- The list is sorted by producer's base, producers with no target first, checked at compile time: a target's
  connections are one constant range.
- A reaction's stores make the access's answer a recorded change, which `Code::touched` tests against every
  translated target: no third kind of `Change`, no change of `Packed`.
- The core runs on its clock input's value at a run's start, a change at that boundary included: a clock is the
  core's edges, not a value it samples. On a new clock its first cycle is the clock's first edge at or after the
  boundary: each `Budget` keeps one anchored clock.
- `TestMachine::reset(clock: Freq)`, `TestMachine: CortexMChip`, and the input in `CpuOnly`: no second accessor on
  every test machine. `edges_before` stays design: it has no user in this milestone.

The human's, 2026-12-13, the narrowed scope ([concept](concept.md#decisions)) and the earlier answers that still hold:
- A signal is a value that changes at instants, the one event a change; no waveforms, edge lists, revisions, `take`,
  or form parameter. Why: for levels, clocks, and pulses a change says all a revision would.
- The connections are const data, type-checked, erased to function pointers with no `dyn`; the framework copies the
  value, calls the reaction only on a change, and runs the waves. Why: the chip can't get the delivery wrong.
- One wiring mechanism: the core's clock input lives in the chip's state; the oracle file `u585p.rs`'s state gains
  it, agreed in principle, its lines approved by the human. Why: the core is a model like every other.
- No trait objects, reference count, or allocation; every value is `Copy` and of a fixed size; a value equal to the
  input's is no change. Why: "No allocation on a hot path", and a loop of models ends where nothing changes.
- A consumer does its work at delivery, in its reaction, with its target's `View`; feature 5 measures the delivery
  that only updates state and slot. Why: a consumer updates its register bytes; the measurement decides the other.
- `Bus::new` delivers at instant 0, and host code sets values through `Bus::drive`. Why: one way to a consumer.
- The API drafts live in [signals-api.md](signals-api.md) and [signals-wiring-api.md](signals-wiring-api.md), word
  for word; `sim::signal` and `CortexM`'s texts are public API, the rest crate interfaces. Why: the note stays short;
  the wiring stays temporary, as `Target` is.
