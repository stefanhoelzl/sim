# Laziness

Crates: `sim-time`, `sim-periph`, `sim-regs-macro`, `sim-periph-stm32`, `sim-periph-generic`, `sim-cortex-m`,
`sim-machine`, `sim-engine`
Read first: [time model](time-model.md), [ports](ports.md)

Nothing gets computed or scheduled unless something can observe it at that time. The rule applies to models,
the framework, the machine, and engine alike.

1. No per-cycle, per-tick or per-bit work: a counter is an `Anchored<Counter>`, evaluated on read, and a clock
   an exact ratio of the root clock, not ticked ([timelines](timelines.md)).
2. The framework schedules a change only while something observes it: a trigger whose guard holds, the next
   change of a consumed output. State that only software reads (a status flag) is a timeline evaluated on read,
   and its memo holds until the timeline's next change. When an observer appears (an enable bit written, a port
   connected), the framework evaluates the timeline at that instant and schedules its next change then.
3. Derived values come from state when needed, never kept up to date eagerly; outputs are methods of the
   state, propagated only on a net change.
4. Framework work after a handler happens only for what the handler wrote (pure reads write nothing); nothing
   runs between events (a sleeping CPU skips to the next event).
5. An exception (eager work that fidelity needs) has its documentation at the place with its reason. Reviews check the
   rule ("pay for what you use" plus "every scheduled change has an observer").

## Lazy reconciliation
After a handler, the framework brings the rest of the machine up to date with what the handler changed: it
delivers outputs, schedules triggers and the next changes of outputs, and delivers clocks. Lazy reconciliation does that work only where it can
matter: only for slots a handler touched, inside a slot only for the cells the handler wrote and the direct
memos ([written cells](#written-cells)), only for outputs something consumes, and not at all for an instant
with nothing to deliver. Input fields hold only their wire value by type, so nothing needs a comparison after a
handler either.

```text
 handler on slot s ──► take: written cells ──► red memos, triggers and fields to act on
                   ──► red consumed outputs evaluated
                   ──► after(effects) ──► touched += s, agenda key of s, wake time
                                                │
 instant at t:  due entry or end work? ──no──► skip: now = t, touched cleared
                     │ yes
                     ▼
 for each touched slot, in slot order:
   its actions in one pass ──► the commit (consumed value outputs, stream items)
                     │
                     ▼
   quiet point (touched slots with #[continuous] methods) ──► end of instant: buffers emptied
```

## Concepts
- **Touched slot**: a slot on which a handler that can change it ran in the current instant (`Book::touched`, a
  bit set in `sim-machine`). Only touched slots take part in the commit and the quiet point.
- **Consumed output**: an output port wired to an input (the model's own included) or a net, or one that drives
  a clock net (`Routes::consumed`). Views such as traces and `peek` evaluate on demand and aren't consumers.
- **Clean slot**: a touched slot with no `#[continuous]` methods and no end work (`Instance::has_end_work`): no output values
  listed, no stream output that grew, and no warnings waiting for a stamp.
- **Wake time** (`Agenda::wake`): the earliest instant something became due at since the run started.
- **Red memo**: a memo whose read set holds a cell that a handler wrote since its last evaluation, or whose
  expiry came ([memos](peripheral-model.md#memos)); only a red memo or a [direct memo](../glossary.md) computes
  again.
- **Expiry**: the instant until which a memo's result holds, the next change of the timelines its evaluation
  asked for their value ([timelines](timelines.md#values-in-handlers-and-the-expiry)).

## How it works

### Written cells
A handler runs in an operation of its instance, and at its end the operation takes the words of the watched cells
it wrote ([cells and tracking](peripheral-model.md#cells-and-tracking)). After the handler, the instance acts on
them only:
- it schedules a trigger again at the commit only if its memo went red (a cell its guard or its timeline read
  changed, or its scheduled instant came), and takes the warnings and a deferred writer's covered ranges only if
  the handler wrote theirs;
- it evaluates a consumed value output only if its memo went red, and a result equal to the delivered value is no
  change (backdating);
- a direct memo is never green, so a consumed output with a direct memo computes again after every handler of
  its slot that can change the slot, whatever the handler wrote;
- it continues a `#[continuous]` method's anchor at the quiet point only if its memo went red;
- a read method that returns a timeline answers from its memo until the expiry
  ([timelines](timelines.md#read-methods-that-return-timelines));
- a place that read a written cell flips ([memory access](memory-access.md#invalidation)).

A handler that wrote nothing watched takes nothing: its take costs one load.

### Touched slots
The instance books each handler through its host: `touch` before it (it notes only the time of the last
handler, `handled_at`, pure reads included; no slot gets the mark seen) and `after` once the
handler can have changed the slot. `after` sets the slot's touched bit, renews its agenda key, and lowers the wake time; produced outputs set it to zero. A pure read calls only
`touch`.

The machine walks the touched set in slot order, always from the next set bit after the current slot. This keeps
the commit order deterministic ([determinism](determinism.md)).

A slot gets a `touch` from a register write or a side-effecting read, a trigger or an output's next change, a
sampling or a noted input change, a clock delivery, the core's own calls (`on_event`, JIT helpers), a debugger or probe access, and
`start`.

### Skipped instants
`System::instant` skips the instant when no agenda entry is due at or before its time and the touched slots
need nothing (`System::is_quiet`): no slot has a `touch`, or every touched slot is clean. A skipped instant only
clears the touched set and sets the current time to the later of `now` and `handled_at`, so pure reads advance
`now`. The test runs at the instant and only on the
touched slots, so a run without slow paths pays nothing. There is no switch for it. No check scans the slots for stale outputs : a model
changes only in a handler, and the rule binds the JIT's direct plain-register stores once they're built.

### Consumed outputs
The machine passes each instance its consumed set once, before the first handler and again after a restore
(`Instance::consume`); until then, and always in a harness, every output counts as consumed. Then:
- an unconsumed value output (a `pub fn`) is never evaluated;
- an unconsumed stream output keeps no item for delivery, so an unwired `tx` stream stays bounded;
- a change of an unconsumed output never ends a block (for example the RCC clocks of peripherals that aren't
  modeled);
- an unconsumed clock output still commits its anchor, because its accessor reads it, but isn't handed
  over ([one source per clock](timelines.md#one-source-per-clock)).

### Inputs exact by type
A `Sampled<T>` or `Polled<T>` field holds only what its wire delivers, or the value type's default:
- it has `Deref` and no `DerefMut`, and no setter; `*self.x` reads it (a clock input: its `Anchored<Clock>`);
- a model resets itself only through the generated `self.reset()` or `self.reset(kind)`, which rejoins every input
  not marked to survive from its current value, so no reaction runs for a value the input already had.

A sampled input's value is a cell that only the framework writes, in an operation of the receiving instance, so a
sampling turns red exactly the memos that read the input; a polled read records the source's output memo.

So no comparison or restore of an input happens after a handler. Clock inputs are `Polled<Clock>` or
`Sampled<Clock>`, and each holds the anchored clock its producer's clock output gives
([ports](ports.md#clock-ports)).

### Agenda
The agenda keeps one key per source and its earliest entry, and rescans only when the earliest entry changes. The
routed MMIO path ends the block after a non-pure peripheral access only if the wake time is before the run's
deadline, one compare instead of a query of the agenda ([MMIO path](mmio.md#block-end)).

## Details and edge cases
- `drop_instant` (at a run's end) keeps the pending changes of each touched slot, and the slot stays
  touched, so the next instant commits them. Such a slot isn't clean, so that instant isn't skipped, and the
  next quiet point also visits carried-over slots.
- Per touched slot, the commit covers only the listed changes, and the end of the instant visits only the
  streams that grew.
- An instant that's skipped still advances the time to the last handler's time after a run of pure reads.
- No type stops moving values between input fields (`mem::swap`, slice swaps); the clippy configuration of the
  model crates bans these methods
  ([`cells-in-place`](peripheral-model.md#invariants-not-enforced-by-types)). No type stops calling an input's
  `Deserialize` by hand either; the implementer and reviewer checklists forbid it.

## Guarantees
- Skipping changes only bookkeeping: the order of actions and the commit order stay the same.
  S1, S2, and `tests/usart_traffic.rs` keep identical outputs and traces.
- Value outputs are pure `&self`, so a skipped evaluation isn't observable, and a green memo holds the
  value a new evaluation would give: none of the cells it read changed.
- Any new kind of end-of-instant work of a slot (something the end of the instant, the quiet point, or the
  commit does) must be part of `Instance::has_end_work`, or the run would skip the instant.
- Tests: `sim-machine` `tests/machine/lazy.rs`: a run of pure reads advances the time, a dropped instant's changes
  commit with the next one, outputs nothing consumes
  are never evaluated, and an entry due by a run's end fires at its time.

## Performance
- Touched slots and consumed outputs: per instant, the work is proportional to the touched slots and their
  consumed outputs, not to all slots and ports. In the boards, many of the RCC's clock outputs drive
  nothing and are never evaluated.
- Measured at adf3745a with `machine/s3_timer` and `machine/s3_multitimer`, gate profile: skipping touched but
  clean instants saves about 3.1 k host instructions per timer event (-11.7 % and -11.9 %), and nothing
  measurable on S1 and S2.
- Written cells, counted at f91c2092 on a study branch that adds counters to the gate profile: on `s3_timer`, 36
  of the 37 operations of a timer interrupt write nothing watched and take nothing; on `p4_gpio_bitbang`, the
  row watch holds none of the 3.7 cells an access writes. On `s2_const_mmio` the consumed outputs compute again
  0.67 times per access, and each recompute returns the value it had. The call counts at c0c24de3 in the gate
  profile agree: one take per timer interrupt on `s3_timer`, and none on `p4_gpio_bitbang`.
- The speed check guards every scenario; there are no counters for skipped work.

## Decisions
- A slot bit set walked in slot order, not a list in `touch` order. Why: a list in that order would change the
  commit order.
- The consumed set stays constant from build and from restore on, before any buffer fills. Why: wiring stays constant once
  built, and a buffer filled before the set is final would deliver stale values.
- Input fields are exact by type, not compared after each handler. Why: no per-handler cost, and a model can't
  hold a value its wire didn't deliver.
- A model resets itself only through its generated reset. Why: the reset writes each cell in place through the
  tracked path, so the framework sees every change, and its inputs rejoin with no reaction.
- No counters for skipped work. Why: skipping too little is a performance property, and the speed check guards
  it.
