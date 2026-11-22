# Time model

Crates: `sim-types`, `sim-time`, `sim-periph`, `sim-machine`, `sim-isa-thumb`, `sim-engine`
Read first: [core and machine](core-machine.md)

Simulated time is one global axis in picoseconds, the count of the root clock. Every clock derives from the root
clock by exact ratios, so its edges fall at exact rational instants, each rounded up to whole picoseconds once,
and rounding never adds up. Models describe their timing as timelines ([timelines](timelines.md)), and the
machine's event queue holds one entry per source. Between events the core runs guest code with an exact cycle
budget, and the cost of each instruction comes from a cost table, so the simulation is instruction-accurate, not
cycle-accurate.

```text
 Clock::root(): 1 count = 1 ps
      │ ratio, divide, gate (a form)
      ▼
 Anchored<Clock>: edge n at an exact rational instant, rounded up once (sim-time Ratio)
      │
      ├─► counters, latches, steps ──► timelines of the models
      │                                   │ triggers, output changes
      │                                   ▼
      │                       slot timer queues ──► event queue (one key per source)
      │                       probes, host pins ──┘         │
      ▼                                                     ▼
 processor clock ──► CpuClock cycle times ──► run loop: instant at the earliest key, or a core run up to it
```

## Concepts
- **Simulated time** (`Instant`): an absolute instant in picoseconds since the machine started, a `u64` that
  covers about 213 days; `Instant::ZERO` is the start and `Instant::MAX` an instant that never comes.
  `SimDuration` is a span of it. `Instant + SimDuration`, `Instant - SimDuration`, and `Instant - Instant`
  saturate past the range; `checked_add` and `checked_sub` return `None` there.
- **Frequency** (`Freq`): an exact, reduced fraction `num / den` Hz with 64-bit numerator and denominator, so
  fractional PLL outputs are exact.
- **Root clock** (`Clock::root()`): one edge every 1 ps, never stopped. Every clock is a form over it
  ([timelines](timelines.md#concepts)).
- **Edge grid** (`Ratio` in `sim-time`): the exact rational instants of a clock's edges, edge `j` at
  `(first + j * period) / den` ps, rounded up once.
- **Event queue** (`Agenda` in `sim-machine`): one entry per source (a slot's timer queue, a probe, the host
  pins), each the source's earliest `(time, order)` key.
- **Instant**: the work of the machine at one simulated time: the due entries in one pass, then the commit of
  their changes, until quiet. See [lazy reconciliation](laziness.md#lazy-reconciliation).
- **Cost table** (`CostTable` in `sim-isa-thumb`): the cycles of each instruction class of one core.

## How it works

### Edges and time
A clock form is a ratio to the root clock with gates and prescalers; the framework anchors it at the count and
phase where its form began. The instant of edge `n` and the edge count at an instant `t` are `u128`-exact on the
form's grid ([`sim-time`](../../crates/sim-time/README.md)), and the grid rounds an instant up to whole
picoseconds only when a caller asks for one, so a run split at any instant loses no edge.

### Clock changes
A clock changes only at the commit of clocks of an instant, its quiet point
([timelines](timelines.md#one-source-per-clock)):
- A clock that changes frequency continues from the edge count and phase it reached; its grid starts at the
  change.
- A gated clock holds its count while its gate stays shut. A gate in front of a prescaler restarts the period when
  it opens, so the next edge comes one period after it; a gate behind it only hides the prescaler's edges.
- A counter or a trigger over a changed clock continues from its count at the change; nothing schedules again
  but the triggers whose timeline changed.

### Scheduling
A model never schedules work: it describes how its values change, and the framework schedules the next change of
each watched timeline, a trigger's or an output's, in the slot's timer queue ([timelines](timelines.md)). A
timeline over a clock counts in edges; a `Step` or a `Stamp` names instants, for external devices and physical
delays.

The event queue orders all entries by `(time, order)`. The order of an entry is its key: the slots that master
the bus first, then the others, each group in slot order, and one model's triggers in method order, then its
outputs in port order. So equal times always fire in the same order
([the order of actions](instants.md#the-order-of-actions-in-one-instant)).

### Running the core
Between two events the run loop gives the core a budget: the cycles of the processor clock up to the next
entry of the event queue or the end of the run. Generated code counts the cycles of each instruction, so the core
stops at the first instruction boundary at or after the budget. Every MMIO access knows its exact time from the
cycles counted so far (`RunClock`), made from the cycle times of the processor clock as delivered (`CpuClock`),
without 128-bit arithmetic. A handler that produces outputs ends the block, and the run's instant
delivers them at that access's time, so outputs produced mid-run carry the access time. An interrupt raised by a
handler is such an output; the core takes it in the `on_event` call that follows
([core and machine](core-machine.md)).

When the core doesn't run (powered off, its clock off, or sleeping in `WFI` or `WFE` without a wake-up), time
jumps to the next entry of the event queue.

### Instruction costs
The front-end of each core has a cost table (`sim-isa-thumb` `costs.rs`). The Cortex-M33 table has one cost
class per instruction group of the Cortex-M4 timing table, used as an interim table because the M33 manual
publishes none. While it
translates a block, the front-end writes each instruction's cycles into the instruction's `InstrStart` op, so
the cost of a block is a constant known at translation time. Blocks have at most `max_block_instrs` instructions
(32 by default), which bounds how long a block runs past an event.

## Details and edge cases
- Lazy state: a counter visible to firmware is an anchored counter over a clock input, evaluated when it's
  read, not ticked. A trigger runs work only at a change of its timeline.
- Signals raised at the same time commit together at the end of their instant, and a receiver sees them one
  instant later at the earliest ([instants and nets](instants.md#the-commit)).
- An anchored clock knows no edge before its anchor: `edge_instant` of such an edge is the error `BeforeAnchor`.

## Guarantees
- An edge's instant converts back to its own edge count on every grid, also when the period isn't a whole number
  of picoseconds. The unit tests of `sim-time` (`src/ratio_tests.rs`) and of `sim-periph`
  (`src/time/clock_tests.rs`) check the round trip.
- The same firmware and inputs give the same times and the same event order ([determinism](determinism.md)).

## Limits
- Timing is instruction-accurate, not cycle-accurate: no pipeline, no bus contention.
- Memory wait states aren't modeled: no path element adds cycles yet
  ([machine description](machine-description.md#limits)).
- No busy-poll detection: a polling loop runs instruction by instruction.

## Decisions
- Every clock is an exact ratio to the root clock, and its edges round up to whole picoseconds once. Why: edges
  that coincide in hardware coincide in the simulator, and a run split at any instant loses no edge.
- Frequencies are exact fractions, and a changed clock continues from its count. Why: no drift, also for
  fractional PLLs.
- Instruction-accurate timing with a cost table per instruction class, folded into a constant per block. The
  design target for the error against hardware is about 5 to 15 %; it has no measurement yet.
- Models don't tick: state gets computed when something observes it. Why: no per-cycle work
  ([lazy reconciliation](laziness.md#lazy-reconciliation)).
- `WFI` jumps to the next event. Why: an idle core costs nothing.
