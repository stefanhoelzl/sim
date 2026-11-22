# Time model

Crates: `sim-types`, `sim-time`, `sim-periph`, `sim-machine`, `sim-isa-thumb`, `sim-engine`
Read first: [Core and machine](core-machine.md)

Simulated time is one global axis in picoseconds, derived from the cycle counts of the clock lines. Each clock
line counts the cycles of its current epoch; a frequency change starts a new epoch, so rounding never adds up.
Models schedule work on a clock line in cycles or in simulated time, and the machine's event queue holds one
entry per source. Between events the core runs guest code with an exact cycle budget, and the cost of each
instruction comes from a cost table, so the simulation is instruction-accurate, not cycle-accurate.

```text
 Freq (num/den Hz)
      │
      ▼
 clock line: Clock = epoch (t0, tick0, freq) or off at a frozen count
      │  cycles ◄──► SimTime (ps), 128-bit arithmetic, one rounding
      │
      ├─► receivers' triggers, sorted by cycle ─┐
      │                                         ▼
 slot timers (root time) ──────────────► event queue (one key per source)
 probes, host pins ─────────────────────────────┘     │
                                                       ▼
                         run loop: instant at the earliest key, or a core run up to it
```

## Concepts
- **Simulated time** (`SimTime`): an absolute instant in picoseconds since the machine started, a `u64` that
  covers about 213 days. `SimDuration` is a span of it.
- **Frequency** (`Freq`): an exact, reduced fraction `num / den` Hz with 64-bit numerator and denominator, so
  fractional PLL outputs are exact.
- **Epoch** (`ClockDomain`): the time base of a running clock, `(t0, tick0, freq)`: the instant `t0`, the cycle
  count `tick0` there, and the frequency.
- **Clock** (`Clock`): the time base a clock line delivers: on with its epoch, or off at the cycle count it froze
  at. `Clock::OFF` is off at cycle 0, the value of an unconnected clock input.
- **Clock line** (`ClockLine`): the framework's object of one produced clock. It holds the line's `Clock` and the
  next matches of its receivers' triggers, sorted by cycle. See [one source per clock](clock-one-source.md).
- **Event queue** (`Agenda` in `sim-machine`): one entry per source (a slot's timers, a clock line, a probe, the
  host pins), each the source's earliest `(time, order)` key.
- **Instant**: the work of the machine at one simulated time: the due entries, then event rounds and commit
  phases until quiet. See [lazy reconciliation](laziness.md#lazy-reconciliation).
- **Cost table** (`CostTable` in `sim-isa-thumb`): the cycles of each instruction class of one core.

## How it works

### Cycles and time
A clock domain converts between its cycles and simulated time. The cycle count at instant `t` is
`tick0 + floor((t - t0) * freq / 10^12)`, computed in 128-bit arithmetic (64-bit picoseconds times a 64-bit
numerator). Cycle `n` starts at its exact start rounded up to whole picoseconds (`ClockDomain::time_of`), and
every conversion from an instant back to cycles is the exact inverse on that grid. A conversion rounds once, by
less than 1 ps, and the error never accumulates.

### Clock changes
A clock line changes only at the quiet point of an instant ([one source per clock](clock-one-source.md)):
- A running clock that changes frequency starts a new epoch at the change instant, from the cycle count reached
  there. A partial cycle restarts at the new speed.
- A clock switched off freezes its count. Switched on again, it resumes from the frozen count, and its next cycle
  starts one period after the switch-on.
- Armed triggers keep their cycle numbers; only the line's next expiry time is recomputed, at constant cost.

### Scheduling
A model schedules work in one of two ways ([time functions](time-functions.md)):
- in cycles, with a `Trigger` on a clock input: its next match goes on the clock line, and the line has one entry
  in the event queue;
- in simulated time, with a `Trigger` on `self.sys.time` (root time), for external devices and physical delays:
  its match is a timer of the model's slot.

The event queue orders all entries by `(time, order)`. The order of a trigger is its rank, made from its slot and
its index, so equal times always fire in the same order.

### Running the core
Between two events the run loop gives the core a budget: the cycles of the processor clock up to the next
entry of the event queue or the end of the run. Generated code counts the cycles of each instruction, so the core
stops at the first instruction boundary at or after the budget. Every MMIO access knows its exact time from the
cycles counted so far (`RunClock`). A handler that produces outputs ends the block, and the run's instant
delivers them at that access's time, so outputs produced mid-run carry the access time. An interrupt raised by a
handler is such an output; the core takes it in the `on_event` call that follows
([core and machine](core-machine.md)).

When the core does not run (powered off, its clock off, or sleeping in `WFI` or `WFE` without a wake-up), time
jumps to the next entry of the event queue.

### Instruction costs
The front-end of each core has a cost table (`sim-isa-thumb` `costs.rs`). The Cortex-M33 table has one cost
class per instruction group of the Cortex-M4 timing table, used as an interim table because the M33 manual
publishes none. While it
translates a block, the front-end writes each instruction's cycles into the instruction's `InstrStart` op, so
the cost of a block is a constant known at translation time. Blocks have at most `max_block_instrs` instructions
(32 by default), which bounds how long a block runs past an event.

## Details and edge cases
- Lazy state: a counter visible to firmware is a `Linear` counter over a clock input, computed when it is read,
  not ticked. A timer runs work only on a request or a match.
- Signals raised at the same time are delivered in event rounds and commit phases of that instant, not at once
  ([builder and ports](builder-and-ports.md)).
- An instant before the current epoch of a clock gives the count at the epoch; a count beyond `u64` saturates at
  `Ticks::MAX`.

## Guarantees
- A cycle start converts back to its own cycle at every frequency, also when the period is not a whole number of
  picoseconds. The unit tests of `sim-time` (`clock.rs`) check the round trip.
- The same firmware and inputs give the same times and the same event order ([determinism](determinism.md)).

## Limits
- Timing is instruction-accurate, not cycle-accurate: no pipeline, no bus contention.
- Memory wait states are not modeled: no path element adds cycles yet
  ([machine description](machine-description.md#limits)).
- No busy-poll detection: a polling loop runs instruction by instruction.

## Decisions
- Cycle counts per clock line are the source of truth, and global time is derived from them. Why: a model that
  counts cycles stays exact across frequency changes.
- Frequencies are exact fractions, and each change starts an epoch. Why: no drift, also for fractional PLLs.
- Instruction-accurate timing with a cost table per instruction class, folded into a constant per block. The
  design target for the error against hardware is about 5 to 15 %; it has not been measured.
- Models do not tick: state is computed when something observes it. Why: no per-cycle work
  ([lazy reconciliation](laziness.md#lazy-reconciliation)).
- `WFI` jumps to the next event. Why: an idle core costs nothing.
