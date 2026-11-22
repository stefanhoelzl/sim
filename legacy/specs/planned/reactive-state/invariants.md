# Reactive state: invariants not enforced by types

Status: signed off by the human in the design discussion; four design reviews applied ([decisions](decisions.md))
Item: `A-reactive-state`
Read first: [promises](promises.md), [coding guidelines](../../architecture/coding-guidelines.md),
[time reference](docs/reference/model/time.md)

The section "Invariants not enforced by types" of this design, in the format of the
[coding guidelines](../../architecture/coding-guidelines.md): the named exceptions the design and its phases add, the
contracts that oracle tests cover instead of a named exception (with the reason each is no exception), a candidate
exception that enters only with a benchmark, and the existing exceptions each phase removes or changes.

```text
 contract of a model ──┬─► a type carries it ───────────► no entry
                       ├─► oracle tests compare from outside ─► contract, listed below
                       └─► neither ───────────────────────► named exception
```

A contract a type carries needs no entry. A contract whose violation shows as a difference in an oracle test (two
independent runs compared from outside) is a contract of the model's behavior, listed so that a reviewer sees why it
has no entry. Only a contract that neither covers is a named exception.

## Named exceptions
- **`timeline-value-and-next-change-agree`**: for every implementation of `Timeline` (D8.4), `value_at` and
  `next_change` agree. For one timeline value and an instant `t`, `value_at(u)` equals `value_at(t)` for every `u`
  from `t` up to, not including, `next_change(t)`, and `next_change(t)` is after `t`; where `next_change(t)` is
  `None`, the value stays `value_at(t)` from `t` on. `value_at(next_change(t))` may equal `value_at(t)`: a reported
  change that changes nothing is allowed (`map` reports every change of its source), because the framework compares
  values before it fires or delivers, and an expiry taken from it comes early, never late. A `Seek`
  implementation's `seek_from(t, v)` returns the first instant at or after `t` at which `value_at` gives `v`
  ([time reference](docs/reference/model/time.md)). `check_timeline` checks this contract (no change before the
  reported one), and `check_seek` checks that `seek_from` is exact.
  - Why no type carries it: the trait is open by decision (D8.4): models implement their own timelines (RTC calendar,
    the frame progress of a shift register, PWM with dead time), and two methods of arbitrary Rust code cannot be
    tied by a type. A sealed trait or a closed set of framework timelines would lose those models.
  - What breaks if violated: a value served from an entry with an expiry, a trigger scheduled at a next change, and a
    `when` guard that the framework schedules only for passing changes all trust `next_change`; a wrong answer is a
    missed or a spurious reaction, or a stale register value.
  - Exit: none planned. The exception leaves if every model timeline becomes a composition of framework timelines and
    the trait is sealed; that is a human decision.
  - Tests from outside: the framework helpers `check_timeline` and, for `Seek`, `check_seek` run as property tests for
    every implementation, the framework's own (`Clock`, `Counter`, `Step`, `Latch`) and each model's, in the crate's
    `tests/props/` binary; the model's L3 requirement tests and the L5 split-run and configuration equivalence tests
    compare the observed behavior.
  - At each implementation: the comment `// invariant-not-enforced: timeline-value-and-next-change-agree` on the `impl`
    (design input `R9-M9-02`, settled by D8.4).
- **`walk-value-type`**: the store a walk of a lazy pin's drive fills holds the type of the value that the model's
  `ModelDef::output` hands the walk for that port, so the walk's downcast of the store finds it.
  - Why no type carries it: `OutputSink::put` is generic over the value type, one method for every port of the model,
    so the walk sees the store only as `dyn Any`.
  - What breaks if violated: the walk's downcast fails, a bug of sim that panics at the read of the lazy pin.
  - Exit: a sink typed by the port it evaluates (an `output` per port, generic over its sink's value type), a change
    of the generated code.
  - Tests from outside: the lazy-pin and lazy-view tests of `sim-machine` that read a lazy pin through a host's read
    and through a register read (the entry in the `sim-periph` README names them).
  - At its site: the reason `invariant-not-enforced: walk-value-type` on the downcast.

### Added in phase 3
Phase 3 adds these named exceptions. Each has its full entry (the invariant, why no type carries it, the tests that
check it, and its exit) in the README of its crate; this table gives only the exit and the phase that takes it. "None
planned" means that no phase of this design builds the exit, and the exception stays after the last phase.

| Entry | Where | Exit | Phase |
|---|---|---|---|
| `irq-line-number` | [`sim-cortex-m`](../../../crates/sim-cortex-m/README.md) | the core reads its interrupt lines without `Note`: removed with `#[on_noted]`, `Note`, and the noted store | 5 |
| `helper-arity` | [`sim-cortex-m`](../../../crates/sim-cortex-m/README.md) | helper arguments typed per `Helper`, a public API change of `HelperCall` | none planned |
| `noted-line-in-group` | [`sim-periph`](../../../crates/sim-periph/README.md) | removed with `#[on_noted]`, `Note`, and the noted store, at the rebuild of the DMA handshake | 5 |
| `noted-line-in-range` | [`sim-periph-stm32`](../../../crates/sim-periph-stm32/README.md) | removed with `Note`: GPDMA's rebuilt handshake hands no line number to convert | 5 |
| `gpdma-channel-number` | [`sim-periph-stm32`](../../../crates/sim-periph-stm32/README.md) | a conversion of `sim-periph` from a bit set of ports and from a narrower range of port numbers | none planned |
| `slot-after-anchor` | [`sim-periph-stm32`](../../../crates/sim-periph-stm32/README.md) | removed with the beat engine: GPDMA's rebuild on a transfer master seeks its slots on the clock | 5 |
| `reaction-places` | [`sim-periph`](../../../crates/sim-periph/README.md) | `#[model]` refuses a model with as many `#[on]` methods as the place bits hold | none planned |
| `entry-ports` | [`sim-periph`](../../../crates/sim-periph/README.md) | `#[model]` refuses a model whose sampled inputs or outputs pass the port bits of a timer queue entry | none planned |
| `anchor-id-cells` | [`sim-periph`](../../../crates/sim-periph/README.md) | the build refuses a model whose cells pass the index bits of a cell id | none planned |
| `pin-drive-listed` | [`sim-machine`](../../../crates/sim-machine/README.md) | a pin's ends carry their maker, through a trait of `sim-periph` that the machine implements | none planned |
| `handed-clock-net` | [`sim-machine`](../../../crates/sim-machine/README.md) | `consume` hands the instance the net of each consumed clock output, which it gives back with the clock | none planned |
| `harness-handle` | [`sim-machine`](../../../crates/sim-machine/README.md) | port handles branded by their harness | none planned |
| `idle-executor` | [`sim-machine`](../../../crates/sim-machine/README.md) | a machine typed by its executor | none planned |
| `test-core-parts` | [`sim-machine`](../../../crates/sim-machine/README.md) | the test core holds its parts' typed handles, which carry their slots and pin makers | none planned |
| `cycle-cuttable` | [`sim-machine`](../../../crates/sim-machine/README.md) | a search graph whose clock edges are contracted into the cuttable nodes they lead to | none planned |
| `slot-index-u32` | [`sim-machine`](../../../crates/sim-machine/README.md) | slot tables indexed by `SlotId`, which the build hands out | none planned |
| `profile-key-u16` | [`sim-machine`](../../../crates/sim-machine/README.md) | the model macro refuses a model with more ports or triggers than a `u16` numbers (a trigger's plus one), and the machine hands out each index as a `u16` | none planned |

### Added in phase 4
Phase 4 adds these named exceptions, in the same form as phase 3's.

| Entry | Where | Exit | Phase |
|---|---|---|---|
| `latency-links` | [`sim-periph`](../../../crates/sim-periph/README.md) | none: a chain that grows needs an allocation per reply | none planned |
| `stall-reply-value` | [`sim-periph`](../../../crates/sim-periph/README.md) | a stall of its own type, a change of the agreed `Reply` API | none planned |
| `harness-access-completes` | [`sim-machine`](../../../crates/sim-machine/README.md) | `Harness::access` runs on the machine's hold (part 4.18); the hold repeats a stall when what its attempt read changes, and `same_instant` returns its replies once all completed (`OD4-15`); what stays is an access whose reads never change, which panics when no action of a model is due any more, or once it hasn't completed 1 s of simulated time after it started | 4 (narrowed) |
| `attempt-placed-reads` | [`sim-machine`](../../../crates/sim-machine/README.md) | none: no type tells model code that it runs in a stalling attempt, so a read of a cell without a place, of the model's own instant, of another row's cell, or of a cell of the machine's own is checked where the hold is listed | none planned |
| `image-store-slot` | [`sim-engine`](../../../crates/sim-engine/README.md) | none: a load-table entry that holds the word's `u16` slot costs the slow path's image test (`p1_uart_tx`, `s4_startup`) | none planned |
| `catch-up-granted` | [core and machine](../../architecture/core-machine.md#invariants-not-enforced-by-types) | phase 5's `TransferMaster`: the framework makes a writer's transfers, so its catch-up holds no `bus`; until then an access of a catch-up that is no own beat on an attached port panics, inside a walk or not, light or exact, and the old path answers it as before until 4.15a; guard: `held_tests.rs` `a_catch_up_past_its_grants_inside_a_walk_is_a_model_bug`, `a_catch_up_past_its_grants_at_the_end_of_a_run_is_a_model_bug`, `an_exact_catch_up_past_its_grants_is_a_model_bug` | 5 |
| `cpu-between-walks` | [core and machine](../../architecture/core-machine.md#invariants-not-enforced-by-types) | phase 5, part 5.7 (the end of the kept `bus` parameter): once no other handler holds a `bus`, the core's own bus is the only one `MachineBusHost` serves, so its host holds the chains by type; until then the core runs no handler with a bus while a walk has the chains, which no type carries (one host bundle `MachineHosts`, one `Env` for every instance, and hosts without chains may lend slot 0), and the core's own bus on a core whose ports an interconnect attaches panics where a walk has them; guard: `core_places_tests.rs` `a_cpu_on_an_interconnect_runs_like_on_an_address_space`, `an_unprivileged_access_to_a_ppb_offset_without_a_register_is_refused`; no test reaches the panic, as a test can place the core in no chain | 5 |

## Contracts covered by oracle tests
These contracts hold no type and get no named exception: each is a rule of the model's behavior whose violation the
oracle tests show as a difference between two independent runs, the same way they show any other model bug. The
reference configuration (the builder method `.per_beat()` of `Harness`, a `BuildOptions` setting) runs every
transfer per beat and calls `progress` after every beat; the configuration under test runs in bulk and calls
`progress` only at the framework's seven points
([transfers reference](docs/reference/model/transfers.md#progress-and-when-the-framework-calls-it)).

The asymmetry with the named exception above is intended: for these contracts an oracle exists, the same transfer
run in bulk and per beat, while nothing independent of the model can compute a model's own timeline to compare
with, so the timeline contract is a named exception with `check_timeline`.
- **Bringing progress up to date in steps equals doing it at once** (D13.2, D14.5): the cells `progress` writes after
  several calls equal those after one call for the same beats. Covered by the bulk against per-beat oracle tests of
  every transfer master. No exception: the reference calls `progress` after every beat, so any dependence on how the
  beats are split shows as a difference in the cells, the memory, or an interrupt instant.
- **Continuous cells are written unconditionally** (D14.5): `progress` writes the cells it touches at the start of a
  transfer with 0 beats (BNDT, SAR, DAR) on every call, also for 0 beats, so that the recorded write set is complete.
  Covered by the same tests. No exception: a conditionally written cell is missing from the recorded write set, so the
  framework does not call `progress` before a read of it; the bulk run then reads a stale value that the per-beat run
  does not.
- **Flags change only at the points the framework calls `progress`** (D14.5): a flag (HTF, TCF, a transfer error
  flag) changes only in a `progress` call at one of the seven points of the transfers reference: a transfer start,
  a read of a written cell, a reported beat (`Beat::report_progress()`), a transfer end, a basis change, a snapshot,
  or a full read buffer. Covered by the same tests. No exception: a flag set at another point appears at a
  different instant in bulk than per beat.
- **A stalling attempt writes only what starts the value it stalls until** (D11.3): every write of an attempt answered
  `Reply::stall_until` commits, so a target writes only what starts that change (a refill, OCTOSPI setting BUSY, the
  wake-up of a flash bank) and takes effect as an access only at the repeat. Covered by the target's L3 requirement
  tests through `Harness` with `TestCore`, whose accesses go through the real interconnect and stall like the core's,
  and by the L4 and L5 runs. No exception: it is the target's behavior per its spec, checked like any other answer of
  its write method, and the framework holds no state that a violation corrupts.

## Candidate exceptions
- **`bulk-answers-agree`** (design input `R8-bulk-actions`, phase 5): a closed-form bulk answer of a target agrees with
  its per-access actions. It enters only if the measurement of the actions in the framework's tight loop shows a need
  for a target (circular ADC with DMA, full-duplex SPI display, PDM to MDF, TIM-paced GPIO BSRR), with its entry here:
  why no type carries it, its exit, the property test per model against the actions, the L5 equivalence test, and
  `invariant-not-enforced: bulk-answers-agree` at each implementation.

## Existing exceptions the phases remove or change
Gate statement 7 needs a site for every entry of a built design, so each phase that removes the mechanism an entry
rests on removes or rewrites the entry in the same change:

| Entry | Where | Phase | What happens |
|---|---|---|---|
| `cpu-run-hooks` | [core and machine](../../architecture/core-machine.md) | 1 | rewritten or removed: announce and collect go, and the hooks' writes to the core's cells are tracked, so the guard tests memoized outputs instead |
| `clock-arm-before-build` | [timelines](../../architecture/timelines.md#invariants-not-enforced-by-types) | 2 | removed with `Trigger` fields; `timelines.md` holds no such entry |
| `agenda-due` | [core and machine](../../architecture/core-machine.md) | 2 | removed or rewritten: the clock lines and their timer queues go with clock epochs and lines |
| `slot-handle-model` | [core and machine](../../architecture/core-machine.md) | 3, 4, 6 | rewritten in phase 3 for the hidden seam of `DV3-machine-inspect` (`Handle<D>`, `Machine::find`, `Machine::model`) and the ends of `#[model]` wires; widened in phase 4 for the middleware steps of a chain (`walk.rs`, the `model_of` downcast; the machine's chains reach a step's slot by `dyn Instance::step::<M>`, the downcast to `InstanceOf<M>` that `Resolved` picks at build for the slot of the step's middleware model, and resolve a master port to its part's slot), whose exit is steps typed by their own instances; removed in phase 6 with the seam |
| `snapshot-part-own` | [snapshots](../../architecture/snapshots.md) | 3 | done: the pin nets' state is the wires' state; the entry stays for the parts of different types |
| `slot-lent` | [core and machine](../../architecture/core-machine.md) | 4, 5 | rewritten in phase 4: the interconnect refuses a lent slot at its window target (its register-policy layer, until the old path goes), and a walk lists its reads on a slot whose code ran in the walk that just ended (4.15a, `register_walk`); phase 5 removes it (handlers lose the bus) |
| `light-catch-up` | [instants and nets](../../architecture/instants.md#invariants-not-enforced-by-types) | 5 | removed with deferred writers and `#[catch_up]` |
| `cells-in-place` | [peripheral model](../../architecture/peripheral-model.md#invariants-not-enforced-by-types) | 3 | rewritten with no planned exit (`DP3-cells-in-place`, H-E2 (a)): outside the model crates no code moves a cell; the restore writes each cell in place and marks every cell written; a clippy fixture shows the ban refusing `mem::swap` of two cells in a `#[model]` module |
| `image-registry-order` | the `sim-periph` rustdoc | 3 | done: removed, because a `#[model]` model's register image is named by its type and never reaches the transplant |
| `state-serde-round-trips` | the `sim-periph` rustdoc | 3 | rewritten: its guards are the same two rules on `InstanceOf` |
| `stream-cell-order` | the `sim-periph` rustdoc | 3, 4 | added in phase 3: a model's n-th stream cell of the visit is its port table's n-th stream port; done: removed in phase 4, where each stream port's entry of the port table names its stream's cell (`StreamDef::place`) |
| `image-slots-u16` | the `sim-machine` rustdoc | 4 | done: removed in phase 4, where `ImageLayout` takes the extent and each view slot as `u16` literals of the register block macro, the `u16` extent the one source of the block's size (the layout reads its table of view slots only below it), and the decode of the placement and the engine's image mapping carry them as `u16`s; what stays is the narrower `image-store-slot`, the stored word's slot of a mapped access in the engine |
