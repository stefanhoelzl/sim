# Feature 4a: the bus out of the core

Status: design note; design read done, its findings and the human's answers in (2026-12-25). Milestone:
[dma](README.md). [Feature 4b](masters.md) builds the masters on it. Every `file:line` is at cb69c8408. **[M]** marks
what the prototype showed ([its evidence](spikes/bus-owner/results.txt)), **[U]** what nobody verified.

## Goal
`Core` holds the bus today, as its one master, with the tracking of the code translated from it. This feature gives both
an owner of their own, `TrackedBus`, which `CortexM` holds, and `Translator::run` takes it beside the core. No behavior
changes. Done when:
- `Core` holds the architecture's value alone and has no way to the bus;
- every change of the bus, whoever makes it, reaches the one tracking of that bus, by type, as today;
- cores that run on one bus in turns each run the bytes it holds, and flush nothing where nothing changed;
- every existing test passes with only the changes of [the list](#tests-of-others-that-change); no expected value,
  stored cycle, trace, or ELF changes;
- `./x bench cb69c8408`: every benchmark's window within 2 %, `membench`'s code-in-RAM kernels under 1.5 %;
- `./x memcheck -p sim-engine` and `./x gate` pass.

**Where the implementation exceeds a limit, or a test off the list has to change, the author stops and reports.**

Its user is `CortexM`. The masters, `Chip::MASTERS` and all that runs them, are 4b's.

## The public API
In `sim-engine`; the human agrees it word for word:

| Item | Today | Proposed |
|---|---|---|
| `Core` | `pub struct Core<I: Translate, B: ?Sized>` (`lib.rs:126`) | `pub struct Core<I: Translate>` |
| `Core::new` | `pub fn new(arch: I, bus: Bus<C>) -> Self` (`:138`) | `pub const fn new(arch: I) -> Self` |
| `Core::bus` | `pub const fn bus(&self) -> &B` (`:183`) | deleted: `TrackedBus::bus` |
| `Core::bus_mut` | `pub fn bus_mut(&mut self) -> &mut B` (`:189`) | deleted: `TrackedBus::bus_mut` |
| `Core`'s `Clone` | by hand: a clone of the bus, a fresh key (`:210`) | derived |
| `Translator::run` | `pub fn run(&mut self, core: &mut Core<I, Bus<C>>, budget: Budget) -> Progress<I::Stop>` (`:450`) | `pub fn run(&mut self, core: &mut Core<I>, bus: &mut TrackedBus<C>, budget: Budget) -> Progress<I::Stop>` |
| `TrackedBus` | none | below |
| `Core::wake`, crate interface | `pub fn wake(&mut self, through: Instant, t: Instant) -> Instant` (`:155`) | `TrackedBus::wake`, below |
| `Core::hand_over`, crate interface | `pub fn hand_over(&mut self, take: impl FnOnce(..))` (`:174`) | `pub fn hand_over<C: Chip>(&mut self, bus: &mut TrackedBus<C>, take: impl FnOnce(..))`, `take` unchanged |
| `Core::resume`, `Translator::new`, all of `CortexM` | | the same |

```rust
/// A core: the architecture's value, which holds the core's state.
///
/// It holds no bus, no clock, and no budget: a run takes them ([`Translator::run`]). It knows nothing of the code
/// translated for it: the bus it runs on keeps that ([`TrackedBus`]).
#[derive(Clone, Debug)]
pub struct Core<I: Translate> { /* private */ }

/// The bus of a chip, with the tracking of the code that was translated from its bytes.
///
/// It is the bus's one owner. A run borrows it for its time, so the cores of a chip use it in turns. Every change of
/// the bus's bytes reaches the tracking: a core's store, a wake-up's, and host code's, which changes the bus between
/// runs through [`TrackedBus::bus_mut`]. After a change of translated code, every translator discards what it holds
/// before it next runs a core on this bus.
pub struct TrackedBus<C: Chip> { /* private */ }

impl<C: Chip> TrackedBus<C> {
    /// `bus`, from which nothing is translated yet.
    pub fn new(bus: Bus<C>) -> Self;

    /// The bus.
    pub const fn bus(&self) -> &Bus<C>;

    /// The bus, to change it outside a run. The tracking forgets what was translated, since it sees no change made
    /// through the reference: the next run on this bus, of any core, translates anew.
    pub fn bus_mut(&mut self) -> &mut Bus<C>;

    /// Wakes the models of the chip due at or before `through` ([`Bus::wake`]) and sets the end of the next run to the
    /// earlier of the agenda's head after it and `t` ([`Bus::end_run_at`]), which it returns. Where a wake-up stored
    /// into translated code, that code is discarded, as after a core's store; it is kept otherwise. A crate interface.
    pub fn wake(&mut self, through: Instant, t: Instant) -> Instant;
}

impl<C: Chip> Clone for TrackedBus<C>;   // a clone of the bus, from which nothing is translated yet
impl<C: Chip> Debug for TrackedBus<C>;   // by hand, with no bound on `C`, as `Bus`'s
```

What a user writes, with `arch`, a `Bus` named `bus`, and `budget` as in `sim-engine`'s doctest (`lib.rs:39-80`):

```rust
let mut core = Core::new(arch, bus);              // before
translator.run(&mut core, budget);

let mut core = Core::new(arch);                   // after
let mut bus = TrackedBus::new(bus);
translator.run(&mut core, &mut bus, budget);
```

## How it works
```text
 CortexM<C>, the machine of one core
 ┌───────────────┐   ┌───────────────────────────────────┐   ┌───────────────────────┐
 │ Core<I>       │   │ TrackedBus<C>: Tracked            │   │ Translator<I, C>      │
 │  arch, state  │   │  code: Code, key, ranges, hulls   │   │  the blocks of one    │
 └──────┬────────┘   │  bus:  Bus<C>                     │   │  key                  │
        │            └─────────┬─────────────────────────┘   └───────────▲───────────┘
        │ &mut arch            │ &mut Tracked<dyn Code>                  │
        └──────► Running ◄─────┘     every return to Rust: the bus's key is the blocks'? else flush
                    │
                    ▼
 Context { state, space } ──► code ──► helper: space, less a constant ──► Tracked<Bus<C>>: code, bus
```

- **One tracking per bus.** `Code`, the ranges, the hulls, and the key, moves as it is from `Core` into a private
  `Tracked<B: ?Sized> { code, bus }`, the bus its last field, so that `Tracked<Bus<C>>` coerces to `Tracked<dyn Code>`,
  as `Core` does today.
- **Who borrows:** a run borrows the core and the bus mutably to its end, `Core::hand_over` both between runs, and
  `TrackedBus::wake` the bus alone, since a wake-up needs no core.
- **When code is current:** by today's one compare, the bus's key against the cache's at every return to Rust
  (`Engine::check`, `lib.rs:594`). Everything that makes code stale changes the key the check sees:

| What happens | What the check sees |
|---|---|
| a store of any core, a wake-up's, a lowered write limit | a fresh key of this bus, as today |
| host code's `bus_mut` | a fresh key at once, as today |
| another bus, two buses swapped, a clone | the other bus's own key, since no two hold one (`code.rs:35-37`) |

- **Several cores on one bus** are today's case of several translators on one `Code`, which `lowered.rs:119` tests. A
  store of one core into code another runs takes a fresh key, and each translator compares it before it runs a block.
  Where nothing changed, cores in turns flush nothing, with a translator each or one shared **[M]**.
- **The seam `__private::write`** takes the bus alone: `write(&mut TrackedBus<C>, transfer, value, at)`. It can't miss a
  core, since there is one tracking to tell. The seam `marked` takes the bus as well.
- **The lines' record** stays in the chip's state, which `Core::hand_over` drains. It changes no byte that a fetch
  reads, so it leaves the tracking alone, as today.

### The helpers
Their code is today's but for the types. `Context` doesn't change.

| | Today | After |
|---|---|---|
| the engine runs | `Core<I, dyn Code>` | a private `Running { arch: &mut I, tracked: &mut Tracked<dyn Code> }` |
| `Context::space` | the bus, with the provenance of the whole core (`native.rs:134`, `:668`) | the bus, with the provenance of the whole `Tracked` |
| `entered` | `entered<I, C>`, by the bus's offset in `Core<I, Bus<C>>` (`:701`) | `entered<C>`, by its offset in `Tracked<Bus<C>>`; so `wiped`, `wiped_ended`, and `refresh` lose `I` too |

`wrote` keeps its `&Space`, so it tests a change through `&Code`. Only `wiped`, `wiped_ended`, `read_changed`,
`reacted`, and the split accesses take `&mut Code`.

**Why the pointers are sound,** which memcheck can't see, since it checks addresses, not aliasing:
- `state` comes from the borrow of the architecture's value and `space` from that of the `Tracked`, two values that
  don't overlap. `space` is a raw pointer to a field, made from the raw pointer to the whole with no reference between
  (`bus_of`), so the step back stays inside what it may reach.
- Both are made anew at every entry of the code (`lib.rs:856`). Between that and the return the engine uses neither
  borrow, so nothing invalidates them.
- A helper makes its `&mut Code` and `&mut Bus<C>` from `space`, two fields apart, for its own call. A helper that goes
  on in another uses neither past the jump, and the other makes them anew. That isn't enough for a parameter: a
  function's reference parameter holds to the function's end, used or not. So a helper that goes on in another has no
  reference parameter to what `entry` reaches, by itself or in a `Space` by value. `read_answered` had both, before
  this feature too; it takes `entry` alone and makes the references in its one arm that uses them. `write_answered`
  and `wrote` take a `&Space`, which holds the caller's two pointers and not what they point to.
- The generated code writes the region, an allocation of its own that the bus points to, by an address exposed at the
  refresh, as today.

## The cost
`./x bench cb69c8408` **[M]**; the generated code is the same on all 70 rows:

| Benchmarks | Window |
|---|---|
| `irqbench-pendsv-switch` | +1.32 % |
| `irqbench-systick-wfi` | -0.09 % |
| every other, `membench-code-*` among them | at most 0.01 % |
| all | +0.02 % |

- **The store's extra instruction is gone.** The dropped form's +0.52 to +1.17 % on `membench-code-*` was the load of
  the tracking's address from the context. Here the address is `space` less a constant, as today.
- **`irqbench-pendsv-switch`** leaves the code for Rust more than any other. The rise is in `Engine::ended` and
  `Engine::resume` (1.09 and 0.87 million host instructions more, of its 165 million), which now reach the state and the
  bus through the two references in `Running`, where one pointer led to both **[M]**.

## Tests of others that change
For the human's approval. With these changes and the new file, the whole workspace builds with every target and feature,
and its tests, doctests, compile tests, and benchmark tests with their stored cycles pass **[M]**
([the edits](spikes/bus-owner/a-tests.patch)).

| Crate | File | What changes |
|---|---|---|
| `sim-engine`, 21 | `src/lib.rs`: the doctest and `mod tests` | a core and a bus; the engine's private calls get a `Running` |
| | `tests/unit/main.rs` | the fixture `Timed` gets the bus, with `bus`, `bus_mut`, and a `marked` that takes a `Timed`; `mod turns` |
| | `tests/unit/callbacks.rs`, `lowered.rs`, `ranges.rs`, `signals.rs`, `wide.rs`, `windows.rs` | the import of `marked`, from the fixture |
| | `tests/unit/code.rs` | the same import; `in_range`'s signature |
| | `tests/unit/clocks.rs`, `instants.rs`, `runs.rs` | `core()` gives a pair; `seen` takes the bus or the pair |
| | `tests/cuts/cases.rs`, `programs.rs` | the fixture `Clocked` gets the bus |
| | `tests/compile/fail/core_bus_assigned.rs`, `core_literal.rs`, `core_of_another_chip.rs`, and their `.stderr` | below |
| | `tests/compile/main.rs` | a comment that names `Core::bus_mut` |
| `sim-arch-armv8m`, 14 | `src/lib.rs`: the doctest | a core and a bus |
| | `src/translate/runs/mod.rs`, `src/translate/tests/flag_words.rs` | the fixture `TestCore`; a pair |
| | `tests/exceptions/main.rs`, `below_scs.rs` | the fixture `Machine` gets the bus; a pair |
| | `tests/exceptions/asynchronous.rs`, `interrupts.rs`, `limits.rs`, `registers.rs`, `systick.rs`, `waking.rs` | `core.bus()` of a `Machine` becomes `bus.bus()` |
| | `tests/isa/main.rs` | a pair |
| | `tests/unit/main.rs`, `align.rs` | the fixture `TestCore`; a pair |
| `sim-model-cortex-m`, 5 | `tests/unit/agenda.rs`, `asynchronous.rs`, `coded.rs`, `lines.rs`, `registers.rs` | where a test drives the engine's `Core` itself; `wake` on the bus |
| `sim-vectors`, 2 | `src/plan/limits/tests.rs`, `src/rules/reads.rs` | a core and a bus. `reads.rs` is a tool's code, not a test |

- **In the unit tests every change is set-up:** how a test builds a core and a bus, or names them. Where an assertion's
  line changes, it names the bus another way; no assertion moves, and no value changes.
- **The three compile fixtures change what they show,** and the compiler's text with it: no assignment to the bus inside
  a `TrackedBus`, no literal of a `Core`, and no run on the bus of another chip.
- **Approved after the diff read** (the human, 2026-12-25): comments alone, which give the key and the code tracking to
  the bus, not to the core, in `sim-engine`'s `tests/unit/main.rs`, `code.rs`, `callbacks.rs`, `signals.rs`, and
  `tests/cuts/cases.rs`, and in `sim`'s `tests/unit/code.rs`; and `core_literal.rs`, which cites
  [exceptions.md](../../architecture/exceptions.md) and loses its unused chip, with the line numbers of its `.stderr`.
- `sim-model-bench` and `sim-test-support` don't change, and `sim` only in that comment and the rustdoc of `Fetch`.

## Docs that become false
| Doc | What |
|---|---|
| [memory.md](../../architecture/memory.md) | "the bus's only master" and the picture (`:11-32`); `Core<I, Bus<C>>` (`:82-86`); `Code` as a field of `Core` (`:169`); the key and "every writer" (`:193-199`); `space-is-the-core`; the limit "the bus has one master, the core" (`:284`); the decisions "The code tracking is the core's" (`:314`), "The core owns the bus" (`:317`), and "A code key per core" (`:319`) |
| [exceptions.md](../../architecture/exceptions.md) | the picture and `Core` (`:19`, `:32`); `Core::new` takes "a bus" (`:68`); the public items lack the owner (`:188`); `space-is-the-core` (`:211`); the decision "The core owns the bus" (`:255`) |
| [agenda.md](../../architecture/agenda.md) | `Core::wake` (`:18`, `:42`, `:70-76`, `:157`, `:261`); `Core::bus_mut` (`:76`) |
| [signals.md](../../architecture/signals.md) | `Core::bus_mut` in `drive` (`:106`, `:250`) |
| [interrupts.md](../../architecture/interrupts.md), [access-site.md](../../architecture/access-site.md) | `Core::hand_over`'s bus (`:26`, `:180`); the invariant's name (`:235`) |
| rustdoc | `sim-engine`'s crate text (`lib.rs:30-37`); `Engine::refreshed` ("a core whose bus changed has a fresh key", `:487-489`); native.rs (`:132`, `:647-714`, `:1514-1523`, `:1561`); `CodeKey` and the header of code.rs; `CortexM::drive` ("The core forgets what it translated") |

**What the decision at memory.md:314 becomes:** the code tracking is the bus's, in `sim-engine`, beside the bus in
`TrackedBus`, whose fields are private. Why: the tracking says which of the bus's bytes were translated, so one per bus
is right for every core and every master. The old reasons still hold: the types cover every writer, a host's write
included, and `Code` and `CodeKey` stay private to the crate that uses them.

## Risks
- **`space-is-the-core` becomes `space-is-the-bus`:** `space` points to the bus of a `Tracked<Bus<C>>` of the helpers'
  `C`. It still has no type, for the same reason. `Translator::run` takes a `TrackedBus` of the translator's own `C`,
  which keeps it. Its tests stay.
- **An aliasing rule broken by a later edit** shows in no test. The diff read checks native.rs against the argument
  above **[U]**.
- **The engine's return path** is where the cost lies. `./x bench` is the check; the limit is 2 %.

## Mechanisms added, each with what it replaces
- `TrackedBus` with `Tracked`: `Core`'s fields `code` and `bus`, with `Core::bus`, `bus_mut`, `wake`, and its `Clone`.
- `Running`: `Core<I, dyn Code>`, the coercion.

**Deleted:** `Core`'s parameter `B`, its fields `code` and `bus`, the four items above, and `space-is-the-core`.

## The overlap with 4b
| File | This feature | 4b |
|---|---|---|
| `code.rs` | the rustdoc | the conditions of `Code::faulted` (`:158`) and `Code::woke` (`:165`) |
| `native.rs` | all else | the condition of the constant `Faults::REACTED` (`:1050`) |

## Steps
Each compiles and passes `./x check`.
1. `TrackedBus`, `Core<I>`, `Running`, and `CortexM`'s field, with the tests of the list and the new ones, in one step:
   a changed signature leaves no smaller one that compiles. Then `./x bench` and `./x memcheck -p sim-engine`.
2. The docs.

## Tests that decide "done"
Every existing test, on top of the limits of [the goal](#goal). New, `sim-engine`'s `tests/unit/turns.rs`, each case
with one translator that the cores share and with one each; all pass on the prototype **[M]**:
- one core's store into code the other runs, and the same write from Rust, `__private::write`: both run the new code;
- one core on two buses in turn: it runs each bus's code;
- two buses swapped, the owners and the buses inside them: each core runs the code of the bus it is given;
- a clone, then a store into the original: each core runs its own bus's code;
- host code's write between runs, by a transfer and by the view: both cores run the new code;
- cores in turns on a bus that nothing changes: no flush.

Without the change in `bus_mut`, three of the fourteen fail **[M]**. The cases with a master are 4b's.

## Decisions
The human's, 2026-12-25.
- The bus gets an owner of its own, held by `CortexM`, and `Core` has no way to it. Why: the bus is the chip's, and a
  core is one master among several.
- The owner holds the code tracking (from the design read). Why: whether code is current is a question about the bus's
  bytes, so it has one answer per bus. Kept in the core, it took two compares, a flush at every turn of two cores, and
  an instruction per store.
- The owner is `TrackedBus`, not `SharedBus`. Why: the name says what it adds to a `Bus`. "Shared" reads as shared
  ownership or a lock, and there is neither.
- The cost is accepted on every chip, within 2 % for each benchmark and under 1.5 % for `membench`'s code-in-RAM
  kernels. Why: the bus out of the core is the cleaner design.
- Feature 4 is two features, each of one author, this one first. Why: this one is wide and changes no behavior, 4b small
  and delicate; a moved line and a changed one can't be told apart in one diff.
- The tests of cores in turns are this feature's. Why: what they test is built here.

**Dropped:**
- The tracking in `Core` and the owner with one word, the key of the core that saw every change ([the
  patch](spikes/bus-owner/x-dropped-owner.patch)). Why: the reasons above; and `__private::write` took a core and a bus
  but neither compared the word first nor stored the key after, so a write by core A into the code of core B, which ran
  last, left B running stale code.
- What memory-access's `bus.md` (at 53b89502d) rejected, and this form isn't: **the marks in the translator** miss what
  another translator changed, while here every translator compares the bus's one key; **a content key in the bus with a
  public field** misses a host's write between runs, while here the fields are private and `bus_mut` takes a fresh key.
- The list of other authors' tests that change is approved (the human, 2026-12-25), the three compile fixtures of
  `sim-engine` whose `.stderr` names `TrackedBus` or the new `Core` among them: a compile test's message names the
  types its rule is about.
- `irqbench-pendsv-switch` at +1.32 % is accepted as it is, with no tuning asked for (the human, 2026-12-25); the
  limit stays 2 % a window. Why: one kernel that enters and leaves runs at each switch pays for the two references
  at a run's start and end.
