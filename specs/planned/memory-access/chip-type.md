# Feature 10: the chip as a type

Status: built, on memory-access, its `Soc` and `Written` reshaped by feature 12 ([bus.md](bus.md)); agreed by the human
(2026-12-04; [Decisions](#decisions)); its design read's findings are in
([Changes after the design read](#changes-after-the-design-read)); measured on feature 9's tip
([Speed](#speed), "Measured"). Milestone: [memory-access](README.md). It builds on feature 8's helper
([slow-path.md](slow-path.md)) and feature 9's instant ([instant.md](instant.md)), and replaces a decision of feature 3
([models.md](models.md#decisions), "No SoC type parameter"). The code it cites is 643969e59.

Oracle tests: 82a7cdece `tests/vectors/thumb/` `crates/sim-isa-armv8m/tests/isa/main.rs`
`crates/sim-model-cortex-m/tests/benchmarks/` `crates/sim-model-bench/tests/benchmarks/`
`bench/firmware/coremark-port/expected.txt` `bench/firmware/membench/expected.txt` `bench/firmware/code-in-ram/`
`crates/sim-model-cortex-m/tests/unit/end_to_end.rs` `crates/sim-engine/tests/props/`

## Goal
A chip is a type with its description: `CortexM<MyChip>`. The compiler builds each target's code into the access, and
no chip is made from a list at run time. One path stays, with the same instants, pieces, faults, and changes of code.
Done when:
- the [targets](#speed) hold, `generated` and the guest cycles are equal, and `bench/numbers.toml` is written anew;
- `Box<dyn SocState>` and a description handed over at run time are gone ([What it deletes](#what-it-deletes));
- the oracle tests pass with their data and assertions unedited (only lines that name a chip's type change);
- `./x gate` passes, and the engine's tests pass under memcheck with `--smc-check=all`, since `native.rs` changes.

## Interfaces
**A peripheral's author:** nothing changes. `MemoryMapped`, `ExecutableMemory`, `Access`, and the responses stay word
for word, `access.instant()` included; `Access` stays 16 bytes ([Decision 1](#decisions)).

**A chip's author**, in a crate interface as temporary as today's `Target`:

```rust
pub trait Chip: 'static {                              // sim::memory
    type State: Clone + Debug + PartialEq + 'static;   // the state struct, which holds the models
    const TARGETS: &'static [Target<Self::State>];     // today's description, the same struct and closures
}

#[derive(Clone, Debug, PartialEq)]                     // the bounds of `State`; a marker type needs none
struct MyChip { flash: Flash, ram: Ram }               // before: const CHIP: &[Target<MyChip>]; Soc::new(CHIP, chip)
impl Chip for MyChip {
    type State = Self;
    const TARGETS: &'static [Target<Self>] = &[/* as today */];
}
let core: CortexM<MyChip> = CortexM::new(config, Soc::new(chip), Translator::new()?)?;
```

`State` is a type of its own because tests describe `Flash`, `Ram`, or a `Vec` in several ways: a marker type per
description needs no wrapper, and no impl on a foreign type.

| Today | Becomes |
|---|---|
| `Soc`, `Soc::new(targets, state)` | `Soc<C: Chip>`, `Soc::new(state)` |
| `state::<S>()`, `state_mut::<S>()`, an `Option` | `state()`, `state_mut()`, a reference |
| `read`, `write`, `peek`, `fetch`, `marked`, `code` | the same on `Soc<C>` |
| `read_piece(piece, at)`, `write_piece(piece, value, at)` | `at` an `impl Fn() -> Instant`; `write_piece` answers `Result<Written, BusFault>`, `Written::{Same, CodeChanged}`, `#[must_use]` |
| `Core<I>`, `soc: Soc` | `Core<I, S: ?Sized>`, `soc: S` as its last field: `Core<Armv8m, Soc<C>>`; it coerces to `Core<I, dyn Code>` |
| `Translator<I>`, `CortexM`, the `__private` seams | `Translator<I, C>`, `CortexM<C>`, the same parameter |
| `Translate::translate`, `translate_first` on `&mut Soc`; `Armv8m::reset` on `&Soc` | on `&mut dyn Code`, `&dyn Code` |
| `TestMachine::DESCRIPTION` | deleted; `TestMachine: Chip<State = Self>` |

`sim::memory::Code` is the chip as the translator and reset see it: `code`, `peek`, and `fetch`, implemented by
`Soc<C>` through its methods of those names. Its `dyn` is off the hot path: a call per halfword translated, where
`SocState::peek` is one today, and one per key check ([Decision 3](#decisions)).

## How it works
```text
 read, write<I, C, FORM> ──► align ──► slot ──► target 0 to 7: its code, inline ──► value
                               │         ├────► target 8 and on: its pointer
                               ▼ cold    ▼ cold
                             split     bisection, no window
```
- **The route** keeps `Slot`, the windows, the marks, and the key, as one non-generic private `Routes` that `Soc::new`
  builds from `C::TARGETS`. `read_piece` compares the slot with 0 to 7; arm `I` holds only where `I < C::TARGETS.len()`,
  an associated `const At::<C, I>::TARGET: Option<Target<C::State>>`. The window's check and the call are the
  constant's, so LLVM inlines them. No macro, and no `match`, whose jump table costs 5 more per access. The eight arms
  pass clippy's limits by `#[expect(clippy::cognitive_complexity, reason = "…")]`, a table-shaped function.
- **One implementation.** `read_at(&Target, piece, at)` and `write_at(index, &Target, piece, value, at)`, both
  `#[inline(always)]`, do the window's check, the access, the mask, and the marks' test for every arm. `read_rare`,
  `write_rare`, `write_marked`, `split`, and `bus_fault` are `#[cold] #[inline(never)]` and call the same two.
- **Past eight targets**, a slot that names one window calls the constant's function pointer, still in the hot path and
  only in a chip of more than eight targets. **Several windows in 16 MB**, as the U585's peripherals have: the
  bisection in the cold function, then the pointer, so today's cost stays ([Limits](#limits)).
- **The instant** is the closure's, made where the `Access` is. A target that never calls `access.instant()` makes it
  dead code, which LLVM removes, under fat LTO also from a target's function it doesn't inline.
- **The helpers.** `read::<I, C, FORM>` and `write::<I, C, FORM>` replace `helper` with `reach`: 10 in all, five forms
  per direction, in the order of `AccessForm::ALL`. A direction is a function, not a branch, since a branch in code
  generic over the form's closure can't be covered ([Coverage](#coverage)). For one piece, the write
  helper sets the context's `changed` from `Written`, in place of `noting_change`'s reads of the key before and after;
  a split write keeps `noting_change`, since `Soc::write` answers no `Written`.
- **The engine** stays one instance per ISA: a private `Engine<I>` is today's `Translator<I>`, its methods on `&mut
  Core<I, dyn Code>`. `Translator<I, C>` is `Engine<I>` and a `PhantomData<fn(C) -> C>`, invariant in `C`; its
  `with_tables` gives the engine `helpers::<I, C>()`, which `Engine` keeps and `layout_of` takes, and `run(&mut self,
  &mut Core<I, Soc<C>>)` passes the core on by coercion.
- **No mismatch.** A core of another chip doesn't compile: "expected `Translator<Armv8m, CpuOnly>`, found
  `Translator<_, BenchMachine>`". One translator still runs many cores of one chip type, by their `CodeKey`.
- **Unsafe.** None in `sim`; `Translate`'s contract doesn't name the chip. `Context.space` is `*mut ()`, and the
  helper's one dereference of it is `&mut *context.space.cast::<Soc<C>>()`. SAFETY: `execute` writes the address of the
  core's chip at each entry; the code holds only the helpers of the table its `Engine` was made with; only
  `Translator<I, C>` makes and runs an `Engine`, with the table of `C` and a core whose chip is a `Soc<C>`; its
  `PhantomData<fn(C) -> C>` makes it invariant in `C`, so no coercion turns it into another chip's; the field is
  private, and no method gives the `Engine` out. A typed `*mut Soc<C>` would make `Context`, `CodeStack`, and every
  method of the engine generic over the chip ([Coverage](#coverage)).

## Invariants
- Instants, pieces and their order, faults at the access's address, values masked both ways: the same functions, tested
  by the same tests. Determinism: nothing new; the key's counter stays unobserved.
- **Marks and key:** `write_at` tests the marks on every way to a target; `write_marked` peeks, writes, peeks, and
  changes the key. `state_mut` takes a fresh key. `Clone` is `Soc::new` of the cloned state: a fresh key, no mark.
- **Equality:** `==` compares the states; the windows are the type's, and two chips don't compare.

### Invariants not enforced by types
- **`route-index`** stays: the index names a target of `C::TARGETS`, from which `Routes` is built; with no list of its
  own in `Soc`, only `Slot` can carry a wrong one. **`description-sorted`** and **`even-ends`** stay with their tests;
  a `const` check becomes possible and isn't built (it needs the human's approval). Reshaped by feature 13: the
  arms, the slots, and `Routes` gave way to a comparison tree, `route-index` and `description-sorted` with them
  ([route.md](route.md)).
- **`space-is-the-chip`**, new (reshaped by feature 12 as `space-is-the-core`,
  [bus.md](bus.md#invariants-not-enforced-by-types)): `Context.space` points to a `Soc<C>` of the helpers' `C`. No type
  carries it: the pointer crosses generated code. Exit: memory unsafety. Sites: the helpers' SAFETY comments, and a
  comment `// invariant-not-enforced: space-is-the-chip …` at `Translator::new` and `::run`, `with_tables`, and `execute`. Tests:
  two chips of different layouts run interleaved by their own translators, under memcheck, each judged by the values its
  loads give and its state struct holds; the compile test of a core of another chip.

## Coverage
llvm-cov counts a function's best single instance, not the union (`FAILED_APPROACHES.md`, "llvm-cov counts the best
single instantiation"; line 247: a test moved to another type parameter drops coverage). So 100 % says that one instance
ran every region, and nothing about the other chips'.
- **Generic over the chip:** `Soc<C>`, with `read_at`, `write_at`, the arms, and the cold functions, and the helpers.
  **Not:** alignment, `Pieces`, `Slot`, `Routes`, `Marks`, the key, `bus_fault`, the engine, and the translator.
- **The rules:** no branch on a form's property in code generic over the form or its closure; no branch on a chip's
  property but the arms' constants; what needs no target sits in `Routes`.
- **What shows it:** a chip of ten targets, `Wide`, reaches all eight arms, the pointer, the bisection, and no window in
  one instance. Measured on the prototype's first form (no pointer, a filler target, not the `Option`): of `read_piece`
  0 of 74 regions uncovered and of `write_piece` 0 of 83; a chip of two targets leaves 36 and 42, which the gate rightly
  ignores. An out-of-range filler target would leave its closures uncovered, hence the `Option`.
- **The engine's half** needs one instance too, of `read`, `write`, `split`, and `reach_pieces`. In sim-engine's
  tests/unit, `Wide` and one form per direction (`LDR` and `STR` with any alignment) take one piece, a bus fault, a
  `CodeChanged` in one piece, and a split that succeeds, one that changes code, and one that faults. `reach_pieces`'
  match on the direction stays generic over the chip alone, not the form.
- **What the gate doesn't see**, the other chips' arms, few tests see. Only sim-model-cortex-m's machine.rs and
  sim-model-bench's tests, with the benchmarks, reach the targets of the real chips; `test_routes!` runs a recording
  chip of the same windows, another instance, so it shows the windows and not the functions. A generic engine would fail
  the gate by that rule (not measured): one instance would have to run every arm of the run loop, and the tests of
  `CodeChanged` and of full arenas use different chips.

**For the lead, [concept.md](concept.md):** "The helper", the bullet on genericity: "The access is generic over the
chip and the form: the lookup, the target's code, and the cold paths. Alignment, the tables, and the engine aren't; one
test chip runs every region of the generic code, since llvm-cov counts a function's best instance." "The SoC and its
targets": the sentence "no builder, no macro, no trait" gets its exception, `Chip`, and "a search of the descriptions"
becomes a search of the chip's windows. "What it deletes" and the fast path stay. **[helper.md](helper.md):** a record
of a built feature; its Decision 2 (the `dyn` per access) gets a line "replaced by feature 10", and so does the
decision in [models.md](models.md#decisions). native.rs's and memory.rs's docs change with the code.

## Speed
Prototype on 643969e59, without feature 9, callgrind, host instructions saved per access on CoreMark /
`embench-statemate` / `membench-arrays-dot` / `membench-registers-poll-short`; each row includes those above it:

| Step | Saved per access |
|---|---:|
| 2, the type, through the constants' pointers | 12.0 / 14.0 / 20.6 / 7.9 |
| 3, the arms | 32.4 / 32.9 / 41.0 / 32.3 |
| 4, `Written` | 34.1 / 40.0 / 41.7 / 32.9 |
| 5, the closure, the access made per target, cold paths | 45.0 / 50.1 / 51.8 / 28.9 |

Over all 55 windows -34.7 %, every one lower, the least `membench-arrays-biquad` at -15.2 %; `generated` equal. The
study's V6 saved 46.1 / 49.3 / 56.1 / 34.8, and -35.7 %. The prototype has the closure with one helper; the two
directions' helpers are unmeasured. Feature 9's savings overlap (the instant is dead code here), so the **targets** are
on feature 9's tip, every one an estimate until it is re-measured there: after step 2 at least 11 / 13 / 19 / 7 saved
per access, step 3 at least 31 / 32 / 40 / 31, step 4 at least 33 / 39 / 40 / 31; no window higher, `generated` equal. A
step more than 2 short goes to the lead.

Step 5 has no target: it is decided on numbers measured after feature 9, in its parts, the closure, the access made per
target, and the cold paths. Feature 9 takes away most of what step 5 saves on the instant. The estimate of steps 2 to 5
together on its tip is 40 / 45 / 47 / 24, so step 5 alone is +6 / +5 / +5 / -9. Step 5 stays only if the limits of
Decision 2 hold with it; otherwise it is dropped alone (the human, 2026-12-04).

**Measured** on feature 9's tip 82a7cdece, by the author, per access saved; the targets above were the prototype's and
were not re-measured before the author started. Steps 3 and 4 fall short on `embench-statemate` and poll-short; the
human accepted these numbers in place of the targets (2026-12-04):

| Step | Saved per access |
|---|---:|
| 2 | 24.8 / 14.2 / 37.2 / -13.6 |
| 3 | 32.1 / 30.3 / 41.6 / 28.4 |
| 4 | 33.3 / 35.7 / 42.1 / 28.8 |
| 5, the closure (the access per target was built in step 3) | 34.8 / 34.6 / 44.3 / 26.0 |
| and `#[inline]` in place of four `#[inline(always)]`, after the diff read | 35.2 / 34.8 / 44.4 / 26.0 |

Over all 55 windows -28.04 %, every one lower (-34.91 % `embench-nsichneu` to -12.00 % `membench-arrays-biquad`);
`generated` equal. Step 5 stays: with every access reading the instant, the register windows are -11.0 % to -27.1 %
against feature 9's, and the merged models -23.0 % to -32.6 % against 36be0eef4. The helper keeps a frame for the
`Parts` that `Translate::align` returns; its removal is the backlog's `A-frameless-helper`.

**The register benchmarks**, whose models could read the instant at every access (a variant that isn't merged), window
against the same models on 643969e59:

| `membench-registers` | poll-short | timebase | status | items | writes | config | poll-long | mix |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| as merged | -21.1 % | -25.3 % | -27.7 % | -35.4 % | -30.5 % | -33.1 % | -19.4 % | -25.1 % |
| every access reads it | -10.7 % | -18.5 % | -21.9 % | -32.9 % | -20.8 % | -28.3 % | -8.5 % | -17.2 % |

**Cost per chip type** (two targets, the same example with 1 and with 17 chips, loaded machine): 0.13 s of build in dev
and 0.15 s in release; 16 KB of code in release (74 KB of functions in dev). Instances: 10 helpers, 10 `split`s, about
20 functions of `Soc<C>`, and in dev a closure each. About 30 chip types over all test binaries, about 15 of them run
the engine: some 5 s of a full build. `bench-machine-profile`'s helpers grow from 3.9 KB to 9.1 KB
with their cold functions.

## Limits
Measured on poll-short with variants of the bench machine, against today's machine:

| The peripherals are | Per access |
|---|---:|
| target 2 (as merged) | -28.9 |
| target 7: five more arms before it | -24.6 |
| target 8, by its pointer, in the hot path / in the cold function | -3.8 / +14.5 |
| one of two windows in the same 16 MB; today's code with the same two windows | +43.0; +41.4 |

A U585 has about 60 targets, most of them in the second group of three shared 16 MB regions: by these numbers it gains
for flash and SRAM and stays at today's cost, about 2 above, per peripheral access. A finer table (a slot per 4 KB of
the peripheral regions) and a wider chain are soc-boot's, measured on its description; nothing in the milestone needs
them.

## Tests that decide "done"
- **Oracle tests** and **instants:** as listed and as feature 9 left them; no data, count, or assertion changes.
- **New**, before the code where they compile against today's interfaces: `Wide` through `Soc::read` and `::write` at
  each width, each target, both window ends, past a model's bytes, over a mark that changes and one that doesn't, with
  the instant each target sees (sim tests/unit/wide.rs); the same chip through guest code, with the
  [engine's half](#coverage) (sim-engine tests/unit/wide.rs); two chips interleaved; `Written` per way to a target.
- **`Wide`'s place:** `sim_test_support::wide_chip!`, a macro as `test_routes!` is, defines it against the caller's
  `sim`, since `sim-test-support` takes no dependency on `sim`: one source for both crates.
- **Compile tests**, trybuild cases with their `.stderr`: sim-engine gets tests/compile/ and the dev-dependency: a core
  of another chip in `Translator::run`. sim's tests/compile/ gets `==` of two chips' `Soc`s and a state taken as another
  type, the claims that go below. The nextest filter `binary(compile)` takes both.
- **The test of the [README](README.md)'s row 11**, through `Soc::read` and `::write` (sim tests/unit/route.rs): a
  window whose end lies past 2^32, whose accesses up to the last address answer and where address 0 isn't held. Feature
  11 keeps the bounds checks alone. The study's other test, a window based at 2 modulo 4, is settled: such a window is
  a description error since every window's base and size are multiples of 4, and a word at an offset of 126 modulo
  128, over two words of `Marks`' bits, is tested in sim tests/unit/code.rs (the human, 2026-12-04; `even-ends` in
  [helper.md](helper.md)).
- **Mutations the author reports:** two arms swapped; an arm's index off by one; the marks' test left out of one way to
  a target; `write_rare` without the mask; the bisection's index taken as the slot.
- **Step 3's acceptance:** an llvm-cov run of memory.rs with `Wide`'s tests alone, before sim's other tests are adapted
  to it, at 0 uncovered regions of the generic functions.
- The allocation tests pass unedited but for types. `./x mutants` covers `sim` as today.

**Other authors' tests**, drafted by the author, uncommitted, committed by the lead, as in features 3 to 9. `Soc::new`
has 47 lines in 28 files:

| Change | Files | Kind |
|---|---|---|
| a `Chip` per description, `Soc::new(state)`, `state()` without `unwrap` | sim tests/unit: code, models, pieces, route (16 lines); memory.rs's docs | mechanical |
| `Core<Armv8m, Soc<X>>`, `Translator<Armv8m, X>`, `Soc<X>` in signatures and statics | sim-engine lib.rs tests; tests/unit: allocations, code, conditions, edges, forms, helper, instants, main, one_code, stops, stops/aligned, stops/kept | mechanical |
| the same; `Windows` in programs.rs generic over the chip | sim-engine tests/props: carry, cases, flags, main, programs (oracle) | mechanical |
| the same | sim-isa-armv8m src/translate: tests.rs, tests/flag_words, tests/stops, runs/mod; tests/unit: main, align, reset; tests/isa/main.rs (oracle) | mechanical |
| `CortexM<C>`, the machine's type in place of `state::<M>` | sim-model-cortex-m: src/breakpoints; tests/unit: debug, machine, main, reset, run; tests/benchmarks (oracle): harness, code_in_ram; examples/shared: bench, halt, profile, results; sim-model-bench: tests/unit: main, path; tests/benchmarks/main (oracle); sim-vectors src/rules/reads | mechanical |
| the doctests of memory.rs, sim-engine, sim-isa-armv8m, and sim-model-cortex-m lib.rs; `testing.rs` and `machine.rs`, product code | | mechanical |
| `check(description, width)` becomes `check<C: Chip<State = Seen>>(_: C, width)`: each description is a unit struct, whose value `test_each!` passes in its constant's place; `test_routes!` makes a local `Chip` | route.rs; sim-test-support | mechanical |
| `DESCRIPTIONS`, by size, and `CODE_ONLY`, by length, which a test picks from at run time, become one window of the largest size, the model shorter | sim-engine main.rs, sim-isa-armv8m tests.rs | claim kept: a model shorter than its window faults past its bytes ([helper.md](helper.md#what-each-item-becomes)) |
| `state::<Ram>()` of another type is `None`; chips of other descriptions aren't equal | models.rs (:624-633, :648-650), route.rs (:238-239) | claims that go: they don't compile any more |

## Steps
Each compiles, passes `./x check`, and is measured on the four benchmarks; the lead squashes them.
1. `Wide`'s tests, the one-window descriptions, and the test of row 11, on today's code.
2. `Chip`, `Soc<C>`, `Code`, `Core<I, S>`, `Translator<I, C>` over `Engine<I>`, `CortexM<C>`, with every call site; the
   route stays the slot and the bisection, the call the constant's pointer. It is one step: a parameter half way isn't
   compilable without a second mechanism.
3. The arms, the pointer past them, `read_rare` and `write_rare`.
4. `Written`, and `noting_change` out of the one-piece path; a split write keeps it.
5. `read` and `write` helpers, then the closure, the access made per target, and the cold paths, each measured alone
   after feature 9 ([Speed](#speed)); an `#[inline]` hint stays only where it saves.
6. `split.py`'s ranges, `bench/numbers.toml`, the docs.

## Alternatives rejected
- **A trait object** (today, and V4b, the path behind a vtable): an indirect call per access, and no target inlined.
- **V6, the runtime cast:** `Translator::of::<S>()` beside `new`, a checked cast of the chip at each entry, a panic on a
  mismatch, two paths. The type makes the panic a compile error.
- **`Chip` on the state struct, without `State`:** a wrapper for every `Flash`, `Ram`, and `Vec` that a test describes,
  since an impl on another crate's type doesn't compile, and for every second description of one state.
- **The chip's state as a generic of every method of the engine:** coverage, above.
- **A lazy `Access`** that carries the cycle and the clock, 24 bytes, computed in `access.instant()`: equal to the above
  where no target reads (dead code), where one block of five reads (-15.0 against -14.9), and 12 worse per access on
  poll-short where every access reads (-0.9 against -13.0 from today's merged models). A form that holds a reference to
  the run's entry by value was 7 worse on CoreMark and 15 on dot. Feature 9's smaller inputs may narrow it.
- **Both a chip type and a run-time `Soc`** kept for tests: two mechanisms for one concept.

## Risks
- LLVM's choices: the numbers rest on inlining and dead-code removal under fat LTO, which a later change of the target
  or the compiler can undo without a failed test; `./x bench`'s numbers are the check. The two direction helpers and
  feature 9's base are unmeasured.
- Coverage: a closure in a signature silently makes an instance per form; the rules above, and the diff read, catch it.
- Compile time grows with each test chip and with each target of a large chip, times 10 forms: ten helpers hold a copy
  of each inlined target. A chip of 60 targets compiles 8 of them inline.
- Step 2 is wide: about 45 files in one commit, mostly signatures; the diff read checks assertions by `git diff -w`.
- The `dyn Code` key check costs an indirect call at each return to Rust; `rust` of the windows shows it, and the sum
  above includes it.

## Mechanisms added, each with what it replaces
`Chip` and the type parameter: `SocState`, `Described`, and the run-time description. The arms: the trait object and the
pointer per access. `Code`: `Soc` as the translator's fetch. `Engine<I>`: `Translator<I>`'s body. `Written`:
`noting_change` around one piece. The direction's helpers: `reach`'s match.

## What it deletes
`SocState` with its seven methods, `Described`, `Box<dyn SocState>`, `as_any` and its downcasts, `eq_state`,
`clone_box`, `Marks::cleared`; `Soc::new`'s list; `TestMachine::DESCRIPTION`; `reach`, and `noting_change` for one
piece; the route tests' comparisons of chips of different types. For **the fast path** (12 and on) an assembly
stub per form calls the same `read` and `write` through the `AccessTable`: the table and the stub don't know the chip.

## At the rebased tip
memory-access is rebased onto main (417d647b2). Redone on feature 9's tip 82a7cdece: the `Oracle tests:` line's commit,
the numbers ([Speed](#speed), "Measured"), `bench/numbers.toml`, and `split.py`'s ranges (by the author). The other
cited lines stay 643969e59's. The list as it stood:
- the commit of the `Oracle tests:` line, and each cited line;
- the base of [Speed](#speed) and of the register benchmarks: every number, every target, and the files' counts;
- `bench/numbers.toml` is format 2: the window's `generated` and `rust` alone. The estimate and the store and forwarding
  counts are gone, so equal `generated` is what shows the generated code unchanged;
- `split.py`'s line ranges.

## Decisions
The human's, 2026-12-04, each as the draft recommended:
1. **`access.instant()`**: today's `Access` with its `Instant`, the computing removed by the compiler where a target
   doesn't ask, not an accessor that computes (which replaces the earlier decision for one). Why: 16 bytes, no change to
   the peripheral API, equal where nothing asks, 12 fewer per access where every access asks; the accessor's call and
   meaning are the same.
2. **The register benchmarks' limit.** No register window above feature 9's with the same models, where
   every access reads the instant; and the merged models' windows at least 15 % below 643969e59. Measured: the worst of
   each row is -8.5 % and -19.4 %. The base of the second is the rebased tip
   before feature 9, 36be0eef4 (the human, 2026-12-04), as the rule against the same code rebased.
3. **How far the parameter reaches.** `Soc`, `Core` (through `S`), `Translator`, `CortexM`, and the
   helpers; `Translate`, reset, and the engine stay non-generic through `&dyn Code`. Why: coverage, compile time, and
   a call rate of one per translated halfword.
4. **The eight arms' place.** A private list in `sim::memory`, the pointer past it. Why: no chip today has
   more than three targets; a chip author sees no limit but speed.
5. **The 47 call sites.** All in step 2 by the author, drafted uncommitted for other authors' files, the
   oracle files' type lines among them; no builder macro. Why: no compatibility layer (principle 7).
6. **A build without the parameter for tests.** None. Why: one path; tests describe chips in types as
   today's constants do.
7. **The claims that go** (chips of two types compare, a state of another type is `None`). They're deleted.
   Why: the compiler holds them.

## Changes after the design read
The lead accepted all 17 findings (2026-12-04); each rewrites the section it names:
- `fn(C) -> C` in the SAFETY argument, and the table that `Engine` keeps ([How it works](#how-it-works)); the sites of
  `space-is-the-chip`, and its test judged by values ([Invariants](#invariants)).
- The engine's half, line 247, the sentence on the descriptions' tests ([Coverage](#coverage)), and step 3's acceptance
  ([Tests](#tests-that-decide-done)).
- Targets as estimates on feature 9's tip, and step 5 decided in parts ([Speed](#speed), [Steps](#steps));
  [At the rebased tip](#at-the-rebased-tip).
- `tests/props/` among the oracle tests; the compile tests; row 11's test in step 1; `Wide`'s place; the file list and
  the unit value ([Tests](#tests-that-decide-done)).
- `noting_change` and `Written`'s `#[must_use]`; `MyChip`'s derives; the arms' `#[expect]`
  ([Interfaces](#interfaces), [How it works](#how-it-works)).

## Commits not kept
The commits this note names that neither main nor memory-access holds (643969e59, 82a7cdece, 36be0eef4 and 417d647b2)
were prototypes, spikes, baselines, or states before a rebase; they weren't kept, and the numbers here stand.
