# Dependencies: one mechanism for "something changed, who depends on it"

Status: draft, round 2 of the overall design review (review/synthesis.md root causes A and D; types holes 1 to 4,
12, 16; build-on-paper hole 1), not agreed, not measured as a whole. Replaces five mechanisms of the earlier drafts
(guideline-check.md, "One mechanism per concept"). Built on facts/lessons.md ("Tracking and memoization", "Clocks"),
advance.md, model-api.md, pipeline.md P3.

## The concept
Everything the simulator derives and keeps (a served register value, a compiled unit, an output delivered to a
consumer, a trigger's next rise) rests on facts that can change. A **source** is such a fact with exactly one writer.
A **dependent** is something derived from sources. When a source changes, its dependents are notified after the
operation that changed it, and each reacts in its own way.

```text
 an operation runs model code ──► the operation record collects: fields read, fields written
 the operation ends            ──► each written field with dependents (one load each) ──► notify, in id order
                                                served value: expire     compiled unit: invalidate
                                                output view: run again, deliver      trigger view: run again
 a view ran                    ──► its read set replaces its old registrations (a diff over mask words)
```

## The operation record
Every run of model code (a view, a handler) is an operation of the framework, and the framework keeps one record per
operation: the position (`Ord`: the instant and its phase, advance.md), the model, a read mask, and a write mask. A
mask has one bit per field id of the model; ids are per-model constants fixed when the machine is built, an array
element is its own id (its array's base plus the index), a part (a channel) is laid out struct-of-arrays, and a mask
is as many 64-bit words as the model needs (GPDMA: about 200 fields, 4 words). Measured in the core spike
(spikes/core.md): a field read with a constant id costs 1.75 Ir, with a run-time index 9 Ir.
- A field's `Deref` ORs its id into the read mask; its `DerefMut` ORs its id into the write mask. That is all a field
  does: it holds no pointer, notifies nothing, and needs no instant.
- A storage register (`StoreReg`) keeps the packed guest word with one id per register field; its typed `set` and the
  generated store record only the fields whose bits changed (byte tables: four loads and one OR), so a hub write that
  changes one field notifies one field (core spike: 584 Ir at 16 changed fields with interest on, against a fail number of 600, R42; 170 with the earlier
  interest rule, which lost pulses).
- After a view, the framework replaces the view's registrations with its read set: a diff over the mask's words,
  touching only bits that changed. A served copy keeps its registration while served; the first notification after
  it expired only marks it, the second unregisters it (core spike: unregistering at the first cost the width row
  +200 Ir, never unregistering cost D a notification per pop).
- After a handler, the framework notifies the dependents of each written id at the operation's position (plus an
  input's visible delay), deduplicated per operation and ordered by dependent id. Then it runs the views that need
  running again (output views, trigger views), each as its own operation.
- Operations never nest: model code can't start one, and the framework advances a model before an operation and
  notifies after it. Beginning an operation borrows the machine's one `OpToken`, so nesting is unrepresentable (core
  spike: a check that panicked on nesting never fired). The record has no stack. The end of an operation costs 10 Ir
  for two mask words (target 7).

The record is the one interior mutability that model code reaches, a named exception: a view reads through `&self`,
so recording its reads needs a side channel. Its reason is completeness, not harmlessness: a missed bit serves a
stale value. Completeness is held by structure (see "Types"): a field's inner value is reachable only through its
`Deref` and `DerefMut`, `#[model]` accepts no other member types, and the model crates ban the functions that move a
value past them. One machine runs on one thread, and only the framework clears and reads the record.

## Sources
| Source | Its single writer | Examples |
|---|---|---|
| **a state field** of a model (an array element is its own field) | the model's own code, through the field | USART `CR1.UE`, a GPDMA channel's `EN`; configuration, which is state of the model that holds it (MPU regions, wait states, a cache enable); guest code, which is state of the memory model that holds it (tracked per page); a `Window`'s pages, the state of the model that owns the window (model-api.md "State"); the framework's per-model state, written by the framework on the model's behalf (a trigger's armed bit, its pending instant) |
| **an input** of a model | the delivery of a producer's output (advance.md) | a pin level, an interrupt line, a request, a partner's wire; a clock (the clock tree's output); interest (a consumer's "I observe this", delivered back to the producer; see "Interest" below) |

An input is read-only to its model: its type has `Deref` and no `DerefMut`, so the consumer can't be a second writer.

### Interest
A consumer may declare that it doesn't need an input's changes for a while; when no consumer of an output has
interest, the producer's output runs no view and is registered on nothing until interest returns, when the output is
pulled. For an interrupt line into an Arm
core, the architecture fixes when that is allowed: a line that is high while its interrupt is inactive pends,
whether the interrupt is enabled or not, and the pend sticks (DDI0553 B12.2; exception-model.md section 14). So the
core's interest in a line is off only while that interrupt is pending and not active; WFE with SEVONPEND then also
sees a disabled line going pending. A RISC-V core states its own rule the same way. This replaces the earlier rule
"off while the line is disabled", which loses a pulse (review round 3); the hub row is 584 with it (fail 600, R42).

## The horizon of a derived value
Caps use may-write sets: `#[model]` derives each handler's set from its body, and a handler that calls a `&mut self`
method the macro can't see may write every field of its model (R40 item 11; the core spike showed that a cap by the
handler's last write fails). A may-read set is derived the same way.

Every rule that ends a derived value uses one definition. The **horizon** of a set of fields S of a model M is the
earliest of:
- the next pending trigger of M whose may-write set meets S;
- the delivered end of every input of M that such a trigger's crossing reads (a `#[when(pin.rises())]` handler that
  writes `PR`: before the pin's delivery ends, its next rise isn't known);
- the next beat of a transfer M masters or that is aimed at M, where a beat may write S.

A served value, an output view, and a store expiry end at the horizon of what they read (or, for a store expiry, of
its fields under may-read and may-write), and at the delivered end of every input they read themselves.

| Dependent | Registers on | Reaction |
|---|---|---|
| a served value of a register word | its view's read set and the inputs it read; its horizon | its expiry becomes the notified instant; it is re-derived at the next read |
| an output view | the same | it runs again after the operation; a changed result is delivered to its consumers |
| a trigger view | its read set | it runs again after the operation; the trigger's pending instant moves or vanishes |
| a storage word's store expiry (pipeline.md P3) | the word's fields; its horizon; a view registering on one of them; a transfer starting toward the word; a connected field output of the word (an inline store would bypass its delivery) | it becomes 0 (stores call) or the new horizon |
| a compiled unit | what access resolution baked: configuration fields (always fields, never timelines), a stage's address mapping and data transform, the words' timeline variants, the code pages, and the horizon of a baked field | it is invalidated: its entry cells unlink, a running unit ends at its next instruction boundary, and its memory is retired until no run is inside it |
| a transfer's resolved target | the stage mappings on its route (a remap moves the target) | the runner resolves the target again at its next beat |

A new kind of dependent is one more implementation of one trait (`notified`); the framework never names a kind
(Open/Closed).

## Notification
- **Causes:** a write in an operation; a delivery; a view registering (for a store expiry); a transfer starting
  toward a word; a horizon moving earlier.
- **When:** after the operation that wrote, carrying the instant at which the change becomes visible: the operation's
  instant for a field; the consumer's visible instant for an input (advance.md "Order"); a trigger's instant for a
  cap that moved earlier.
- **Order:** deduplicated per operation, then by dependent id, fixed at build. It never depends on the order in which views
  happened to run, on a peek, on a restore, or on where runs are sliced (lessons).
- **Cost on the write:** a field with no dependents costs one OR in the handler and, at the end, one load and a
  branch for its word of the write mask. With dependents, the cost is per dependent: an expire is a store, a view run
  is a view run, an invalidation is rare (configuration and code writes).
- **No loop over a model's width:** the end of an operation walks only the set bits of the write mask.

## The registry
Dense ids for sources and dependents, sized when the machine is built, so the write path allocates nothing (runtime
hygiene). A compiled unit's registrations are consumed by an explicit call of the registry when the unit is retired,
never by a `Drop` inside the registry's own notification loop.

## What it replaces
| Earlier mechanism | Where | Now |
|---|---|---|
| write marks that expire served values | state-time.md S-5, ../planned/memory-access/concept.md (earlier ideas) idea 4 | the write mask, notified after the operation |
| clock and input writers that expire served values | state-time.md S-5 | clock and input sources |
| access resolution's dependencies and their invalidation | pipeline.md P3 | compiled-unit dependents |
| "observed" bits on outputs | ../planned/memory-access/concept.md (earlier ideas) idea 11 | interest inputs and the agenda of advance.md |
| the engine's code-write invalidation | legacy engine | code-page sources with compiled-unit dependents |
| legacy's cell-tracking recorder (`DIRTY`, `FRAME`, `SPILL`, frames per cell) | legacy `sim-types` `track` | the operation record: two masks per operation, at field granularity, no frames inside model code |
| incremental-computation libraries | salsa, measured 10 to 25 times the hand-written mechanism (facts/lessons.md) | not used |

Not a dependency: a per-site guard that misses (pipeline.md P3). A miss is profile data, not a change of a fact.

## Types
| Invariant | Type |
|---|---|
| a source has exactly one writer | a field is written only by its model's code through `DerefMut`; an input type has no `DerefMut`; the framework's per-model state is private to the framework |
| a field's inner value can't be reached unrecorded | the field type has no public constructor, no `Clone`, no `Default`, and no trait impl that reads the value (its `Debug` shows its id); `#[model]` rejects any member that isn't one of model-api.md's member kinds; the model crates ban `mem::swap`, `mem::replace`, and `mem::take` (clippy `disallowed-methods`, as legacy) |
| a field's id is its own | ids are assigned by `#[model]` and the machine builder; a field can't be moved, so its id can't travel |
| a registration is the registry's | registrations are dense ids in the registry, consumed by the registry's own call |
| a notification carries a visible instant | `notified(source, at: Instant)`; `Instant` is world ticks |

## Invariants not enforced by types
- **`masks-complete`:** every read and write of a field reaches the operation record. Why no type: a view's `&self`
  read can't be tracked by the borrow checker. Exit: none while views are plain Rust. Tests: the served-off oracle (no
  serving, every read through the view) equals the served run on every workload; a property test of random views
  against random writes.
- **`interest-sound`:** a consumer turns its interest off only where the architecture says no change of the input
  can be observed (for an Arm line: while its interrupt is pending and inactive). Why no type: an architectural
  rule per core. Exit: none. Tests: the eager reference (interest on everywhere) against every workload, and cases
  for a pulse on a disabled line, ICPR with the line high, and WFE with SEVONPEND.

## Costs (framework-core spike, spikes/core.md; older targets below)
- a field read and write in a handler (target: one OR each); the end of an operation with no dependents (target: one
  load and a branch per written mask word);
- a view run's registration diff, and a notification per dependent;
- a unit invalidation and its recompile, on the `config` workload;
- the registry's memory per source (dense ids, no allocation on the write path).
The mmio spike measured marks (13 Ir unwatched, 25 per directly expired word, 221 with a scan) as the closest
mechanism.
