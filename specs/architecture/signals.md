# Signals and the wiring

Crates: `sim`, `sim-engine`, `sim-model-cortex-m`, `sim-model-bench`
Read first: [coding guidelines](coding-guidelines.md), the exact clocks of [`sim::time`](../../crates/sim/src/time.rs)

Models of one chip interact in two ways: a model answers the bus through its view, and a model produces a signal that
other models consume, as a clock source feeds its peripherals, a peripheral's interrupt line feeds the core, and a
timer's trigger feeds another timer. A signal between two models is a `Digital`: high and low over time, known ahead
as far as its producer knows it. A producer sets a line of its outputs during one of its operations; the chip's
connections, const data of its `Chip` type, deliver the change at the operation's instant to each consumer's input and
its reaction, which gets its target's `View`. The core is a model like every other: its clock is an input in the
chip's state. A board joins a chip with models outside it, by the same connections ([Boards](#boards)); a pin of the
chip and a pin of another model meet at a net, each by a pad ([pads and nets](pads.md)). The compiler checks the
wiring, which costs nothing where a chip has none.

```text
 producer's operation at t ──► Outputs::set, a mark ──► waves at t along the marked lines' connections
                                                  │ commit: each input of the wave takes its change
                                                  ▼
                                    each consumer's reaction at t, with its target's View
                                                  │ lines the reactions set
                                                  ▼
                                    the next wave at t, until a wave changes no input
```

- **producer's operation**: a bus callback of one of its targets, its wake-up at the instant of its slot in the chip's
  agenda ([agenda](agenda.md#how-it-works)), its reaction to a change of one of its inputs, or host code's drive.
- **waves**: the bus's delivery of the changes of one instant, breadth first
  ([The delivery in waves](#the-delivery-in-waves)).
- **reaction**: the consumer's function of the connection, run once per change it takes.

## Concepts
- **Signal**: what one model produces and others consume, a value of a type that `Value`, sealed, holds for: `Digital`,
  and at a net `PadOutput` and `PadInput` ([pads and nets](pads.md)). A producer changes it at instants; between two
  changes it moves by itself, as its value says. `sim::signal` holds the types.
- **`Digital`**: a line's level at every instant, in a closed form of 64 bytes ([Digital signals](#digital-signals)). An
  interrupt line, an enable, a trigger, and a clock are each one.
- **Edge**: a move of the level, `Level::Low` or `Level::High`. The edges a signal has ahead are no changes: a consumer
  computes their instants from the signal. Only another signal is a change: a new level, source, divider, or period.
- **Outputs** (`Outputs<T, N, W>`): the values of a producer's `N` lines, in its state, with a mark per line, 64 to each
  of `W` words. The producer sets a line during an operation (`Outputs::set`), which marks it. The bus delivers the
  value a line holds when the operation ends; a value set and set back within one operation is no change.
- **Outputs of two kinds** (`PinOutputs<N, M, W>`): the outputs of a model with pins: `N` signals into the chip and `M`
  pads to nets, each numbered from 0, with one list of marks, the signals' first.
- **Producer**: a type implementing `Producer<C>`, the one place that names a model's outputs: their type, the model
  (`MODEL`, `None` for host code), and the function that reaches them in the chip's state.
- **Consumer**: a type implementing `Consumer<C>`, the one place that names an input: its value type, the model
  (`MODEL`, `None` for the core), the function that reaches the input in the chip's state, and the reaction.
- **`ModelId`**: how an end names its model: by the base of one of its targets (`Target`), or by its name (`Name`),
  for a model with no target. A consumer's `Target` is also the one whose bytes its reaction's view holds.
- **Input** (`Input<T>`): the consumer's copy of its producer's signal as delivered, its last change, and the whole
  signal it held before every change at that change's instant. Only the chip's connections change it.
- **Change** (`sim::signal::Change<T>`): the instant of the operation, the signal before, and the signal after. A
  signal equal to the input's is no change.
- **Connection**: from a line of a producer to a consumer of the same value type, `Connection::of::<P, LINE, K>()`,
  which erases the two ends to the function pointers of the framework's delivery; the chip lists its connections in
  `Chip::CONNECTIONS`.
- **External model, net, board**: a model outside the chip; an external line, itself a model, which joins what its pads
  do to one signal or voltage (`Net<N>`); and the chip, its external models, and its nets as one machine (`Board`).
- **Sample**: `Input::sample` of a `Digital`, and `Pad::sample`, at `t` sees the level from just before `t`, as a flop
  samples the value from before its edge; a sample sees a change at `t` from `t + 1 ps` on.
- **Edge input, clock input**: the two ways a consumer reads a change, its own choice
  ([Edge inputs and clock inputs](#edge-inputs-and-clock-inputs)).

## How it works
### Digital signals
A producer makes one of five signals, on the ticks of a `Clock`:

| Made by | The level | `rises` |
|---|---|---|
| `Digital::hold`, `LOW`, `HIGH` | one level | `Rises::None` |
| `Digital::clock` | high at each edge of the clock, low half a period later, endless | the clock |
| `Digital::pulse` | high for one cycle: a trigger | its clock, one edge |
| `Digital::periodic` | a count of periods, or endless ones, each of active ticks and then rest ticks, from an idle level | a clock and a count |
| `Digital::bits` | the bits of a `Word`, 1 to 64, between two levels | `Rises::Irregular` |

- **The questions.** `level_before` and `level_from` answer the level just before an instant and from it on; `next_edge`
  answers the first edge after an instant. Each computes the tick's number from the instant by one division and the
  answer from that number, with no step per tick or bit.
- **Two ticks at one instant.** An instant is the exact value rounded up, so a fall may share the instant of its own
  rise or of the next one where a clock's period is below 2 ps. The level from the instant on is the later tick's, and
  `next_edge` answers only an edge that the line shows for 1 ps (`Clock::shown_rise`, `Clock::shown_fall`).
  `rises` and `Edges` count every rise all the same: they're the clock's edges.

### Edge inputs and clock inputs
- **An edge input**, such as a trigger, a pin, or an interrupt line, takes `Change::edge`: the level that the change
  itself moves the line to, from the level the signal before it has from the change's instant on. It reads the edges
  that the signal after the change has ahead by `Digital::next_edge`.
- **A clock input** counts rises with `Edges` ([the timed filters](agenda.md#the-timed-filters)): those of the signal
  before the change up to its instant, then those of the signal after it that lie after its instant. A jump of the level
  at a switch of clocks is an edge for an edge input and no rise for a clock input.
- **An edge at the change's very instant** counts for both where the signal before the change has it. Where the signal
  after the change has it, it's an edge for an edge input, `Edges` doesn't count it, and it's a cycle of a core whose
  now is that instant.
- **A signal cut short.** An input keeps the whole signal before its last change, so that a consumer asks for its levels
  at earlier instants, as a decoder of a frame that its sender stopped does.

### The delivery in waves
- **Where it runs.** After a callback of a target, the leaf delivers along the connections of the lines that it set.
  The chip sorts the list by producer as it sorts the description by base, so a model's connections are a constant
  range of it (`Wiring::from`). A target whose model has no connection compiles to a leaf with no delivery. The leaf
  delivers before it returns the callback's fault, so that a callback that sets a value and then refuses still
  delivers.
- **One place per model.** A model has one place in the wiring, whichever of its targets an operation goes to: the
  index of its first target, or one past every target for a model with a name. The place leads to its marks and its
  connections, as its index in `Chip::MODELS` leads to its slot. A master's place is its target's. A target that no
  `Model` and no `Master` lists is a place of its own, without a slot.
- **Only along the lines an operation set.** After a callback, the bus reaches the marks of the model's outputs
  through one of its connections, and delivers nothing where no line with a connection has a mark (`marked`), since
  only a set line can change an input. Else it takes the marks (`gather`): `Wiring` holds, per model, the words of
  marks that have a line with a connection, each with a mask of those lines, the first connection of each line, and
  the next connection of the same line of each connection. So the cost follows the lines set and their connections,
  not the model's connections. A mark of a line with no connection stays, and nothing reads it. A target's leaf and a
  wake-up have their model's place, and so its words of marks, as constants. The
  delivery after a callback or a master's call (`deliver`) is a function per target and per master; the models that
  wake at one instant share one delivery (`wake_instant`).
- **A wave** is a set of connections, one bit each by its index in the list. The first wave holds the connections of the
  lines that the model set after a callback, or the woken models after a wake-up, and every connection, whatever the
  marks, after `Bus::new` and `Bus::drive` (`deliver_every`). The wave first commits: each connection compares its
  line's value with its input's, and where they differ, the input takes the `Change` at the instant (`Input::take`). A
  change from a level to a level compares and copies the levels alone, and the reaction gets such a copy. No
  reaction of the wave has run yet, so every input holds the value its producer's operation ended with. The connections
  whose inputs changed stay in the wave, and their reactions run, in the list's order, each with the `View` of its
  consumer's target's bytes, which holds the slot of that target's model. The compiler makes a function of each reaction
  (`stepped`), with the view, the slot, and the words of marks as constants. The connections of the lines that the
  reactions set make the next wave, at the same instant. A wave that changes no input is the last, and an empty one has
  no commit.
- **The size.** A wave is a value of `W` words, and the delivery one generic function (`waves`), of which the compiler
  picks the size for the chip: one word for a list of at most 64 connections, two for at most 128, else a bit for each
  of `MAX_CONNECTIONS`. The delivery has two waves, which change places: the commit and the reactions take the bits out
  of the one, and the reactions fill the other, with no clearing and no copy. The delivery is out of every leaf's
  line, so that no leaf's frame holds a wave.
- **The list's order changes no result**, loops included: every input of a wave takes its value before any of the wave's
  reactions runs, and only the next wave reads the lines a reaction sets. The list decides only the order of one
  wave's reactions, which no result sees while `reactions-are-local` holds. A consumer that a change reaches along two
  paths takes it from the shorter one in an earlier wave; a loop back into the producer is one wave more.
- **A loop of models** ends at the first wave that changes no input, since an equal value is no change; no chip code
  decides whether the bus goes on. A loop that never settles never ends, as a ring oscillator doesn't: the bus counts
  no waves.
- **A consumer with no model**, the core, gets a view of no bytes, and its changes start no wave; a change committed
  to it ends the core's run ([agenda](agenda.md#the-early-end)). A model with a name gets a view of no bytes too,
  which holds its slot, and its changes start waves and end no run.
- **Compile-time checks.** `Connection::of` takes a `LINE` below the producer's count of lines, and ends whose `MODEL`
  is a target's base, the name of a model, or `None`; its error names the connection. The producer's outputs have lines
  of the type of the consumer's input (`Carries`), so a connection of two value types doesn't compile; where the outputs
  have two kinds of lines, that type picks the kind, whose count of lines `LINE` is below.
  The wiring (`All::WIRING`) takes at most `MAX_CONNECTIONS` connections, in the order of their producers: those with
  no model, then those with a target, by the base of their model's first target, then those with a name, in the order
  of `Chip::MODELS`. `Outputs::new` and `PinOutputs::new` take at most 64 lines per word of marks.

### Boards
A chip's author writes the chip alone and gives the ends of its pins, a `Producer` and a `Consumer` each. A `Board`
names that chip, and adds the external models and the nets (`Board::MODELS`) and its own connections
(`Board::CONNECTIONS`). It holds the chip's state in its own, which `Board::chip` and `Board::chip_mut` reach, and
names the chip's ends through `OnChip`; the core's interrupt lines are ends on every chip, so a board names `Line<N>`
itself ([interrupts](interrupts.md#interrupt-lines)).

```text
 Board: chip ─────────► the chip's lists, each entry over the board's state (`Lifted`) ──┐
        MODELS        ───────────────────────────────────────────────────────────────────┼──► its lists as a Chip
        CONNECTIONS   ───────────────────────────────────────────────────────────────────┘    (`Merged`)
```

- **Every board is a chip**: `Board` implements `Chip`, and `CortexMChip` where its chip does, so one bus, one agenda,
  and one delivery run a chip alone and on a board. Its targets, masters, interceptors, and counts are the
  chip's, its models the chip's and then its own, and its connections both lists, which the compiler sorts by
  producer, one producer's the chip's first; the board's list so has any order. A master's slot follows the models of
  both.
- **The chip's entries** take the chip's state, so the compiler makes a function over the board's state of each: it
  reaches the chip's state by `Board::chip_mut` and calls the entry, a constant, so that the call folds away. A chip
  with models that have a name goes onto a board as any other.
- **Bounds**: `MAX_TARGETS` holds for the models of the chip and the board together, and `MAX_CONNECTIONS` for their
  connections. A board's model has a name, one that no model of the chip has, since the targets are the chip's.
- **A board's lists** start arrays of the least of 16, 64, 256, or the bound's entries that hold them.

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
- `Bus::drive` is host code's operation between runs: it sets lines in the state, and the bus delivers along every
  connection at the bus's now (`Bus::now`), the latest instant it delivered a change at, woke a model or a master at,
  or advanced to (`Bus::advance`). An earlier `advance` changes nothing. `Bus::state_mut` delivers nothing.
- `CortexM::drive` advances the bus to the core's now and then drives, through `TrackedBus::bus_mut`, which
  forgets the translated code, as after any change of the bus outside a run. Host code so changes a value at the core's
  current instant only, after the models due then and before the core's accesses at it.
- Host code reads any signal's value and the agenda's head at any time.

### The core's clock
The core consumes its clock as an `Input<Digital>` in the chip's state, which `CortexMChip::CLOCK` reaches, wired as
any model's input; the core has no `ModelId` and no reaction. Every test machine (`TestMachine::reset`) takes its
clock.

```text
 CortexM: clock, segment = CoreClock, its rises from the segment's first one, edges = how many, start, cycles
 run: CLOCK input's signal ──changed?──► segment from its first rise at or after now ──► rises left?
                                                                                        │ yes      │ no
                       Budget { clock: segment, first: the cycles done on it,  ◄────────┘          ▼
                                cycles: to the run's end or the last rise }          now = the run's end
```

- The core uses a cycle at each rise of its clock input (`Digital::rises`). `CortexM::new` starts on the signal the
  input holds, its segment from the first rise at or after instant 0, its cycles at 0. `CortexM` keeps the signal it
  runs on, the segment (the clock of its rises renumbered from the segment's first one, a `CoreClock`), how many rises
  the segment has, the cycles at the segment's start, and its cycles; its now is the segment's edge of the cycles since
  the segment's start.
- **With no rise left**, on a level or past the last period of a signal that ends, the core uses no cycle. Its now goes
  on with the chip's time, from run's end to run's end: the models wake, and a change of the clock input starts the next
  segment there. An instruction that starts at the last rise runs to its end and uses all its cycles, and the core's now
  is that rise's instant, since no edge follows it.
- Each run of `CortexM::run_until` reads the input once, at its start. The same signal runs on; another one starts a
  segment whose first cycle is its first rise at or after the core's now, so the wait is no cycle and each `Budget`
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
- A connection of two value types, a line past its producer's of that type, a base that no target has, a name that no
  model has, a chip's list out of order, more than `MAX_CONNECTIONS` connections, or more lines than marks doesn't
  compile.
- A chip gives the same results alone and on a board whose connections change none of its inputs.
- Every consumer of a change takes it at the instant of the operation that set it; a sample at that instant sees the
  level before it.
- `Digital`'s answers are exact at every instant, whatever the ticks between, and cost no step per tick.
- The list's order changes no input, change, or byte, loops included, while reactions are local.
- A delivery allocates nothing: every value is `Copy` and of a fixed size, the waves' sets are on the stack, and the
  connections are function pointers in const data.
- A chip with no connection pays nothing for the wiring: its leaves are those of a chip without signals.

## Invariants not enforced by types
- **`output-changes-by-set`** (`sim` signal.rs, `Outputs::set`, `PinOutputs::set_signal`, `PinOutputs::set_pad`): a
  line's value changes only by these, which mark it, so that the bus finds every changed line by its mark. No type
  carries it: code can replace the outputs in a model's state in place, by a new or another value, whose marks aren't
  those of the lines that changed. Exit: a change that no consumer takes until the producer's next set of that line, or
  host code's next drive, which delivers along every connection. Tests: none can find a breach from outside; no model
  replaces its outputs.
- **`from-is-the-producer`** (`sim` memory.rs, `Producer`): a producer's `MODEL` is the model that holds its
  `OUTPUTS`, and a model sets a line only in a callback of one of its targets, in its wake-up, for a master in its
  `wake` or its `answer`, or in a reaction of a consumer whose `MODEL` names it. No type carries it: the two are
  constants of the author, as a target's base and functions are. Exit: the bus delivers a line set elsewhere at the next
  operation of the model that `MODEL` names, or never. Tests: none can find a breach from outside; the toy chips and the
  doctests keep it.
- **`one-producer-per-model`** (`sim` memory.rs, `Bus::new`): the connections from one model name one producer's
  outputs, since the bus takes the model's marks through one of them. No type carries it: two `Producer` types may
  name one model, by one of its targets or by two. Exit: a debug build's `Bus::new` panics; a release build delivers
  no line of the second one after an operation. Tests: `two_producers_of_one_base_panic`,
  `two_producers_at_two_targets_of_one_model_panic`.
- **`one-connection-per-input`** (`sim` memory.rs, `Bus::new`): an input has one connection, since each connection
  gives it its own line's value. No type carries it: two `Consumer` types may reach one input, or two connections name
  one consumer, one the chip's and one the board's. Exit: a debug build's `Bus::new` compares the inputs' addresses
  and panics; in a release build the input ends with the value of the line that a delivery visits last. Tests:
  `a_board_s_connection_into_a_connected_input_panics`.
- **`core-clock-is-periodic`** (`sim-model-cortex-m` lib.rs, `segment_of`): the signal of a core's clock input is a
  level or periodic, since a `Budget` holds one clock, and the rises of a word's bits are no clock's edges. No type
  carries it: a clock input is a `Digital` as any other. Exit: the core panics at its construction or at the run that
  finds the signal. Tests: `a_core_on_the_bits_of_a_word_panics`.
- **`changes-in-order`** (`sim` signal.rs, `Input::take`): an input's changes arrive in instant order: a run's accesses
  come in instant order, the wake-ups of an instant before its accesses, but for those of a master that an access starts
  at its own instant, which come after that access at the same instant ([masters](masters.md#a-masters-wake-up)),
  `CortexM::drive` advances the bus to the core's now, at or after every access of its runs, and `Bus::drive` delivers
  at the bus's now, at or after every delivery. No type carries it: an access's instant is the core's, a closure the bus
  calls. Exit: a delivery checks nothing, since a panic reachable from an access costs every access a frame; the bus
  takes an earlier instant as given. Tests: `clock_input.rs` and `a_line_that_host_code_lowers_at_the_halt_stays_low` of
  `sim-model-cortex-m`, `a_drive_delivers_at_the_bus_s_now`.
- **`reactions-are-local`** (`sim` memory.rs, `stepped`): a reaction changes only its consumer's model (its state,
  its view's bytes, its outputs, its slot) and reads another model only through an input; where one consumer takes two
  changes in one wave, its reactions to them commute. No type carries it: a reaction gets the whole state, as a target's
  functions do. Exit: a breach makes the results of that wave depend on the list's order. Tests:
  `the_list_s_order_changes_no_result_of_a_fan_out`, `the_list_s_order_changes_no_result_of_k6_s_loop`, and the
  order-free rules of the models of `sim-model-bench`'s `board`, each with the list swapped.
- **`region-is-the-layout`** ([memory](memory.md#invariants-not-enforced-by-types)), one site more: a delivery makes the
  consumer's view from the bus's region as a leaf does; where the region ends before the layout, a bug of sim, an
  access answers a bus fault and delivers nothing, and `Bus::new`, `Bus::drive`, and `Bus::wake` deliver nothing. Tests:
  `over_a_region_shorter_than_the_layout_nothing_is_delivered`.

## Performance
- The 59 benchmarks of `bench/numbers.toml` without connections: their leaves and generated code are those of a chip
  without signals.

## Limits
- A signal between two models of a chip is a `Digital`; a voltage is on a net only ([pads and nets](pads.md)).
- A board has one chip.
- The wake-up of a model with several targets reaches the bytes of the first one only.
- A clock whose period is 2^64 ps or more, 213 days, stays high after its edge 0: `sim::time` keeps no such period's
  length.
- An input knows its past back to its last change only, with the signal before it. A clock set to another and back at
  one instant through a loop is two changes, which a consumer that restarts a grid at each takes twice.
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
- A signal says ahead what its producer knows, and the one event is a change of that. Why: a
  pulse, a clock, a frame, and a waveform are each one change, not one per edge, and a consumer asks for the level or
  the edge it needs.
- One digital type for levels, triggers, and clocks. Why: a pin carries each of them, and a consumer picks how it reads
  the line, as an edge input or as a clock input.
- A trigger is a pulse of one cycle, not a running count. Why: it's what the line does; two triggers of one model in
  one cycle are one on the chip too.
- The forms are private and few, each with its answers in closed form, in 64 bytes. Why: a delivery copies the signal,
  and a list of edges would allocate or cap.
- `Digital::clock` keeps the clock of the rises, not ticks at twice its rate. Why: a core and a timer need the rises,
  and only a consumer that asks for a level computes a fall.
- A line holds only its signal, and `Outputs::set` takes no instant. Why: the bus knows the operation's instant,
  which a model could get wrong.
- A model's outputs are one `Outputs` with a mark per line, for one line too. Why: the bus visits only the connections
  of the lines set, so a write of a port of 16 pins with hundreds of connections costs what it changes; a second
  mechanism for one output saves 33 host instructions per write.
- The bus reads the marks of a mask whose lines lie in one byte by that byte, any other by the word. Why: the compiler
  sets the mark of a constant line by a store of its byte, and a load of the whole word right after it waits until the
  store is in the host's cache, 3 % of `dmabench-list`'s cycles; read by the byte everywhere, a store that changes 16
  pins costs 8 % more host instructions.
- `Producer` names a model's outputs, their model, and their count of lines once, `Consumer` an input, its model, and
  its reaction, and a connection names the two and a line. Why: the compiler checks the line; marks and outputs named
  apart could differ, which would lose changes; and a board connects to the ends that the chip's author named.
- An input keeps the whole signal before its last change. Why: that signal moved by itself, and a decoder of a frame cut
  short asks for its levels.
- The connections are const data of the `Chip` type, their ends erased by `Connection::of` to function pointers: no
  `dyn`, no `unsafe`, no allocation. Why: the compiler knows every connection, the chip names only the ends, and
  changes run inside callbacks, a hot path.
- The list follows the producers, checked at compile time with each `MODEL`. Why: a model's connections are one
  constant range, and a wrong base or name would deliver along no range or make a view of no target.
- A board has one chip and external models, not two chips. Why: an external model shares the chip's agenda, where a
  second core needs a synchronization of its own, since each can change a pin at any instruction.
- A board is a chip by one blanket implementation, its lists merged by the compiler, not a second bus beside the
  chip's. Why: one agenda and one delivery order every change, and the chip's code and its cost stay the same as
  alone.
- A model with no target has a name, not a base that no window holds. Why: an address would claim a place on the bus,
  and a wrong name doesn't compile.
- The compiler sorts a board's connections, while a chip's author sorts the chip's. Why: a board's author doesn't see
  the chip's list, which the board's go between.
- The outputs of a model with signals and pads are one value, `PinOutputs`, with one list of marks. Why: a model has one
  producer, so that the bus finds its marks at one place; the consumer's type picks the kind of line.
- One producer per signal; fan-in is a model, on a board a net. Why: inside a chip several sources reach one line only
  through logic. A route firmware selects is a model's own mux, not a change of the wiring.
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
- Waves of three sizes, one word, two, and the most, by one generic function. Why: a stable Rust array can't take its
  length from a generic chip's constant, most chips' lists fit one word, and one form is one thing to test. A chip's list
  with its board's fits two: with the bench machine's 88 connections in 16 words, `dmabench`'s windows rise by up to
  43 %.
- A delivery copies no wave. Why: it writes a wave's words one by one, and a copy loads two at once, for which the host
  waits until both stores are in its cache; with a copy per wave, the windows of `dmabench` whose peripherals signal
  each other take up to 19 % more cycles at the same instructions.
- Two changes of one consumer in one wave reach it in the list's order, under `reactions-are-local`, not as one
  reaction per consumer and wave. Why: as in hardware, the two changes are simultaneous, and their order is the
  model's own matter.
- A consumer does its work at delivery, in its reaction, with its target's `View`, not by a slot set to the change's
  instant and the work at its wake-up. Why: a consumer updates its register bytes, which firmware reads without a
  callback; on toy chips of `sigbench`'s shapes the slot-only update cost 390 to 665 host instructions more per
  change.
- The bus delivers after a callback only where an operation set a line. Why: the delivery was about 40 % of every
  timer poll of `sigbench`, and only a set line can change an input.
- The delivery after a callback is a function per target and per master, not one per chip that takes the model's marks.
  Why: each reads its words of marks and its lines as constants; with one per chip, the windows of `dmabench` whose peripherals signal
  each other rise by up to 2 %.
- A commit compares and copies the levels of a change of levels, not two whole signals. Why: most changes are of
  levels, two bytes of a signal's 64; whole, a change costs about 50 host instructions more.
- `Outputs` are equal and hashed by their values, their marks apart. Why: the marks are the bus's bookkeeping of
  deliveries, and chips that hold the same signals are the same chip.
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
- The core runs on its clock input's signal at a run's start; a new clock's first cycle is its first edge at or after
  that boundary. Why: a clock is the core's edges, not a value it samples, and each `Budget` keeps one anchored clock.
- A core whose clock has no rise left stands still while the chip's time goes on. Why: so the chip does it, a stopped
  clock, and a model or host code can start it again; the instant of a next cycle that never comes is no instant.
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
- Constants only for an endless clock that has started by the stretch's edge 0. Why: they then depend on the stretch's
  value alone; made at any access after the clock's edge 0, they gave a wrong count to a second core of an equal clock
  that was still before it. The rises of a level, a word, or a signal that ends are no such clock's, and go by the
  instant.
- `Edges` equals, hashes, and shows by its counting alone. Why: the constants derive from it, and where runs split may
  change nothing that a comparison of two machines sees.
- `Chip::COUNTS` is a list of its own, checked at compile time, not a field of `Target`. Why: every description would
  name it, for the few targets with a clock; a base that no target has would be slow in silence.
- The time arithmetic is only in `sim::time`; no model converts between instants and edges itself. Why: the previous
  implementation's clock bugs were time arithmetic spread over its models.
- No model reads the state of another: models act on each other through the bus and through connections alone. Why:
  there is then one way to write a peripheral, and a DMA's request comes over a line, as on a chip.
- A signal is the interface between two models, not a model's state. Why: a model's discrete state is fields
  (`FAILED_APPROACHES.md`, "Timeline forms for discrete state").

## Evidence
The measurements behind `Digital`, the marks, and boards, and the variants that lost, are at commit `6fec02ba8`, in
`specs/planned/external-connections/`: `spike-report.md` and `board-report.md`.
