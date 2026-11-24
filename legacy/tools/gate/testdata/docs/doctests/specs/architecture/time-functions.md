# Time functions

Crates: `sim-periph`, `sim-regs-macro`, `sim-machine`, `sim-periph-stm32`, `sim-periph-generic`, `sim-cortex-m`
Read first: [Ports](ports.md), [time model](time-model.md), [laziness](laziness.md)

A model keeps time-dependent state as a description of its future, not as a value it updates. A flag that rises
at a counter's overflow is a `Rising` step at that cycle; the model's `#[output]` returns the description, and
register reads evaluate the same description at the access time. The framework derives every delivery from the
description, so no model code runs at the change and nothing runs at all where nobody observes it. Work with
side effects, such as a DMA beat or the end of a UART frame, is a reaction to a trigger: a named reaction whose
filter on an input, such as "cycle 1000 of `kernel_clock`", is model state that the framework solves ahead.

```text
 handler (register write, reaction)
   │ writes cycle-valued state and trigger filters
   ▼
 framework after the handler
   ├─ triggers: next match of each filter, in closed form ──► clock line or root-time queue
   │                                                            │ at the match: #[on(self.t)] runs
   └─ consumed #[output]: description ──► value, next change ──► entry on the line
                                                                │ at the change: the known value
                                                                ▼ is delivered, no model code runs
 register read at t: the same description, evaluated at t
```

## Concepts
- **Input**: what a model reacts to or counts on. There are three kinds:
  - **external**: a port field, wired from another component (`kernel_clock: Input<Clock>`, `reset:
    Input<Reset>`, an event input);
  - **system**: root time, `self.sys.time` (`RootTime`; it needs the `sys: Sys<Self>` field);
  - **internal**: an own clock of the model, `self.hclk()` for a `#[clock]` method.
- **Reaction**: `#[on(self.input)] fn name(&mut self, req: &InputRequest<V>)` runs for every delivery of the
  input; `#[on(self.trigger)]` names a `Trigger` field and runs when its armed filter matches.
- **`Trigger`** (`sim-periph`): a field that is a named reaction whose filter is set at run time: `arm(filter)`,
  `arm_if_disarmed(filter) -> bool` (true if it armed), `cancel()`, and `is_armed()`. A match is when it fires;
  there is no fire method. `Trigger<Ticks>`, the default, counts cycles; `Trigger<SimTime>` counts root time.
- **Filter** (`Filter<V>`): data that says when a trigger matches, built from an input: `at`, `after`,
  `from(k).every(n)`, `every`, and `take`. It is serde and `PartialEq`, holds no closure, and names its line.
- **Description** (`Description`): the future of a value from a closed set of shapes, each with a
  constant-time `at(t)` and `next_change_after(t)`:
  - `Constant(v)`: never changes;
  - `Step { from, at, to }`: changes once, at a `When`;
  - `Rising<T>` and `Falling<T>`: typed steps of a `bool` or `Level`.
- **`When`**: where a step changes: `Never`, `Cycle { clock, at }` (a cycle of a clock, with the clock's net and
  time base), or `Time(t)` in root time; `When::ALWAYS` is reached at every instant.
- **`OutputValue`**: the trait of what an `#[output]` returns: a plain value or a description in the output's
  port kind. `OutputValue::CHANGES` says at compile time whether the value can change without a handler.

## How it works

### Inputs
A clock value carries the id of its clock net (`NetId`), set by the framework on every delivery and stable for
the machine's lifetime. The id belongs to the net, not to a line: both lines of a net (the producer's own line
and the machine's line, [one source per clock](clock-one-source.md)) stamp the same id, and `ClockLine::adopt`
compares only the time base. Descriptions and filters take the id from the value, with no attribute, so a model
may choose its counting clock at run time.

Own clocks are methods. `#[clock] fn x(&self) -> Option<Freq>` is a private clock of the model, not a port;
`#[output] #[clock]`, in this order, is also a port. The generated accessor `self.x()` returns `Own<Clock>`: the
committed time base of the clock's line (`.freq()`, `.ticks_at(t)` through `Deref`, a copy with `.get()`), with
the filters of that line. The time base lives in the model's `sys` field: the framework writes it at the quiet
point when the line changes, and a model with `#[clock]` methods but no `sys` field does not compile. The
accessor's visibility mirrors the method's. The RCC times its gate and switch latencies on its own `hclk()`,
`pclk1()`, and `pclk2()` this way.

### Reactions and triggers
A reaction runs for every delivery of its input: a state input on a net change, an event input per occurrence,
a clock input on a change. An input has at most one reaction, and a trigger exactly one. A trigger is needed
where the filter changes at run time or one input has several reactions; the USART has two triggers on
`kernel_clock`, `tx_timer` and `rx_timer`.

After every handler, the framework takes each trigger the handler armed or canceled, solves its next match,
and places it on the filter's line: the clock input's line, the model's own clock line, or the model's root-time
queue. The next match lives only there. At the match, the reaction runs with `InputRequest { at, n, value }`:
the match time, the element of a trigger array, and the matched cycle or time.

### Filters
| Filter | On | Matches |
|---|---|---|
| `x.at(k)` | clock (`Ticks`), root time (`SimTime`) | the instant the input reaches `k`; at once if it has |
| `x.after(d)` | clock (`Ticks`), root time (`SimDuration`) | `at(now + d)`, `now` the time of the arming handler |
| `x.from(k).every(n)` | clock, root time | `k`, `k + n`, `k + 2n`, and so on; `k` is absolute |
| `x.every(n)` | clock, root time | `from(0).every(n)` |
| `.take(c)` | any of the above | at most `c` matches |

Units are type-checked through the `Filters` trait each input type implements: cycle filters on clock inputs
and own clocks, time filters on `self.sys.time` (`sim-regs-macro` `tests/compile/ui/fail_trigger_units.rs`). A
filter without `take` matches once for `at` and `after`, forever for `every`; the remaining `take` count is
trigger state, in snapshots. The period `n` of `every` is a `Period` (`Period::new(span)`, `None` for 0): a period of
nothing does not exist. The i-th match of `every` is computed as `k + i·n`, never by
accumulation.

### Descriptions
The model keeps time-dependent state in cycles of one clock, such as the cycle a flag rises at, and builds the
description on demand from that state plus the current clock input:

```rust
# use sim_periph::{Level, Rising, Step, When};
# use sim_periph_stm32::regs::tim::TimRegs;
# use sim_regs_macro::{Peripheral, handlers, register_hooks};
# #[derive(Debug, serde::Serialize, serde::Deserialize, Peripheral)]
# struct Tim { regs: TimRegs }
# #[register_hooks(regs = TimRegs, field = regs, size = LanesSilent)]
# #[handlers]
# impl Tim {
# fn next_update(&self) -> When { When::Never }
// a TIM: UIF is high already, or rises at the next update event
fn uif(&self) -> When {
    if self.regs.sr().uif() { When::ALWAYS } else { self.next_update() }
}
#[output]
pub fn irq(&self) -> Step<Level> {
    Rising::<bool>::new(self.uif()).when(self.regs.dier().uie()).map(Level::from)
}
# }
```

An evaluation at `t` counts every change due at or before `t` as happened, so the result at `t` does not depend
on what else runs at `t`. Register reads evaluate at `req.at`; other handlers at their request time. Fields that
the hardware changes over time (UIF, IDLE, RTOF) are descriptions, never plain storage: they are read in a
`#[read]` method through the description and replaced through `#[write]` ([register DSL](register-dsl.md)).

The combinators keep the set closed by type: `map` with a function of the value (on a `Rising` or `Falling` it
gives a `Step<U>`), `when(bool)` (a constant enable), `or` of `Rising` steps (the earliest), and `and` of
`Falling` steps. A combination that leaves the set, such as a `Rising` with a `Falling`, does not compile.

### Delivery from descriptions
An output takes no time parameter: it returns the future of its value, never a value for one instant. A description changes only when
model state changes, which happens only in a handler; after the handler the framework evaluates the touched
slot's consumed outputs. For each consumed output it keeps the value in the output's buffer and the next change
(`OutputValue::next`, a `When` and the value from it on) in a per-port record. It compares both after each
collect and touches the line only on a difference. The next change is a framework-owned `at(k)` on the
description's line, placed by the same code as a trigger's match; at the match the stored value becomes the
output's pending change and the slot is booked, and no `#[output]` method runs.

An unconsumed output is never evaluated, and a `Constant` costs nothing between handlers. The port kind of an
`#[output]` is `<Ret as OutputValue>::Kind`, derived from the return type, so a type alias works. The harness
treats all outputs as consumed.

### Clock changes
A description in cycles of a clock is kept on that clock's line like a trigger: a frequency change rescales it,
off freezes it, no model code runs, and nothing is published again. A model that switches its counting clock
publishes again in the handler that switches. A signal delivered at `t` (a clock or gate change from another
model) takes effect at the end of the instant, so an access at exactly `t` sees the old value and one at
`t` + 1 ps the new one.

### Snapshots
Descriptions are built from model state: cycle-valued fields and triggers with their line, cycles, and `take`
counts. After a restore, the framework evaluates the consumed outputs at the restore instant and places their
next changes after the triggers on the clock lines, strictly after that instant. A trigger with `every` matches
first strictly after `ticks_at(now)`. A reinitialization needs nothing special: the next collect compares the
new description and takes the placed change out.

### Models
- TIM (`sim-periph-stm32`): a `Counter` of kernel cycles is run to an instant in closed form by its own cycle
  arithmetic: the first overflow on the way restarts the counter and takes the preload registers, later ones are
  whole periods. UIF and the update DMA request are `Rising` descriptions; a start of `CR1.CEN` anchors the
  counter at its cycle without a trigger. The stop edge (`cen_timer`) and the follow of `ARR` with `ARPE` = 0
  (`arr_timer`) are fallback triggers, one handler per firmware write. Every write that changes what an overflow
  does settles the counter first.
- USART: IDLE and RTOF are `Rising` descriptions in kernel cycles, set in the receive handler and read in the
  `ISR` value. The receive and transmit stages stay trigger reactions (`rx_timer`, `tx_timer`), because they
  have side effects; BUSY follows the receive stage.
- GPIO keeps the port clock as of the last clock change and pins it until the next write, because its drive lag
  counts on the clock of the write and a cycle-valued state would cost a division per write. The copy is set
  only in the clock-change reaction.
- The core's SysTick timer, the `ResetController` (a `Trigger<SimTime>` on `self.sys.time`), and GPDMA use
  triggers.

## Details and edge cases
- Triggers matching at the same instant run in slot order, one model's in trigger field order: the tie-break key
  is the trigger's rank `(slot, trigger index)`, derived from state and not from the order its match was placed
  in, so a split run and a restored run give the same order. An output's change has the rank
  `(slot, 1 << 31 | port)`, after the slot's triggers. Root time and the clock lines share the key.
- At one instant, trigger matches come before the entries the machine-wide order counter orders (probe wakeups,
  deferred input reactions), so a probe access sees the matches of its instant.
- `from(k)` with `k` in the past matches first at the first `k + i·n` from the arm instant on.
- A constructor may arm a trigger on an own clock or on root time; arming on a clock input of a model the
  framework has not built panics after the handler.
- While the core is halted, time is frozen: no trigger matches and no description changes.

## Guarantees
- A filter's or description's next match depends only on its data and the input's time base: no host state, no
  closures.
- Split runs and a snapshot restore at any instant give the same matches and deliveries (`sim-periph`
  `src/trigger_tests.rs`, `src/describe_tests.rs`, `tests/own_clock.rs`; `sim-periph-stm32` `src/tim/lazy_tests.rs`).

## Performance
- A free-running TIM with UIE = 0, or with its outputs unwired, makes no event per overflow, and one with the
  interrupt enabled makes one event until the flag is cleared (`sim-periph-stm32` `src/tim/lazy_tests.rs`).
- The generated `Model::DESCRIBED` selects the collect at compile time, so a model without descriptions
  allocates no record and places nothing. The shared collect costs 0.3 to 1.3 % on the `s2` and `s3` callgrind
  rows.

## Invariants not enforced by types
This design adds no debug check and no checking mode
([coding guidelines](coding-guidelines.md)). An output cannot return a value that disagrees with its future,
because it returns only the future. The closed forms themselves are checked from outside by the L3 and split-run
tests (a wrong `at` is a wrong closed form, as a wrong counter value is). A model changes only in a handler, the
framework derives its outputs and own lines from its methods after it, and outside a handler an owner reaches a
model only as `&M`. Two exceptions remain: **`light-catch-up`**
([instants and nets](instants.md#invariants-not-enforced-by-types)) and:
- **`clock-arm-before-build`**: a trigger on a clock input is armed in a handler. Its filter names its line by the
  input's port index, which the framework stamps when it builds the model (`Model::stamp_clocks`, after the
  constructor, a restore and a reinitialization), and the framework places the filter after the handler. Not
  enforced: `Trigger::arm` takes any filter, so a constructor can arm one on a clock input before the model has an
  instance; the framework then finds the input unstamped and panics (`sim-periph` `timer.rs` `input_line`,
  `# Panics` of `Trigger::arm`). Guard: `sim-periph` `src/instance_tests.rs`
  `a_constructor_that_arms_on_a_clock_input_is_refused`. Exit: the filters on a clock input take the handler's
  request as a token (158 call sites); the human chose the named exception (2026-11-02).

## Limits
- Filters on port values (`rising`, `equals`) and static filters in the attribute (`#[on(self.x.filter)]`) are
  not built; a reaction filters with an `if`, for example `if self.reset.get().is_asserted()`.
- `Periodic` (an event output at `phase + i·period`) and `Waveform` (a repeating level pattern, for PWM onto a
  pin) are not built.
- A shape outside the set (a preload taking effect at the next wrap, the second edge of a one-pulse output) uses
  a fallback trigger, which arms at that cycle and publishes the new description in its reaction.
- No model uses descriptions in root time (`When::Time`), though the delivery supports it.
- The RCC's latencies and the USART stage machines stay triggers.

## Decisions
- Outputs return descriptions from a closed set, and the framework derives the deliveries. Rejected: an
  `Until` value with an announced next change, which the framework calls the model again for. Why: one source for
  the value and its schedule, a few-word compare per change instead of a model call, and nothing published again
  on a clock change.
- A shape outside the set is a compile error, handled by a fallback trigger. Why: the cost is visible in review,
  once per firmware write, never per period.
- One reaction attribute, `#[on(..)]`, for inputs and triggers. Why: both mean "run this code when an input
  reaches something".
- Filters are data, solved ahead in closed form. Why: a clock jumps to the next match without a compare per
  cycle, and snapshots and split runs stay exact.
- A model never stores a `Clock` in a description or counter. Why: a stored copy keeps a stale time base after a
  clock change.
- A type with one main value converts with `From<Wrapper<V>> for V` and an accessor, never `Deref`. Why: the
  named fields of the wrapper stay visible.
