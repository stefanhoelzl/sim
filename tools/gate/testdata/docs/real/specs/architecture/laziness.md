# Laziness

Crates: `sim-time`, `sim-periph`, `sim-regs-macro`, `sim-periph-stm32`, `sim-periph-generic`, `sim-cortex-m`,
`sim-machine`, `sim-engine`
Read first: [Time model](time-model.md), [builder and ports](builder-and-ports.md)

Nothing is computed or scheduled unless something can observe it at that time. Applies to models, framework,
machine and engine alike.

1. No per-cycle, per-tick or per-bit work: counters are views computed on read (`Linear`), clocks are epochs
   (frequency + reference point), not ticked.
2. A timer or event is armed only for the next instant that is observable when it is armed (an enabled interrupt
   or DMA request, a connected and consumed output, a trigger with a consumer). State that only software reads
   (a status flag) is computed on read. When an observer appears (an enable bit written, a port connected), the
   model computes the pending state at that instant and arms then.
3. Derived values are computed from state when needed, never kept up to date eagerly; outputs are methods of the
   state, propagated only on a net change.
4. Framework work after a handler happens only where state can have changed (pure reads skip it); nothing runs
   between events (a sleeping CPU skips to the next event).
5. An exception (eager work that fidelity needs) is documented at the place with its reason. Reviews check the
   rule ("pay for what you use" plus "every armed timer has an observer").

## Lazy reconciliation
After a handler, the framework brings the rest of the machine up to date with what the handler changed: it
delivers outputs, renews timers, and moves clock lines. Lazy reconciliation does that work only where it can
matter: only for slots a handler touched, only for outputs something consumes, and not at all for an instant
with nothing to deliver. Input fields hold only their wire value by type, so nothing needs to be compared after
a handler either.

```text
 handler on slot s ──► after(effects) ──► touched += s, agenda key of s, wake time
                                                │
 instant at t:  due entry or end work? ──no──► skip: now = t, touched and seen cleared
                     │ yes
                     ▼
 for each touched slot, in slot order:
   event rounds (consumed event outputs) ──► commit phases (consumed state outputs)
                     │
                     ▼
   quiet point (touched slots with own clocks) ──► end of instant: buffers emptied
```

## Concepts
- **Touched slot**: a slot on which a handler that can change it ran in the current instant (`Book::touched`, a
  bit set in `sim-machine`). Only touched slots take part in event rounds, commit phases, and the quiet point.
- **Seen slot**: a slot on which any handler ran in the instant, pure reads included (`Book::seen`); used only by
  the debug check of the first handler.
- **Consumed output**: an output port wired to an input (the model's own included) or a net, or one that drives
  a clock line (`Routes::consumed`). Views such as traces and `peek` evaluate on demand and are not consumers.
- **Clean slot**: a touched slot with no own clocks and no end work (`Instance::has_end_work`): no output values
  listed, no event output that emitted, and no warnings waiting to be stamped.
- **Wake time** (`Agenda::wake`): the earliest instant something was made due at since the run started.

## How it works

### Touched slots
The instance books each handler through its host: `touch` before it (the slot is seen) and `after` once the
handler can have changed the slot. `after` sets the slot's touched bit, renews its agenda key and the keys of the
clock lines the handler reached, and lowers the wake time; produced outputs set it to zero. A pure read calls only
`touch`.

The machine walks the touched set in slot order, always from the next set bit after the current slot. A slot
touched by a delivery joins the current round if it comes later in slot order, and the next round otherwise.
This keeps the delivery order deterministic ([determinism](determinism.md)).

A slot is touched by a register write or a side-effecting read, a timer or trigger match, an input delivery
(signal, net, or clock line), the core's own calls (`on_event`, JIT helpers), a debugger or probe access, and
`start`.

### Skipped instants
`System::instant` skips the instant when no agenda entry is due at or before its time and the touched slots
need nothing (`System::is_quiet`): no slot is touched, or every touched slot is clean. A skipped instant only
advances the current time and clears the touched and seen sets. The test runs at the instant and only on the
touched slots, so a run without slow paths pays nothing. `Machine::set_skip_clean(false)` restores the plain rule
"no slot touched" for differential tests.

### Consumed outputs
The machine passes each instance its consumed set once, before the first handler and again after a restore
(`Instance::consume`); until then, and always in a harness, every output counts as consumed. Then:
- an unconsumed state output (`#[output]` method) is never evaluated;
- an unconsumed event output's values are not listed for delivery, but every event output that emitted is
  emptied at the end of the instant, so an unwired `tx` buffer stays bounded;
- a change of an unconsumed output never ends a block (for example the RCC clocks of peripherals that are not
  modeled);
- a change of an unconsumed `#[output]` clock still sets its own line, but is not handed over
  ([one source per clock](clock-one-source.md)).

### Inputs exact by type
An `Input<K>` field holds only its wire value or the kind's default:
- it has no setter and is neither `Clone` nor `Copy`; `Input::new()` and `Default` give the default;
- `get()` returns the value (a clock input: its `Clock` time base);
- a model replaces itself only through `self.sys.reinit()` or `reinit_keeping`; after the handler the instance
  puts in the build-time copy and delivers again every input whose wire value is not the default.

So no input is compared or restored after a handler. Clock inputs are `Input<Clock>`; clock producers return
`Option<Freq>` (`PortKind::Produced`), and the clock line turns it into the `Clock` its receivers hold.

### Agenda
The agenda keeps one key per source and its earliest entry, and rescans only when the earliest entry changes. The
routed MMIO path ends the block after a non-pure peripheral access only if the wake time is before the run's
deadline, one compare instead of a query of the agenda ([MMIO path](mmio.md#block-end)).

## Details and edge cases
- `drop_instant` (after the round limit) keeps the pending changes of each touched slot, and the slot stays
  touched, so the next instant commits them. Such a slot is not clean, so that instant is not skipped. The debug
  check of the first handler also runs for carried-over slots.
- The debug check `System::check` still scans every slot, touched or not (`Instance::check`): it finds own
  clocks whose method now returns another frequency without a handler having run, for example after a JIT store
  to a plain register.
- Per touched slot, the commit phase covers only the listed changes, and the end of the instant empties only the
  outputs that emitted.
- An instant that is skipped still advances the time to the last handler's time after a run of pure reads.
- Moving values between input fields (`mem::swap`, slice swaps) and calling an input's `Deserialize` by hand are
  not caught by the types; the implementer and reviewer checklists forbid them.

## Guarantees
- Skipping changes only bookkeeping: the round order, the commit order, and the reset reactions stay the same.
  S1, S2, and `tests/usart_traffic.rs` keep identical outputs and traces.
- `#[output]` methods are pure `&self`, so a skipped evaluation is not observable.
- Any new kind of end-of-instant work of a slot (something the end of the instant, the quiet point, or the
  commit phase does) must be part of `Instance::has_end_work`, or the instant would be skipped.
- Tests: `sim-machine` `tests/machine/lazy.rs`: a run of pure reads advances the time, a slot touched in a round
  joins it if it comes later, a dropped instant's changes are committed by the next one, outputs nothing consumes
  are never evaluated, and an entry due by a run's end fires at its time.

## Performance
- Touched slots and consumed outputs: per instant, the work is proportional to the touched slots and their
  consumed outputs, not to all slots and ports. In the boards, many of the RCC's `#[output]` methods drive
  nothing and are never evaluated.
- Measured at adf3745a with `machine/s3_timer` and `machine/s3_multitimer`, gate profile: skipping touched but
  clean instants saves about 3.1 k host instructions per timer event (-11.7 % and -11.9 %), and nothing
  measurable on S1 and S2.
- The perf ratchet guards every scenario; there are no counters for skipped work.

## Decisions
- A slot bit set walked in slot order, not a list in touch order. Why: a touch-order list would change the
  delivery order.
- The consumed set is fixed at build and at restore, before any buffer is filled. Why: wiring is fixed once
  built, and a buffer filled before the set is known would deliver stale values.
- Input fields are exact by type, not compared after each handler. Why: no per-handler cost, and a model cannot
  hold a value its wire did not deliver.
- A model replaces itself only through `sys.reinit()`. Why: the framework knows which inputs to deliver again.
- No counters for skipped work. Why: skipping too little is a performance property, and the perf ratchet guards
  it.
