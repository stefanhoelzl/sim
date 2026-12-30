# Signals and the wiring

Crates: `sim`, `sim-engine`, `sim-model-cortex-m`, `sim-model-bench`
Read first: [coding guidelines](coding-guidelines.md), the exact clocks of [`sim::time`](../../crates/sim/src/time.rs)

Models of one chip interact in two ways: a model answers the bus through its view, and a model produces a signal that
other models consume, as a clock source feeds its peripherals, a peripheral's interrupt line feeds the core, and a
timer's trigger feeds another timer. A signal is a value that changes at instants, of the value types `Level`, `Pulses`,
and `Clock`. A producer sets its output during one of its operations; the chip's connections, const data of its `Chip`
type, deliver the change at the operation's instant to each consumer's input and its reaction, which gets its target's
`View`. The core is a model like every other: its clock is an input in the chip's state. The compiler checks the wiring,
which costs nothing where a chip has none.

```text
 producer's operation at t ──► Output::set ──► waves at t along the chip's connections
                                                  │ commit: each input of the wave takes its change
                                                  ▼
                                    each consumer's reaction at t, with its target's View
                                                  │ outputs the reactions set
                                                  ▼
                                    the next wave at t, until a wave changes no input
```

- **producer's operation**: a bus callback of its target, its wake-up at the instant of its slot in the chip's agenda
  ([agenda](agenda.md#how-it-works)), its reaction to a change of one of its inputs, or host code's drive.
- **waves**: the bus's delivery of the changes of one instant, breadth first
  ([The delivery in waves](#the-delivery-in-waves)).
- **reaction**: the consumer's function of the connection, run once per change it takes.

## Concepts
- **Signal**: a value that changes at instants, not a waveform known ahead. Its value types (`Value`, sealed) are
  `Level` (an interrupt line, an enable, a reset), `Pulses` (a trigger), and `Clock` (`sim::time`'s anchored clock).
  `sim::signal` holds them.
- **`Pulses`**: a running count of a trigger's pulses, a wrapping `u32`, that the producer adds to (`Output::pulse`); a
  change carries how many pulses came (`Change::pulses`), so two pulses in one operation are one change, and the
  consumer loses none.
- **Output** (`Output<T>`): the value a producer holds in its state and sets during an operation (`Output::set`). The
  bus delivers the value it holds when the operation ends; a value set and set back within one operation is no change.
- **Input** (`Input<T>`): the consumer's copy of its producer's value as delivered, its last change, and the value it
  held before every change at that change's instant. Only the chip's connections change it.
- **Change** (`sim::signal::Change<T>`): the instant of the operation, the value before, and the value after. A value
  equal to the input's is no change.
- **Connection**: a type implementing `Connect<C>`: its value type, the producer's and the consumer's targets by base
  (`FROM`, `TO`, `None` for a model with no target), and function constants that reach the output, the input, and the
  reaction in the chip's state. `Connection::of` erases it to the function pointers of the framework's delivery; the
  chip lists them in `Chip::CONNECTIONS`.
- **Sample**: `Input::sample` at `t` sees the value from just before `t`, as a flop samples the value from before its
  edge; a sample sees a change at `t` from `t + 1 ps` on.
- **A clock's edges** are no changes: a consumer computes its instants from the clock's value through `sim::time`. Only
  another clock is a change: a new source, divider, or period.

## How it works
### The delivery in waves
- **Where it runs.** After a callback of a target, the leaf delivers along the target's connections, a constant range of
  the list (`Leaf::FROM`), since the chip sorts the list by producer as it sorts the description by base. A target with
  no connection compiles to a leaf with no delivery. The leaf delivers before it returns the callback's fault, so that
  a callback that sets a value and then refuses still delivers.
- **Only where an operation set an output.** Each output counts its sets, and each input keeps the count it saw at its
  last commit (`pending`). After a callback, a wake-up, and a reaction, `set_of` tests each connection of the target's
  range, a constant, and gives those whose output the operation set, a bit each. In a range of more than 64, connections
  64 apart share a bit, and those with no change leave the wave at its commit. Where the operation set none, the bus
  delivers nothing, since only a set output can change an input.
- **A wave** is a set of connections, one bit each by its index in the list. The first wave holds those whose output the
  callback or the wake-ups set, and every connection after `Bus::new` and `Bus::drive`. The wave first commits: each
  connection compares its output's value with its input's, and where they differ, the input takes the `Change` at the
  instant (`Input::take`). No reaction of the wave has run yet, so every input holds the value its producer's operation
  ended with. The connections whose inputs changed stay in the wave, and their reactions run, in the list's order, each
  with the `View` of its consumer's target's bytes, which holds the slot of that target's model. The connections whose
  output the reactions set make the next wave, at the same instant. A wave that changes no input is the last.
- **The size.** A wave is a value of `W` words, and the delivery one generic function (`waves`), of which the compiler
  picks the size for the chip: one word for a list of at most 64 connections, else a bit for each of
  `MAX_CONNECTIONS`. The commit takes bits out of the wave, and the reactions fill the next, so no wave needs
  clearing. The delivery is out of every leaf's line, so that no leaf's frame holds a wave.
- **The list's order changes no result**, loops included: every input of a wave takes its value before any of the wave's
  reactions runs, and only the next wave reads the outputs a reaction sets. The list decides only the order of one
  wave's reactions, which no result sees while `reactions-are-local` holds. A consumer that a change reaches along two
  paths takes it from the shorter one in an earlier wave; a loop back into the producer is one wave more.
- **A loop of models** ends at the first wave that changes no input, since an equal value is no change; no chip code
  decides whether the bus goes on. A loop that never settles never ends, as a ring oscillator doesn't: the bus counts
  no waves.
- **A consumer with no target**, the core, gets a view of no bytes, and its changes start no wave; a change committed
  to it ends the core's run ([agenda](agenda.md#the-early-end)).
- **Compile-time checks** (`All::WIRING`): at most `MAX_CONNECTIONS` connections; each `FROM` and `TO` the base of a
  target or `None`; the list in the order of the producers' bases, those with no target first. `OUTPUT` and `INPUT`
  name one `Self::Value`, so a connection of two value types doesn't compile.

### A reaction's stores
A reaction stores into its target's view, bytes that firmware reads with no callback. The bus keeps the record of an
access (`Bus::changed`): the hull of the addresses that the wake-ups before the callback, the callback, and the
reactions stored, written by each access to a target with connections (`ending_wired`, `finished`), also where its
callback refused. Where a wake-up or a reaction stored, the access answers a recorded `Change`, and the bus's `Code::touched`
tests the record against every target with translated code, not only the access's, so that the bus's tracking discards
code in a consumer's bytes. An access that faults answers no `Change`: on its cold path, on a chip with connections,
models, or masters only, the helper tests the record (`Code::faulted`) before it raises the fault. An address that no
window holds empties the record on a chip with connections (`unrouted`), so that its fault finds none, and so does a
quick access of a watched target that backs no bytes; any other access to a target that delivers nothing keeps the
record.

`Bus::READS_CHANGE` holds where a read can change bytes a fetch reads in a run that goes on after it: a target that
backs bytes has a read callback, or a producer's target has a read callback and a consumer's target backs bytes. A read
that wakes a model or a master, which may change such bytes too, has ended the run and doesn't count
([the patched exit](access-site.md#the-patched-exit)).

### Host code
- `Bus::new` delivers along every connection at instant 0, so each input starts with its producer's value; a
  reaction runs only where an input's value differs from its producer's.
- `Bus::drive` is host code's operation between runs: it sets outputs in the state, and the bus delivers along every
  connection at the bus's now (`Bus::now`), the latest instant it delivered a change at, woke a model or a master at,
  or advanced to (`Bus::advance`). An earlier `advance` changes nothing. `Bus::state_mut` delivers nothing.
- `CortexM::drive` advances the bus to the core's now and then drives, through `TrackedBus::bus_mut`, which
  forgets the translated code, as after any change of the bus outside a run. Host code so changes a value at the core's
  current instant only, after the models due then and before the core's accesses at it.
- Host code reads any signal's value and the agenda's head at any time.

### The core's clock
The core consumes its clock as an `Input<Clock>` in the chip's state, which `CortexMChip::CLOCK` reaches, wired as
any model's input; the core has no target and no reaction. Every test machine (`TestMachine::reset`) takes its clock.

```text
 CortexM: clock, segment = CoreClock, the clock renumbered from the segment's first edge, start, cycles
 run: CLOCK input's value ──changed?──► a segment from its first edge at or after now ──► Budget
 Budget { clock: segment, first: the cycles done on it, cycles: to the run's end }
```

- `CortexM::new` starts on the clock its input holds, its segment from that clock's first edge at or after instant 0,
  its cycles at 0. `CortexM` keeps the clock it runs on, the segment (that clock renumbered from the segment's first
  edge, a `CoreClock`), the cycles at the segment's start, and its cycles; its now is the segment's edge of the cycles
  since the segment's start.
- Each run of `CortexM::run_until` reads the input once, at its start. The same clock runs on; another clock starts a
  segment whose first cycle is its first edge at or after the core's now, so the wait is no cycle and each `Budget`
  holds one anchored clock. A change of the input during a run ends the run at the boundary after the access that
  made it, and the next run switches there ([agenda](agenda.md#the-early-end)).
- `Budget` carries the segment and the core's cycle on it at the run's first cycle: the run's cycle `n` is the
  clock's edge `first + n`. The engine gives each access its instruction's first cycle on that clock, an
  `AccessInstant`, which computes the instant, the clock's edge of the cycle, only where a target uses it as one: at
  denominator 1, as at 160 MHz, a multiplication and an addition; at another, the reciprocal path of `sim::time`, no
  division per access.
- `CortexM::cycles` counts the cycles of every clock the core ran on.

### A count at an access
A model asks its clock's count at an access, `edges.count(access.instant())`, and `Edges` answers from the core's
cycle, with no instant between, where it has the constants of the core's clock.

```text
 CortexM::run_until ── the clock input changed? ──► CoreClock, the clock from its first edge at or after now
      │ Budget: the CoreClock, the core's cycle at the run's start
      ▼
 helper ──► Access { cycle n, &CoreClock }
      │
      ▼
 bus: the target's listed count, made for a stretch from another picosecond? ──► its constants, out of line
      │
      ▼
 callback ──► edges.count(access.instant())
                │ made for this CoreClock, by its value?
                ├─ yes ──► base + n where 1 to 1, else out of line: base + floor((n P + R) / Q)
                └─ no ───► out of line: the count at the Instant
```

- **The constants** (`sim::time`'s `Ratio`). With the core's period `Nc / Dc` ps and the clock's `Nb / Db`, `P / Q` is
  `Nc Db / (Nb Dc)`, reduced. The distance of the core's edge 0 from the clock's, in parts `1 / Q` of an edge, has a
  sign: its whole edges go into `base`, modulo 2^64, and `R` is the rest, from 0 to below `Q`. The count divides by the
  reciprocal of `Q`, and by 128 bits where `n P + R` passes 2^64.
- **Who makes them.** `Edges::count` takes `&self`, so it can't. The chip lists the counts its targets' callbacks ask
  (`Chip::COUNTS`), at most one per target, and the bus makes a listed count's constants before the callback
  (`Edges::follow_at`), after the wake-ups that the access makes. The check is on every read of a target with a model, a
  master, or a connection, and on the general read and write of any other. A count that isn't listed, or that the callback has just started or changed, goes by the instant:
  right, and slower.
- **On the quick path.** An access of a target with no model, no master, and no connection, and one of any other target
  that backs no bytes, answers inside the engine's helper, which keeps no frame
  ([the frameless helper](route.md#the-frameless-helper)). A call on that path, even one
  not taken, brings the frame back, so there the bus asks before the callback whether the listed count's constants are
  of the access's stretch and one to one with it (`Edges::is_one_to_one_at`); then the count is an addition, and the
  compiler drops its calls. Where they aren't, the access leaves with nothing done, as a `General::Whole` answer:
  - of a target with a model, a master, or a connection that backs no bytes, a read goes on in a second function
    (`read_by_call`), whose callback asks the count by a call, at any ratio, and which keeps the frame for it. Only
    where the count has no constants of the stretch yet (`Edges::is_followed_at`) does it go on to the general path,
    which makes them. A write of it doesn't ask: no write of such a target makes constants, on either path, and its
    callback is a call already;
  - of a target with none of the three, the general path makes the constants and the access. So a count on another clock
    than the core's costs such a target each access started twice.

  A count that isn't listed keeps the frame.
- **Whose the constants are.** They hold for one stretch of the core on one clock, a `CoreClock`, and depend on its
  value alone: edge 0's exact instant, at or after the change that began it, and the exact period. So the value is the
  stretch's identity: two stretches of one value have the same constants, on whatever core, machine, or copy of one,
  and two that differ in an edge's instant or its number differ in the value.
- **The comparison.** The count compares the whole value. Where the period and edge 0 are both whole picoseconds, as at
  160 MHz, two words are the value: edge 0's picoseconds and the period's (`CoreClock::period`). Only constants that are
  one to one keep that period to compare in line; any other's comparison (`CoreClock::is`), and that of every field for
  any other clock, is out of line. The bus compares one word, edge 0's picoseconds, to decide whether to make the
  constants: where that word alone matches, they stay another stretch's, and the count goes by the instant, right and
  slower. Two cores that start at one instant on two clocks and share a state are such a case.
- **An `Instant` as an access's**, host code's or a master's ([masters](masters.md#a-masters-wake-up)), is a cycle of
  the clock of 1 ps. The bus makes no constants for it, so that host code's access before a run doesn't keep them from a
  core that starts at instant 0, and a master's leaves the core's.
- **When a clock changes.** The core's clock changes at a run's start alone, and the next stretch's edge 0 is a later
  instant than any stretch's before it that made an access, also after a switch away and back. The access that changes
  the clock input ends the run after its instruction, whose other accesses keep the old stretch and its cycles, which
  still hold. `Edges::change` drops the constants.
- **A clock that starts within a stretch.** Before the clock's edge 0 the count stands still, which the ratio doesn't
  know, and the constants must hold at every access of the stretch, also those of another core behind the first. So
  only a clock whose edge 0 lies at or before the stretch's has any (`Edges::follow`). A count whose clock starts in the
  middle of a stretch goes by the instant until the core's clock next changes ([limits](#limits)).
- **The pairs that keep the instant.** An edge is at its exact value rounded up to 1 ps, and the ratio compares exact
  values. The two differ only where an edge of the model's clock lies after the core's exact edge and at or before its
  rounded one. Where the core's edges lie on whole picoseconds, as at 160 MHz, none does. Else the distances from the
  core's edges to the clock's repeat in steps of the greatest common divisor of the periods, and the ratio holds where
  the smallest distance over 0 is 1 ps or more: for clocks from one anchor, a least common multiple of the frequencies
  up to 10^12 Hz. Every other pair, such as 120 MHz and 999 999 937 Hz, and a constant past its range count by the
  instant.
- **Past the last instant**, 2^64 ps or 213 days, a count at an instant stands still and the ratio counts on; no run
  gets there.

## Guarantees
- A connection of two value types, a base that no target has, a list out of order, or more than `MAX_CONNECTIONS`
  connections doesn't compile.
- Every consumer of a change takes it at the instant of the operation that set it; a sample at that instant sees the
  value before it.
- The list's order changes no input, change, or byte, loops included, while reactions are local.
- A delivery allocates nothing: every value is `Copy` and of a fixed size, the waves' sets are on the stack, and the
  connections are function pointers in const data.
- A chip with no connection pays nothing for the wiring: its leaves are those of a chip without signals.

## Invariants not enforced by types
- **`output-changes-by-set`** (`sim` memory.rs, `pending`): an output's value changes only by `Output::set` or
  `Output::pulse`, each of which counts a set, so that a callback that set no output changes no input and the bus
  delivers nothing after it; a wave holds only connections whose output an operation set, after a reaction and a
  wake-up, too. No type carries it: code can replace an output in a model's state in place, by `Output::new` or an
  assignment of another output, whose count may equal the input's. Exit: a change that no consumer takes until the
  producer's next set; a debug build panics where an output that no set reached differs from its input's value. Tests:
  `an_output_changed_without_a_set_panics`.
- **`from-is-the-producer`** (`sim` memory.rs, `Connect`): a connection's `FROM` is the base of the target whose model
  holds `OUTPUT`, and a model sets an output only in a callback of that target, in its wake-up, for a master in its
  `wake` or its `answer`, or in a reaction of a connection whose `TO` is that target. No type carries it: `FROM` and
  `OUTPUT` are two constants of the chip's author, as a target's base and functions are. Exit: the bus delivers an
  output set elsewhere at the next operation of `FROM`'s target, or never. Tests: none can find a breach from outside;
  the toy chips and the doctests keep it.
- **`changes-in-order`** (`sim` signal.rs, `Input::take`): an input's changes arrive in instant order: a run's accesses
  come in instant order, the wake-ups of an instant before its accesses, but for those of a master that an access starts
  at its own instant, which come after that access at the same instant ([masters](masters.md#a-masters-wake-up)),
  `CortexM::drive` advances the bus to the core's now, at or after every access of its runs, and `Bus::drive` delivers
  at the bus's now, at or after every delivery. No type carries it: an access's instant is the core's, a closure the bus
  calls. Exit: a delivery checks nothing, since a panic reachable from an access costs every access a frame; the bus
  takes an earlier instant as given. Tests: `clock_input.rs` and `a_line_that_host_code_lowers_at_the_halt_stays_low` of
  `sim-model-cortex-m`, `a_drive_delivers_at_the_bus_s_now`.
- **`reactions-are-local`** (`sim` memory.rs, `react_wave`): a reaction changes only its consumer's model (its state,
  its view's bytes, its outputs, its slot) and reads another model only through an input; where one consumer takes two
  changes in one wave, its reactions to them commute. No type carries it: a reaction gets the whole state, as a target's
  functions do. Exit: a breach makes the results of that wave depend on the list's order. Tests:
  `the_list_s_order_changes_no_result_of_a_fan_out`, `the_list_s_order_changes_no_result_of_k6_s_loop`, and the
  order-free rules of `sim-model-bench`'s `sig` models, each with the list swapped.
- **`region-is-the-layout`** ([memory](memory.md#invariants-not-enforced-by-types)), one site more: a delivery makes the
  consumer's view from the bus's region as a leaf does; where the region ends before the layout, a bug of sim, an
  access answers a bus fault and delivers nothing, and `Bus::new`, `Bus::drive`, and `Bus::wake` deliver nothing. Tests:
  `over_a_region_shorter_than_the_layout_nothing_is_delivered`.

## Performance
- The 59 benchmarks of `bench/numbers.toml` without connections: their leaves and generated code are those of a chip
  without signals.
- A change per consumer, on a toy chip of three consumers: about 52 host instructions where the value didn't change,
  about 130 where it changed, a reaction of about 20 among them. A callback that set no output costs its range's
  counts of sets, compared.

## Limits
- External connections aren't built: pins, lines between chips, a UART's lines, edge lists published ahead, decoders,
  analog values, and gating ([external connections](../planned/external-connections/README.md)). An output connects only to an
  input of its own value type, and a consumer that needs another form decodes its input itself.
- An input knows its past back to its last change only. A clock set to another and back at one instant through a loop
  is two changes, which a consumer that restarts a grid at each takes twice.
- A loop of models whose values never settle hangs at one instant, the same on every run; the test's watchdog finds
  it.
- `Bus::now` lags the core between runs: `CortexM::bus().now()` answers the last delivery's or wake-up's instant until
  a drive advances it.
- `CortexM::drive` goes through `TrackedBus::bus_mut`, which discards every translation.
- No trace of a signal's changes.
- On a chip that starts a peripheral's clock source after the core's last change, that clock's counts go by the instant
  for good: right, and slower. No chip in the repository does. The way out is one comparison per access, which answers
  0 before the clock's edge 0, measured when the first chip needs it.

## Decisions
- A signal is a value that changes at instants, and the one event is a change, not a waveform known ahead revised
  from an instant. Why: for levels, clocks, and pulses a change says all a revision would; revisions serve lines
  published ahead, which are external.
- Three value types, `Value` sealed to them, with `Pulses` a running count. Why: a one-cycle pulse as a `Level` set and
  cleared in one operation is no change, and the consumer would lose the pulse.
- An output holds only its value, and `Output::set` takes no instant. Why: the bus knows the operation's instant,
  which a model could get wrong.
- The connections are const data of the `Chip` type, each a `Connect` type erased by `Connection::of` to function
  pointers: no `dyn`, no `unsafe`, no allocation. Why: the compiler knows every connection, the chip names only the
  ends and the reaction, and changes run inside callbacks, a hot path.
- The list follows the producers' bases, producers with no target first, checked at compile time with each `FROM` and
  `TO`. Why: a target's connections are one constant range, and a wrong base would deliver along no range or make a view
  of no target.
- One producer per signal; fan-in is a model. Why: inside a chip several sources reach one line only through logic.
  A route firmware selects is a model's own mux, not a change of the wiring.
- Latency is the producer's and the consumer's; the wire adds none, and a sample sees the value before the instant.
  Why: so the hardware does it, every delay a register or a synchronizer of a model; no order among models at one
  instant.
- Breadth-first waves, each committing all its changes before any reaction runs, not depth-first cascades. Why: one
  snapshot of the pending changes, committed together, so the list's order changes no result
  (`FAILED_APPROACHES.md`, "A commit phase that goes slot by slot").
- No cap on waves. Why: no count tells a loop that settles late from one that never does; a cap that panics ends a
  correct chip, and a cap that stops leaves changes pending past their instant.
- `MAX_CONNECTIONS`, 1 024, one bit per connection in a wave. Why: an output is a function constant with no index, so
  the list's index marks a wave; 1 024 exceeds the STM32U585's lines.
- Waves of two sizes, one word and the most, by one generic function. Why: a stable Rust array can't take its length
  from a generic chip's constant, most chips' lists fit one word, and one form is one thing to test.
- A wave holds the connections whose output an operation set, not a target's whole range. Why: a DMA has a dozen lines, and each
  change of one committed all of them.
- Two changes of one consumer in one wave reach it in the list's order, under `reactions-are-local`, not as one
  reaction per consumer and wave. Why: as in hardware, the two changes are simultaneous, and their order is the
  model's own matter.
- A consumer does its work at delivery, in its reaction, with its target's `View`, not by a slot set to the change's
  instant and the work at its wake-up. Why: a consumer updates its register bytes, which firmware reads without a
  callback; on toy chips of `sigbench`'s shapes the slot-only update cost 390 to 665 host instructions more per
  change.
- The bus delivers after a callback only where an operation set an output. Why: the delivery was about 40 % of every
  timer poll of `sigbench`, and only a set output can change an input.
- `Output` and `Input` are equal and hashed by their values, their counts of sets apart. Why: the counts are the
  bus's bookkeeping of deliveries, and chips that hold the same signals are the same chip.
- A reaction's stores make the access's answer a recorded change, which `Code::touched` tests against every translated
  target: no third kind of `Change`. Why: a reaction's stores may lie in another target than the access's.
- The record isn't emptied at the start of each access: an access to a target with connections writes it before it
  returns, its callback's fault included, and an access to any other target keeps it. Why: emptying it first changes
  nothing there, and a faulted access to a target that delivers nothing may see an earlier record, at worst a discard
  of code that wasn't needed, at a fault.
- Host code changes a value at the core's current instant only, through `Bus::drive` at the bus's now. Why: an input
  keeps only its last change, so a drive ahead of the current instant would lose the changes before it.
- The bus keeps its now (`Bus::now`, `Bus::advance`), and `CortexM::drive` advances it first. Why: `Bus::drive` then
  works on a bus with no core, at an instant the bus knows, not one its caller passes.
- The core's clock is an input in the chip's state (`CortexMChip::CLOCK`), not a field of its configuration. Why: the
  core is a model like every other, on the one wiring mechanism.
- The core runs on its clock input's value at a run's start; a new clock's first cycle is its first edge at or after
  that boundary. Why: a clock is the core's edges, not a value it samples, and each `Budget` keeps one anchored clock.
- `Budget` holds the segment's clock and the core's cycle on it at the run's start. Why: a count's constants hold for
  the segment, where a clock renumbered at each run would make them anew, and a rational period rounds once, from the
  anchor.
- A count at an access translates directly behind `count(access.instant())`, no second method. Why: one way to ask one
  thing; it costs the same.
- `AccessInstant` and `Instant` are two types. Why: the one is valid in its callback, the other is what a model keeps.
- `AccessInstant` comes from an `Instant` and has equality, but no ordering and no automatic conversion. Why: host code
  outside a run has no core's cycle, `Access` keeps its equality, and every other use shows its cost.
- `Edges` holds the reciprocal of its ratio's divisor. Why: `sigbench`'s timers divide by it at each `CNT`.
- Its clock's value tells the constants' stretch, not a number drawn for it. Why: a clock has no state of its
  own, the value is the same in every run and in a copied machine, and a number needs a counter of the process; a core
  and an instant would need a core's id, which no machine has.
- Constants only for a clock that has started by the stretch's edge 0. Why: they then depend on the stretch's value
  alone; made at any access after the clock's edge 0, they gave a wrong count to a second core of an equal clock that
  was still before it.
- `Edges` equals, hashes, and shows by its counting alone. Why: the constants derive from it, and where runs split may
  change nothing that a comparison of two machines sees.
- `Chip::COUNTS` is a list of its own, checked at compile time, not a field of `Target`. Why: every description would
  name it, for the few targets with a clock; a base that no target has would be slow in silence.
- The time arithmetic is only in `sim::time`; no model converts between instants and edges itself. Why: the previous
  implementation's clock bugs were time arithmetic spread over its models.
- No model reads the state of another: models act on each other through the bus and through connections alone. Why:
  there is then one way to write a peripheral, and a DMA's request comes over a line, as on a chip.
- The test whether an operation set an output is a compare and a jump for each connection of its target, the set bits
  gathered out of line. Why: most calls of a master set none, and a DMA has a dozen outputs. An output that marks itself
  in a word of its model would cost less, and its author would have to keep that word
  (`specs/planned/dma/master-outputs.md` at `70e57ea9b`).
- A signal is the interface between two models, not a model's state. Why: a model's discrete state is fields
  (`FAILED_APPROACHES.md`, "Timeline forms for discrete state").
