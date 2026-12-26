# Feature 4b: masters beside the core

Status: design note; design read done, its findings and the human's answers in (2026-12-25). Milestone:
[dma](README.md). Builds on [feature 4a](bus-owner.md), the bus out of the core, and starts once
[feature 3b](membench-guest-time.md) is on the branch. Concept: [who runs the model](concept.md#who-runs-the-model).
Every `file:line` is at cb69c8408, before both; `memory.rs` is `crates/sim/src/memory.rs`. **[M]** marks what the
prototype showed ([its evidence](spikes/bus-owner/results.txt)), **[U]** what nobody verified.

## Goal
A chip lists masters beside its cores. A master's wake-up returns a transfer, the bus makes it at the wake-up's instant
and hands the answer back, and the master's stores reach the bus's code tracking. Done when:
- a test master on a toy chip reads a register and writes RAM, code, and a register, each at its instant;
- the write that starts it runs it at the write's own instant, before the core's next instruction;
- its write into the running loop takes effect at the core's next instruction, with the same result at every slicing;
- its write reaches both of two cores that run on one bus in turns;
- a chip that lists no master pays nothing measurable: at most 0.01 % in any window of `./x bench` against 4a;
- of the existing tests only [those that name a model's target](#tests-of-others-that-change) change; no stored cycle,
  trace, or ELF changes; `./x gate` passes.

**The user in this feature** is the test master alone. Feature 5 adds `BenchDma`, a test DMA whose channels contend,
and the speed of a unit.

## The public API
In `sim::memory`; the human agrees it word for word. As `Model` (`memory.rs:466`), these are temporary crate interfaces
until the API for building machines.

| Item | Today | Proposed |
|---|---|---|
| `Chip::MASTERS`, `Master`, `Step` | none | below |
| `Model::target` | `pub target: Option<u32>` (`memory.rs:524`) | `pub target: u32`: "The base of the model's target in [`Chip::TARGETS`], whose views hold its slot." |
| `Bus::WAKES`, crate interface | none | `pub const WAKES: bool`: whether the chip has a model or a master |
| every other item of `Model`, `Chip`, and `Bus` | | the same |

```rust
pub trait Chip {
    /// The chip's masters beside its cores, none by default, in the order in which they run where several are due at
    /// one instant. A master has a slot in the agenda, as a model has. A master whose `target` no target has, one whose
    /// target has a model or another master, or more than [`MAX_TARGETS`] models and masters together don't compile.
    const MASTERS: &'static [Master<Self::State>] = &[];
}

/// A master of a chip beside its cores, such as a DMA: a model whose wake-up issues transfers on the chip's bus.
///
/// It returns one transfer at a time and never makes one itself. The bus makes it at the wake-up's instant, with every
/// effect that a core's access has there, but that the core's own registers answer a bus fault, and hands its answer to
/// `answer`, which returns the next, until `wake` or `answer` returns `None`. Each transfer stands alone: where a write
/// is refused, the read before it has had its effect. Transfers over time are wake-ups over time: either function sets
/// the slot of the next one, after its own instant.
///
/// A master wakes after every model due at its instant, so its transfers see their changes, and before the core's next
/// instruction. After each call of `wake` and `answer`, before the transfer it returned, the bus delivers the outputs
/// it set and wakes the models due at the instant; what it stored through its view counts as written, as its transfers
/// do. It changes no other model but through a transfer or an output.
///
/// The callbacks of its target may set its slot at their own instant: the write that starts a DMA then runs it at that
/// instant, once the instruction ended. A plain access that the same instruction makes after that write sees the bytes
/// from before the master ran. A slot that a callback or a reaction set at the instant while the master ran wakes it
/// again after its `None`. The model bounds what firmware can chain at one instant, such as a list of descriptors that
/// loops: the bus doesn't.
///
/// A target sees a master's access at its instant, with no core's cycle: a count there answers by the instant.
///
/// (The example: a DMA of one word, started by a write of its register.)
pub struct Master<S> {
    /// The base of the master's target in [`Chip::TARGETS`], whose views hold its slot.
    pub target: u32,
    /// The wake-up at the slot's instant, with the view of the target's bytes: the first transfer.
    pub wake: fn(&mut S, &mut View<'_>, Instant) -> Option<Step>,
    /// The answer of the last transfer, at the same instant: the value read, 0 for a write, or the bus fault. The next
    /// transfer.
    pub answer: fn(&mut S, &mut View<'_>, Instant, Result<u32, BusFault>) -> Option<Step>,
}

/// One transfer that a [`Master`] issues.
///
/// Each is a transfer of its own, as on hardware, where a read and a write take two slots: a refused write leaves what
/// the read before it did, such as an item taken from a FIFO. A master can't ask beforehand whether an address is
/// routed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// A read.
    Read(Transfer),
    /// A write of the low bytes of the value.
    Write(Transfer, u32),
}
```

`Master` is `Clone`, `Copy`, and `Debug` by hand, as `Model` is. The example is a full chip,
as `Model`'s is: the doctest of `Master` in [the prototype's patch](spikes/bus-owner/b-masters.patch), which passes
**[M]**.

**Why the targets are required:** a slot starts empty, and only a view of its own target or its own wake-up sets it
(`memory.rs:522-524`). So a master or a model with no target never wakes.

## How it works
```text
 TrackedBus::wake(now, t), between runs ─┐
 a watched access, a slot due ───────────┤
                                         ▼
 wake_through: while the head t0 is due
   ├─ a model has it ──► every model due at t0, one operation ──► waves
   └─ else the first master due, its slot emptied:

        wake ──► its outputs ──► the models due ──► Step ──► the bus makes it ──► answer ──┐
                 delivered       at t0 wake                  at t0                         │
                      ▲                                                                    │
                      └────────────────────────────────────────────────────────────────────┘
        None: the same delivery, then back to the head
   every store ──► the record ──► Code::woke, Code::touched, Code::faulted: the bus's one tracking
```

- **Where transfers run:** in `wake_through` (`memory.rs:1647`), so in both places that wake models: `Bus::wake`
  (`:2557`), and a watched access that finds a slot due (`:2281`). The master's function has returned by then, so the
  state and the region are free, and a master may reach its own target.
- **The slots:** masters take the agenda's slots after the models'. `Agenda::first_at` gives the lowest slot of an
  instant (`agenda.rs:120`), so the order needs no code of its own. A target has one entry over both lists, so nothing
  wakes twice for one slot.
- **The order at one instant:** the models' wake-ups with their waves, the clock edge; then the masters in the list's
  order, each to its end; then the core. The order among masters is a convention, as in
  [the bench DMA](../../architecture/bench-board.md#the-order-at-one-instant).
- **After each call of `wake` and `answer`,** also one that returns `None`, the bus does two things before the transfer
  that the call returned:
  1. It delivers the outputs the call set, in waves, at the instant. So a line set in `wake` is seen by the transfer
     that `wake` returns.
  2. It wakes every model that this delivery, or the last transfer, made due at the instant, as before a core's next
     access.
- **A transfer wakes nothing itself.** The bus's general path wakes what is due before a callback (`:2281`). For a
  master's transfer that is compiled out; otherwise the next master would run inside this one's transfer.
- **One leaf for every target:** a master's transfer always takes the general path, `watched_general` (`:2260`), so a
  core's leaves keep their code.
- **The access** carries the wake-up's `Instant`, as host code's does, and no core's cycle. A count then answers by the
  instant, right and slower. `Edges::reach` makes no constants for an `Instant` (`signal.rs:537`), so those of the
  core's clock stay.
- **Alignment:** a `Transfer` is aligned by its type. A DMA that firmware gives another address splits it or refuses it
  itself.
- **Contention:** a DMA whose channels contend is one `Master`: a wake-up is a slot of the controller, and its state
  picks the channel. Two controllers don't delay each other, since the bus has no wait states.
- **The core's own registers** stay the core's: a transfer there meets no window, and such a one answers a bus fault
  **[M]**.

### A start at the write's instant
A callback of a master's target may set the master's slot at its own instant, so firmware's write of a control
register runs the DMA there, as [the bench DMA's lists](../../architecture/bench-dma.md#lists) ask. The
mechanism is the agenda's: the slot lies before the run's end, so the access ends the run (`agenda.rs:55`,
`memory.rs:2188`), and the wake-ups due run before the core's next instruction **[M]**. Three checks of a debug build,
none in a release build, hold the instants in order:

| Where | What is checked |
|---|---|
| after a callback, in the leaf (`after_callback`, `memory.rs:2220`) | of a model's target: the slot lies after the instant, as today. Of a master's target: at or after it. Which of the two is a constant of the leaf |
| after a reaction (`memory.rs:1609`) | the slot lies at or after the instant, as today |
| after each call of `wake` and `answer`, before its outputs are delivered | where the call changed its own slot, it lies after the instant |

- **The third is `wake-moves-on` for masters.** It compares the slot with what it was before the call. So a slot that a
  reaction or a callback set at the instant while the master ran, such as a FIFO's request during the beat that emptied
  it, is no breach: it stays, and wakes the master again after its `None` **[M]**. A master that wants to go on at its
  instant returns a `Step`, not a slot.
- **So a master wakes twice at one instant only where a transfer or an output lay between,** its progress. What the
  three don't bound is a chain of such progress: [`steps-end`](#invariants).
- **The limit:** a plain access that the starting instruction makes after its start doesn't see what the master did,
  since only a callback compares the head (`agenda.md:247`). For a model that reaches its own bytes; for a master, any
  byte it writes: `LDM` over a register whose read starts the DMA, then the word it writes, loads the old word **[M]**.
  The next instruction sees the new one. Firmware that starts a DMA by a store meets it only in an `STM` whose later
  words are the DMA's source or target.
- **An exception's frame** stacked onto a DMA's register starts it at the run's old end, the agenda's limit for frames
  (`agenda.md:245`).

### Its stores reach the code tracking
The hull of the wake-ups' stores, `Woke::stored` (`memory.rs:1628`), takes four kinds more: what `wake` and `answer`
stored through the master's own view, each transfer's stores, those of the reactions to either, and those of the models
woken between. Then nothing is new. Between runs the hull is the bus's record, which `Code::woke` tests (`code.rs:163`).
Inside an access it makes the answer a recorded change (`memory.rs:2298`), which `Code::touched` tests, or
`Code::faulted` where the access faulted. The tracking is [the bus's own](bus-owner.md#how-it-works), so one test serves
every core. The conditions of `Code::woke`, `Code::faulted`, `Faults::REACTED`, and `Bus::ENDS_RUNS` widen from
`C::MODELS` to `Bus::<C>::WAKES`; there is no second mechanism.

### The checks at compile time
In `All::MODELS` (`memory.rs:1298`). The two assertions of today's list, its messages, and their lines stay as they are,
since `.stderr` files quote them. After them, over the masters, each with a message and a compile test of its own:
- "a chip has at most 512 models and masters together";
- "a master's target is the base of a target";
- "a target has at most one model or master".

## What stays exact
- **Where runs split changes no result** **[M]**: the write into the running loop, the start at the write's instant, a
  wake-up inside an access, and a start that faults each give equal buses, cycles, and stops in one run and in slices of
  6 250, 7 000, and 33 333 ps.
- **The agenda's guarantees** hold for a master as for a model: its exact instant, before the core's accesses at it, but
  for the limit above.

### Invariants
- **`wake-not-before-now`** and **`wake-moves-on`** (`agenda.md:198-208`): as the table above says.
- **`wakes-are-local`** (`agenda.md:209`) holds for masters too: `wake` and `answer` get the whole state, and a direct
  change of another model would bypass its delivery and the record. They change another model only through a transfer or
  an output. The list's order decides between masters only for effects made so.
- **`from-is-the-producer`** (`signals.md:211`) names `wake` and `answer` of a master as places where an output is set.
- **`steps-end`, new:** the masters end after finitely many transfers at one instant. No type carries it. Exit: a hang
  at one instant, the same on every run, which the tests' watchdog finds, as with waves that never settle. A chain that
  firmware controls, a list of descriptors that loops or a DMA that starts itself, is the model's to bound; `BenchDma`
  does, since each block takes cycles and an empty one is an error. Test:
  `a_list_that_loops_ends_by_its_master_s_bound`.

## The cost
- **A chip that lists no master:** no row of `./x bench` rises over 4a's form by more than 0.003 %, and the generated
  code is the same **[M]**.
- **A unit** costs about 940 host instructions **[M]**: a read and a write between plain
  RAMs, one per 100 cycles, the run's end and start included. It is feature 5's starting point, no target here.
- **Every start ends a run,** where a start for a later instant ends one only if it lies before the run's end. Feature 5
  measures it **[U]**.

## For feature 5
Risks and costs that this feature creates and doesn't pay, since no machine has a master yet. None changes a result.

### The lookup of the table
Each transfer looks up its chip type's page table, `Table::of`, about 26 host instructions **[M]**. The bus has the
table, but on the path inside an access `Parts`, `Wired`, and `Reach` don't, and every leaf takes them. So a way through
them costs the core's accesses, which feature 5 measures if it wants the 26.

### `READS_CHANGE` turns on for the bench machine
- **Known:** a read may wake a master, whose write may reach code. So `Bus::READS_CHANGE` (`memory.rs:2452`) is true for
  a chip with a master, a target that backs bytes, and a watched target with a read callback. The bench machine has the
  last two, and its constant is false today (`sig.rs:36`). Turned on, each load passes its exit, as a store does, which
  changes `membench`'s generated code (`sig.rs:64-66`).
- **A way out [U]:** an access that wakes anything also ends the run (`memory.rs:2295`), and the next run's key check
  flushes, so the exit may not be needed. But a faulted read patches the exit all the same (`native.rs:1067-1072`), and
  would patch a stale one.
- **To measure:** `./x bench` on the bench machine with a master listed and never armed, the constant on and off: the
  generated code of `membench` and `coremark`. If the rise is too large: whether the exit can go, shown by a load whose
  wake-up writes the next instruction, plain and faulted, at every slicing.

### The stores of one wake are one range of addresses
- **Known:** the record is a hull, from the lowest address to past the highest (`memory.rs:1445`), and it spans one
  `Bus::wake`, which joins every instant due (`wake_through`). So it holds one unit's stores, or those of several units
  that fell into one long instruction. A master that writes a unit into SRAM below code there, and a backed byte of a
  register above it, covers the code between: right, and a flush of the translation cache per unit. Code in flash isn't
  between: on the bench machine it lies at 0x0800_0000, below the SRAM (`cpu_only.rs:21-25`).
- **To measure:** the flushes per unit of `dmabench`'s `periph` and `message` with the code in flash, where none is
  expected, and with the code in SRAM above the buffer. If firmware does the second: a test after each transfer, in
  place of one per wake, and what it costs a unit.

### A later call replaces a request made at its instant
- **Known:** a callback or a reaction may set the master's slot at the instant while the master runs, as a request line
  does. A later call of `wake` or `answer` that sets the slot, such as to the next unit's instant, replaces that request
  in silence: no check sees it. A DMA paced by a timer and a request line meets it.
- **To resolve in feature 5's note:** the bus keeps the earlier of the two, or the model reads `View::wake` before it
  sets the slot.

## Risks
- **The rebase on 3b,** in `memory.rs`. 3b puts the check of a listed count on the plain leaf and the quick path:
  `read_plain` (`:1918`), `write_plain` (`:2089`), `QuickRead`, and `QuickWrite` (`:1995`, `:2017`). This feature
  changes `Chip`, `Model`, `All::MODELS` (`:1298`), `wake_through` and `wake_instant` (`:1647`, `:1667`),
  `after_callback` (`:2220`), `watched_general` with its two callers `read_wired` (`:1948`) and `write_wired` (`:2112`),
  and the bus's constants and `new` (`:2445-2497`). Both meet only at the two callers. The cost is measured before 3b
  and again after.
- **Inlining:** `watched_general` gets a constant parameter and a second kind of caller. The prototype shows no change
  **[M]**.
- **A master started from a callback inside another master's transfer** runs after it, at the same instant, by the
  list's order: so a DMA that starts one listed before it runs it before the masters still due **[U]**; a test states
  it.

## Mechanisms added, each with what it replaces
- `Chip::MASTERS`, `Master`, `Step`: nothing; a chip has no other way to issue a transfer.
- `Bus::WAKES`: the tests of `C::MODELS` in `code.rs`, `native.rs`, and `Bus::ENDS_RUNS`.
- The slots, the waves, and the record are the agenda's and the bus's own.

**Deleted:** a model with no target, `Model { target: None, .. }`.

## The overlap with 4a
| File | 4a | This feature |
|---|---|---|
| `code.rs` | the rustdoc | the conditions of `Code::faulted` (`:158`) and `Code::woke` (`:165`) |
| `native.rs` | all else | the condition of the constant `Faults::REACTED` (`:1050`) |

## Tests of others that change
For the human's approval, all from `Model`'s required target. With them the whole
workspace's tests, doctests, compile tests by name, and benchmark tests with their stored cycles pass on the prototype,
and `./x memcheck -p sim-engine` too **[M]**.

| File | What changes |
|---|---|
| `sim`'s `src/memory/watched.rs` | **not set-up:** the chip's third model, `target: None` (`:149-152`), goes, and with it the first line of `a_model_clones_and_shows_its_target` (`:343`), which calls its wake-up; the same test expects `MODEL`, not `Some(MODEL)` (`:348`), and "target: 256", not "target: Some(256)" (`:349`) |
| `sim`'s `tests/compile/fail/too_many_models.rs` | `target: None` becomes `target: 0` (`:5`); its `.stderr` stays |
| `sim`'s `tests/compile/fail/model_of_no_target.rs`, `models_of_one_target.rs` | `Some(..)` goes, once and twice; their `.stderr` stay |
| `sim`'s `tests/unit/agenda.rs` | `Some(..)` goes, 7 models |
| `sim`'s `src/memory.rs` | `Some(..)` goes: 3 doctests, 2 models of its own tests |
| `sim-engine`'s `tests/unit/general.rs` | `Some(..)` goes, 3 models |
| `sim-model-cortex-m`'s `src/lib.rs`, the doctest; `tests/unit/agenda.rs`, 4; `asynchronous.rs`, `coded.rs`, `lines.rs`, `registers.rs`, `systick.rs`, 1 each | `Some(..)` goes |

No chip of the product has a model with no target: `sim-model-bench`'s `machine.rs` names one for each (`:373`, `:584`),
and its `Some(..)` goes too. The `.stderr` files stay as long as the quoted assertions keep their indentation; a level
less changes their white space.

## Docs that change
| Doc | What |
|---|---|
| [agenda.md](../../architecture/agenda.md) | the masters and their slots; the order at one instant; **Model** with "or none" (`:46`); `ENDS_RUNS` (`:119`); the guarantees (`:188-195`); the invariants above (`:198-212`); the limit on a later plain access (`:247`); the decision that names models with no target (`:259`) |
| [signals.md](../../architecture/signals.md) | `from-is-the-producer` (`:211`); a master's access as an `Instant`'s (`:174`) |
| [memory.md](../../architecture/memory.md) | the limit "a DMA, and any second master aren't built" (`:284`) |
| [coding-guidelines.md](../../architecture/coding-guidelines.md#runtime-hygiene) | the agenda's hot path gains a master's transfers, with their test |
| rustdoc | `Chip::MODELS` ("more than [`MAX_TARGETS`] models"), `Model`, `Bus`, `Bus::ENDS_RUNS`, `Bus::READS_CHANGE`, `Bus::head`, `Bus::wake`; the header of `memory/agenda.rs` ("one slot per model"); `View::wake_at`; `CortexM::run_until` |

## Steps
Each compiles and passes `./x check`, its tests first.
1. `Model`'s required target, with the tests of the list.
2. `Chip::MASTERS`, `Master`, `Step`, the slots, and the compile-time checks.
3. The transfers in `wake_through`, with their order, the checks, and the record, on toy chips in `sim`.
4. `WAKES` in the engine's conditions, and `READS_CHANGE`, with the tests on a core. `./x bench`.
5. The docs.

## Tests that decide "done"
Those marked **[M]** are written and pass on the prototype.
- **In `sim`, a toy chip with no core [M]:** a read and a write at the wake-up's instant, after a model's event at it;
  the order of two masters, and its reverse with the list's; an output set in `wake`, and one set in `answer`, each
  delivered before the transfer it returns, with the model it arms; the record of the master's own stores, of a
  transfer, and of a model woken between; a reaction that arms the master during its transfer, which wakes it again
  after its `None`; `wake`, and `answer`, setting its own slot at its instant, each a `should_panic`; a model's callback
  that does so, still one; the start at the write's instant, an access there that wakes it, and a plain one that
  doesn't; a master that starts another and reaches its own registers; a refused write after a read that keeps its
  effect; no allocation; `Bus::READS_CHANGE` and `ENDS_RUNS` true by a master alone.
- **In `sim`, more [U]:** a count at a master's access; two masters of which the later starts the earlier; the list that
  loops, of `steps-end`.
- **Compile tests [M]:** 513 masters; a master's base that no target has; a target of a model and a master.
- **In `sim-model-cortex-m`, a chip with one master, no model, and no connection [M],** so that only the widened
  conditions serve it, each at every slicing: the write into the running loop, and the start at the store's instant,
  whose next instruction is the patched one (`Code::woke`); a store that starts the master and refuses, whose run ends
  at the exception's entry (`Faults::REACTED`); a wake-up between two loads of one `LDM`, which writes the next
  instruction; one between two stores of an `STM`, the second refused, which writes the handler's code
  (`Code::faulted`); the limit, by an `LDM`. With each condition back at `C::MODELS`, a test fails.
- **In `sim-model-cortex-m`, more [U]:** a transfer that raises an interrupt line; a fault at the System Control Space.
- **In `sim-engine` [M]:** a master's write into the code of two cores in turns reaches both, and a wake with nothing
  due flushes nothing. The cases with no master are 4a's.

## Decisions
The human's, 2026-12-25.
- `Chip::MASTERS`, a list of its own beside `MODELS`, empty by default. Why: a chip without masters compiles to the code
  it has.
- A `Master` returns one transfer at a time and gets its answer before the next. Why: a write needs what the read
  answered, and nothing is allocated or bounded in number; model code never makes a transfer itself.
- A refused write leaves the read's effect in place, and a master can't ask whether an address is routed. Why: hardware
  makes two accesses in two slots.
- The enum is `Step`, not `Issue`. Why: the human's choice of name.
- A callback of a master's target may set the master's slot at its own instant; a model's may not. Why: a DMA acts at
  the instant of the write that starts it, as hardware reacts within the cycle.
- `Master`'s and `Model`'s target is required. Why: one with none can never wake, since only its own view sets its slot.
- The assertion on 512 models stays, and one of its own holds the sum. Why: a compile test of another author quotes it.
- A master's access carries an instant and no core's cycle. Why: it has none; a count answers by the instant.
- The order at one instant: the models' wake-ups, the masters in the list's order, the core. Why: every access of a
  cycle sees its edge's events; the order among masters is a convention, on hardware the arbiter's.
- The stores reach the code tracking through the wake-ups' record, with the conditions widened. Why: reuse before a
  second mechanism.
- A chip that lists none pays nothing measurable. Why: the ownership's cost is accepted on every chip, the masters' only
  where one is.
- A feature of its own, after 4a and 3b. Why: small and delicate, it is read apart from 4a's wide mechanical change, and
  3b changes the same file.
- The tests that change with `Model`'s required target are approved (the human, 2026-12-25): the model with no
  target in `watched.rs` goes with the line that calls it, two expected values there change (`Some(MODEL)` to `MODEL`,
  and the debug text), `too_many_models.rs` takes `target: 0`, and each `Some(address)` of a model's target becomes
  the address. Why: a model that can never wake can no longer be written, so its case stops existing.
