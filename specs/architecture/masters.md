# Masters beside the core

Crates: `sim`, `sim-engine`
Read first: [the agenda](agenda.md), [signals](signals.md)

A chip may have masters of its bus beside its core, such as a DMA. A master is a model whose wake-up issues transfers:
it returns one at a time, and the bus makes it at the wake-up's instant, with every effect that a core's access has
there, and hands the answer back. So model code never holds the bus. A master has a slot in the agenda as a model has,
and one loop of wake-ups serves both. A master whose transfers lie in plain bytes may leave them undone until something
looks ([interceptors](interceptors.md)). A chip that lists no master pays nothing for this.

## Concepts
- **Master** (`Master`): an entry of `Chip::MASTERS`: its target by base, `wake`, its function at its slot's instant,
  and `answer`, its function at each transfer's answer.
- **Step** (`Step`): what either function returns: a read or a write of one naturally aligned transfer, or none where
  the master has no more to do at the instant.
- **Unit**: what a DMA moves in one go, such as a beat of a read and a write, or a pixel.
- **Eager unit**: one whose transfers the bus makes at the unit's own instant; a lazy one moves later, when something
  looks ([interceptors](interceptors.md#lazy-transfers)).
- **Request line**: a connection from a peripheral into a master, over which the peripheral asks for a unit.

## How it works
### A master's wake-up
```text
 the head is due at t0
   ├─ a model has it ──► every model due at t0, one operation ──► waves
   └─ else the first master due, its slot emptied:

        wake ──► its outputs ──► the models due ──► Step ──► the bus makes it ──► answer ──┐
                 delivered       at t0 wake                  at t0                         │
                      ▲                                                                    │
                      └────────────────────────────────────────────────────────────────────┘
        None: the same delivery, then back to the head
```

A master returns one transfer at a time, `Step::Read` or `Step::Write`, and the bus makes it at the wake-up's instant
and hands its answer to `Master::answer`, which returns the next, until either function returns `None`. The function has
returned by then, so the state and the region are free, and a master may reach its own target.
- **The order at one instant:** the models' wake-ups with their waves, the clock edge; then the masters in the list's
  order, each to its end; then the core. The masters' slots follow the models' in the tree, and `Agenda::first_at` gives
  the lowest slot of an instant, so the order needs no code of its own, and one descent of the tree finds what wakes. A
  master that another starts at the instant takes its place among those still due.
- **After each call** of `wake` and `answer`, the bus delivers the outputs that the call set, in waves, at the instant,
  and wakes every model that this delivery, or the last transfer, made due at it. So the transfer that `wake` returns
  sees a line set in `wake`.
- **A transfer** takes a leaf of its own, so that a core's leaves keep their code: the general path of its target,
  `watched_general`, where a model, a master, or a connection has the target, and else, as in a memory, the target's
  function and the record alone (`step_plain`), since nothing there wakes, delivers, or ends a run. It wakes nothing
  itself; otherwise the next master would run inside this one's transfer. It carries the instant and no core's cycle, as
  host code's access does. The core's own registers answer it a bus fault, since no target holds one.
- **A refused write** leaves the effect of the read before it, as on hardware, where the two take two slots.
- **The start.** A callback of a master's target may set the master's slot at its own instant, so firmware's write of a
  control register runs a DMA there: the slot lies before the run's end, so the access ends the run, and the master
  wakes before the core's next instruction.
- **Its stores**, those through its own view, each transfer's, those of the reactions to either, and those of the models
  woken between, go to the caller of the wake-ups ([below](#one-loop-of-wake-ups)). The tracking is the bus's, so one
  test serves every core.

### One loop of wake-ups
```text
 the head at or before `through`? ──► one descent: the first slot due ──► WakeModels[slot]: the models due, their waves
        ▲                                                             └──► WakeMasters[slot]: its calls and transfers
        └────────────────────────── each one's hull to the caller's function ◄────────────────────┘
```

`wakes` is the one loop. It gives its caller one hull per round of an instant's models, and one per step of a master.
Its callers differ in what they do with it:

| Caller | A hull of stores |
|---|---|
| `Bus::wake_each`, between runs and beside a sleeping core | goes to the engine, which tests it against the translated code at once |
| `Bus::wake`, for host code | joins the record that `Bus::changed` gives |
| `wake_through`, inside an access | joins the access's record, whose answer is a recorded change: `Code::touched` tests it, or `Code::faulted` where the access faulted |

- **Where it ends.** Every caller gives its last instant. `Bus::wake_each` takes a `WakeUntil` too: with `CoreInput` the
  first instant that changed an input of the core becomes the last one. It answers the instant it reached.
- **A function per model and per master.** The compiler builds a table of them by slot (`WakeModels`, `WakeMasters`), as
  it does of the leaves by route. In each, the model's or the master's functions, its target's bytes, and the
  words of marks of its outputs are constants, so its calls are direct, and the test of its outputs is one of each word.
- **The descent.** The loop finds the first slot due once and hands it on. Each later round of an instant's models
  descends again, since a wake-up may have changed the slots.
- **A model's slot:** the bus empties it without a walk of the tree (`Slots::empty`). The walk comes once, after its
  function: by the slot that it set, or for the empty one. Nothing reads the head in between.

### Requests and contention
- **A request** reaches a master as a change of an input, by a connection ([signals](signals.md)), whose reaction sets
  the master's slot. The master keeps its requests in its state or reads them as the levels of its inputs, and one
  function of it sets the slot to the earliest. A reaction sets it only where that moves it earlier.
- **Channels that contend** for one access per cycle of their controller are one master: a wake-up is a slot of the
  controller, `wake` picks the channel and returns one step, and `answer` sets the slot of the next. A channel that
  starts or stops changes the choice from the next slot on (`sim`'s tests/unit/contended.rs).

## Invariants not enforced by types
`wake-moves-on`, `wake-not-before-now`, and `wakes-are-local` hold for a master as for a model ([the
agenda](agenda.md#invariants-not-enforced-by-types)).
- **`steps-end`** (`sim` memory/master.rs, `wake_master`): the masters end after finitely many wake-ups and transfers at
  one instant, those of masters that they start or that a reaction wakes again at it included. A master whose own output
  wakes it through a reaction goes on with no transfer at all, and `wake-moves-on` doesn't see it, since the reaction
  set the slot. No type carries it: the next step and the output's value are the model's. Exit: a hang at one instant,
  the same on every run, which the test's watchdog finds, as with waves that never settle. A chain that firmware
  controls, such as a list of descriptors that loops or a DMA that starts itself, is the model's to bound. Tests:
  `a_list_that_loops_ends_by_its_master_s_bound`, `a_master_that_its_own_output_wakes_ends_by_its_bound`; they show that
  a master's bound ends the loop, not that every master has one.

## Performance
- A unit of `dmabench` that a request line paces costs about 1 700 host instructions in `periph`, 2 500 in
  `message-irq`, and 3 700 in `message-poll`, the core's own work in the window included: the windows of
  `bench/numbers.toml` over their units (`specs/planned/dma/dmabench-report.md` at `70e57ea9b`, "A call of each kernel").
- A copy between memories costs about 9 400 host instructions per 4 KB, the core's own work included: the window of
  `dmabench-copy` over its units. `memcpy` takes about 6 000 (`specs/planned/memory-access/spikes/core.md` at
  `53b89502d`).
- A call of a master that sets no output costs a load, a compare, and a jump for each connection from its target
  (`specs/planned/dma/spikes/master-outputs/results.txt` at `70e57ea9b`).

## Limits
- A call of `wake` or `answer` that sets the slot replaces one that a reaction or a callback set there at the same
  instant while the master ran, and no check sees it: the request must be in the master's state or its inputs
  ([requests](#requests-and-contention)).
- Two masters don't delay each other or the core, since the bus has no wait states.
- A master can't ask which addresses the bus routes; one that needs it before a transfer takes the chip's memories from
  its description, as [`BenchDma`](bench-board.md#benchdma-in-sim) does.
- No chip's DMA has a model.

## Decisions
- `Chip::MASTERS`, a list of its own beside `MODELS`, empty by default. Why: a chip without masters compiles to the code
  it has.
- A master returns one transfer at a time and gets its answer before the next. Why: a write needs what the read
  answered, the transfers need no allocation and no bound on their number, and model code never makes one itself.
- A refused write leaves the read's effect in place, and a master can't ask whether a target holds an address. Why:
  hardware makes two accesses in two slots.
- The masters wake after the models of their instant, in the list's order, and before the core. Why: every access of a
  cycle sees its edge's events; the order among masters is a convention, on hardware the arbiter's.
- A master's access carries an instant and no core's cycle. Why: it has none; a count answers by the instant.
- One loop of wake-ups, which hands the stores of each round of the models, and of each step of a master, to a function
  of its caller. Why: one hull over a whole wake-up, with code between a DMA's two buffers, discards the code at every
  unit, about 80 000 host instructions each; an access's answer can carry only one record.
- A function per model and per master, in a table by slot, not one function that reads its entry. Why: a unit of a DMA
  paced by request lines costs about a fifth less, with the constant connections.
- A master's transfer to a target that nothing watches runs the target's function alone. Why: each DMA has memory on one
  side, and the tests of a watched target cost a kernel of `dmabench` up to 3 % for nothing.
- A DMA takes its requests by request lines, never by reading the state of the peripheral that asks. Why: a model's
  state is its own ([signals](signals.md#decisions)), and a benchmark then pays what a chip's DMA pays.
- The bus keeps no earlier slot for a master whose call sets a later one. Why: a master could then not move its slot
  later.
