# Now: one source of truth for the current instant

Status: draft, not agreed, not measured as a whole. Replaces three counters of the earlier drafts: the budget, the
run's deadline, and the latency word (pipeline.md P7, state-time.md S-5 finding 14, ../planned/memory-access/concept.md (earlier ideas) idea 3 and hole
H3) (guideline-check.md, "time"). Built on state-time.md T-1 (the world clock, R21, R23), R28 (the budget in a
pinned register), advance.md (the agenda), and the mmio spike's decision to charge latency to the budget.

## The concept
At any moment exactly one value says what time it is. Everything else that looks like a clock is a view of it,
computed, never stored a second time.
- **While the core runs** (a run of compiled code or the interpreter), the source is the core's cycle count, held as
  a deadline and a budget: `cycles = deadline - budget`. The budget lives in the pinned register (R28) in native
  code and in a field of the same type in the interpreter.
- **While no run is active** (WFI and the sleep modes, Stop mode with the core clock gated, a debugger stop, between
  runs), the source is the machine's instant in world ticks.

```text
 Running (core clock runs)                      Idle (no run)
 ─────────────────────────                      ─────────────
 deadline (frame word, core cycles)             now: Instant (world ticks)
 budget   (a pinned host register, or the interpreter's field)
 now_cycles = deadline - budget - rest          run start: cycles = edge(now)  ──► Running
 now        = instant_of(now_cycles)            run end:   now = instant_of(cycles) ──► Idle

 views of the one source:
 the run's deadline   = the agenda's minimum, as core cycles (rounded up to the next core edge)
 a model's cycles      = a linear view of now on the model's clock, anchored at its last rate change
 the latency met so far = already in the budget (charged at the access), not a word of its own
```

`rest` is the part of the unit's static cost that the instructions after this one still carry: a unit charges its
whole static cost at entry (pinned spike: 1.5 instructions per entry), so an instruction's own cycle is the
deadline, minus the budget, minus what follows it. The backend knows `rest` per instruction as a constant.

## Latency goes into the budget
A wait state, a cache miss, or a stall makes the access and everything after it later. The access charges the
latency to the budget: a subtract of L from the budget register for a latency known at translation (a flash wait state), the framework's charge
for one known only at run time. A memory access stage answers that with a duration in its clock's cycles or a
crossing (model-api.md, "Memory access stages"); the framework converts it and charges it, so no model code holds a
cycle count or an instant. There is no latency word: since `now` reads
the budget, every later instant in the unit is later by L without a load (mmio spike: built inline; the slow path and
the interpreter charge through the same `CycleBudget`, below). This answers H3 ("latency met charged to the budget or
kept in the latency word, not both").

A charge that crosses the deadline returns the stop answer, so the unit ends at the next instruction boundary: an
instruction never runs past an instant at which something it could observe became due.

## The deadline is a view of the agenda
The agenda (advance.md) holds world instants. The deadline is its minimum converted to core cycles, rounded up to
the next core edge, once per change of the minimum, not per access (lesson: convert once per clock change). A
handler that lowers the agenda's minimum lowers the deadline in place. Lowering it rebases the budget by the same
amount, so `now` stays the same (H3: "a deadline lowered in place rebases the budget"):

```text
 lower(new):  budget -= deadline - new;  deadline = new      now_cycles = deadline - budget: unchanged
```

A negative budget ends the run after the current instruction (the unit checks at its entries and after each charge); a new minimum at "now" also returns the stop
answer. WFI jumps the idle `now` to the agenda's minimum.


Built in the framework-core spike (spikes/core.md): `lower_deadline` from a slow path writes the frame's deadline and
budget words together, so `now` stays; native code spills the pinned budget before a handler entry and reloads it
after (2 instructions per call site); the engine
counts the budget spent, so the instant a slow path sees subtracts any lowering.

## Every other clock is a view
A model sees time in its own clock's cycles (R21, ST-Q1), through timelines only: model code never holds a cycle
count (model-api.md). A clock's cycle count is a linear view of the one source, anchored at its clock's last change
of rate: `anchor_cycles + (now_cycles - anchor_core) * ratio`, in the exact rational form on legacy's `Ratio` grid,
which is the source of truth (R38 Q8). A fixed-point shortcut is valid only over a bounded span and ends there
(state-time.md S-5 finding 3). A clock's rate change re-anchors it and notifies its dependents (a clock is an input,
dependencies.md). The world instant itself is such a view of the core's cycles while running.

Expiries and the anchors of linear forms count the core's cycles since reset (S-5 finding 2), because generated code
compares them with `now_cycles` directly. The framework takes a served value's end from the view's timeline as an
`Instant` and converts it once, when it serves the value. A change of the core clock's rate makes those cached cycle
counts stale. The served values are the framework's derived data, so the framework re-derives their cycle counts
from the instants it keeps, in one pass over the served words. That pass is a named exception to "no loop over a
model's width": it happens only at a core clock change (a few times per boot), never per operation, and its cost is
measured.

The operation record (dependencies.md) holds the instant of the running operation, a handler's or a trigger's; it is
the same "now", read by the framework's timeline operations, never by model code.

## What it replaces
| Earlier | Where | Now |
|---|---|---|
| the latency word in the frame, added by slow paths and read by the instant op | pipeline.md P7, state-time.md S-5 finding 14 | the budget charge |
| "now" as `deadline - budget + offset` plus the latency word | ../planned/memory-access/concept.md (earlier ideas) idea 3 | `deadline - budget - rest` |
| the deadline as a field the run loop computes from a scan of models | legacy run loop, mmio and irq spikes | a view of the agenda's minimum |
| the legacy `RunClock` with a run total and an inside-the-run position | legacy engine | one `CycleBudget` per run, the only writer of deadline and budget |

## Types
| Invariant | Type |
|---|---|
| exactly one source of "now" at a time | `MachineTime` is an enum: `Running(CycleBudget)` or `Idle(Instant)`; run start and end are its only transitions, and each converts once |
| the budget and the deadline change together | `CycleBudget` owns both; its methods are `now()`, `charge(CycleCount)`, `lower_deadline(CycleAt)`, `stall_until(CycleAt)`; outside native code nothing else writes them, and native code writes the budget register only by the backend's emitted charge and check, which the `FrameLayout` contract covers |
| native code and the runtime agree on where the deadline and the budget live | one `FrameLayout` type that the backend and the runtime both read, with a contract test (lesson: a layout built separately wrote into unrelated fields) |
| a point isn't an amount | `CycleAt` is a point on the core's cycle line, `CycleCount` an amount; `Instant` a point in world ticks, `SimDuration` an amount (the coding guidelines' unit names); a point minus a point is an amount, a point plus an amount a point, nothing else compiles |
| an instant isn't a cycle count | the conversion is a method of the clock's anchor, never a cast |
| the machine's now never runs backwards | `now()` is derived from the deadline and the budget, and both writers keep it: a charge only adds, `lower_deadline` rebases the budget so `now()` is unchanged; the precondition that the new deadline is at or after `now()` is an invariant not enforced by types, `deadline-not-past` |
| a clock's construction can fail | a model's clock is checked when the machine is built, and a bad one is the builder's `Result` error |

## Invariants not enforced by types
- **`deadline-not-past`:** `lower_deadline` gets a point at or after `now()`. Why no type: the agenda's minimum is a
  run-time value. Exit: none. Tests: a property test that lowers at every cycle offset of a unit; split runs.
- **`budget-spilled-around-calls`:** native code stores the pinned budget register into the frame before every
  handler or helper entry and reloads it after, so a slow path's `lower_deadline` and charges reach the run. Why no
  type: register allocation in generated code. Exit: none. Tests: the core spike's case with the reload switched off
  breaks time; a property test lowers the deadline from every slow path. `now` in a slow path is the one formula
  `deadline - budget - rest` with the budget the frame holds after the spill; the engine's count of budget spent is
  that same value, so a lowering is subtracted once (core spike bug 7).

## Costs
Built and measured in the framework-core spike (spikes/core.md): the slow-path `lower_deadline`, the spill and reload
(2 instructions per call site), the budget charge inline (mmio spike). Still to measure, with the FLASH and ICACHE
features (R40 item 10): the wait-state charges in the slow path and the interpreter, and the re-derivation of every
served word at a core clock change.

## Open
- The order of the charge and the access for a latency known only after the access (a cache miss on a read): the
  value is read at the access's start instant or its end instant. The timing convention decides; this draft assumes
  the value at the end.
- Several guest cores (R25, designed for): each core has its own `CycleBudget`; the machine's agenda and the idle
  `now` stay one. Not built.
