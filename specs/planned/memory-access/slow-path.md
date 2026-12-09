# Feature 8: a cheaper slow path

Status: built; agreed by the human (2026-12-03), its two decisions taken; on memory-access
rebased onto main d17d639ff, with features 1 to 4 of fast-tests and fat LTO; its design read's findings are in
([Changes after the design read](#changes-after-the-design-read)).
Milestone: [memory-access](README.md). It builds on feature 4's helper ([helper.md](helper.md)) and feature 5b's marks
([code-in-ram.md](code-in-ram.md)), takes its steps from the profile of feature 7's tip, and reuses feature 7's split
([measurement-report.md](measurement-report.md#per-access)). The code it cites is memory-access's tip
d83db02f0: lean-code's budget in r15, the context through rsp, the access's call passing the budget in r8 and the
context by `lea rdi, [rsp + N]`, blocks aligned to 64 bytes, and kept blocks.

Oracle tests: d83db02f0 `tests/vectors/thumb/` `crates/sim-isa-armv8m/tests/isa/main.rs`
`crates/sim-model-cortex-m/tests/benchmarks/` `crates/sim-model-bench/tests/benchmarks/`
`bench/firmware/coremark-port/expected.txt` `bench/firmware/membench/expected.txt` `bench/firmware/code-in-ram/`
`crates/sim-model-cortex-m/tests/unit/end_to_end.rs`

## Goal
Every access costs fewer host instructions on the slow path, which stays the oracle of every fast path, with the same
observations: the same instants, pieces, faults, and changes of code. The steps are the human's (2026-12-03): the
`BlockOut` boxed, fat LTO, then the candidates fat LTO doesn't cover, P1, P2, P3b, P4, P7, and P8 of the profile; P9,
`unsafe` in `sim`, is out. Done when:
- the [target](#speed) holds on the four benchmarks, every window of `bench/numbers.toml` falls, and `generated`
  stays equal;
- the oracle tests pass with their data and assertions unedited, and the benchmark tests with their stored cycles;
- `measurement/split.py` splits the access at the new call site and helpers with at most 5 % of its cost unattributed
  ([The split](#the-split));
- `./x gate` passes.

## Public API
None. The crate interfaces ([process](../../process/README.md#public-api)), each with its step:
- **`sim::memory::Piece`** (5): one naturally aligned piece of an access, its address and width private. An author
  makes one only by `Piece::new(addr, width) -> Option<Piece>`, `None` for an unaligned pair. `Pieces` holds three
  `Piece`s in place of three widths; inside the module it makes them by the widest aligned piece at an address, today's
  `largest` (memory.rs:674-682), which is aligned by construction.
- **`sim::memory::Parts`** (5): `One(Piece)`, an access the core makes one piece, or `Split(Pieces)`, every other one:
  the pieces of a split, and the refused access, `Pieces::refused`. **`Translate::align`** returns it in place of
  `Pieces`.
- **`Soc::read_piece(Piece, Instant) -> Result<u32, BusFault>`** and **`Soc::write_piece(Piece, u32, Instant) ->
  Result<(), BusFault>`** (5): a route miss and the target's answer are one `BusFault`; the caller builds the `Fault`
  at the access's address, which a piece doesn't know. `read_piece` masks the value the target answers to the piece's
  width, and `write_piece` the value it hands the target, as the loops do today (memory.rs:904, :923).
- **`Soc::read` and `::write`** keep their signatures over `Pieces`, and `Pieces::split` also splits an aligned access
  into its one piece, so the harnesses and the oracle tests that call them stay. `Pieces`' doc (memory.rs:568-572)
  says what it is then: the pieces of a split, or of a host's access, and the core's fault; what the core gives is
  `Parts`.
- **`sim::AccessForm`**, **`sim::AccessTable`**, and **`sim::Direction`** (7), in exec/block.rs beside `Layout`: the
  form of an access is its width, direction, and alignment, one type for the call site and the helpers. `Direction`,
  private today (block.rs:482), becomes `pub`. `AccessForm::new(width, direction, align)` drops a byte's alignment, so
  there are 10 forms, the array `AccessForm::ALL`. `AccessTable::new([usize; 10])` takes an address per form in that
  order, and `AccessTable::address(form)` looks one up. `Layout.access` is an `AccessTable`. The type isn't called a
  kind, since `AccessKind` is the fetch, read, or write of a fault.
- **The access word** (7) is the constant alone, unshifted; `BlockCycles::MAX` stays 2^23 - 1, since it bounds what the
  guest sees of a block's cycles.
- **`sim_test_support::test_routes!`** (1): the route check, a macro ([Tests](#tests-that-decide-done)).

## The steps
Each step is one commit in the author's worktree, measured with `split.py` on the four benchmarks before the next; the
lead squashes them into one. The saving is per access, on CoreMark / `embench-statemate` / `membench-arrays-dot` /
`membench-registers-poll-short`. Steps 2 and 3 are measured on 7fe5cb747, whose base per access is the tip's
([Speed](#speed)); the rest are **estimates**: the profile study's prototypes (fat LTO, on 9a50f5f8f), each
prototype's window delta divided by 7fe5cb747's accesses, which are the tip's. The estimates of steps 5 and 8, marked
**E**, rest on prototypes whose aligned test is the engine's: no measurement yet has the core's enum, and step 5
outlines the split that step 8's prototype did. The half-the-estimate rule ([Speed](#speed)) judges the two by their
sum, 52.5 / 45.8 / 40.5 / 54.4.

| # | Step | Saving | What it touches, and how it's kept |
|---|---|---|---|
| 1 | The tests ([Tests](#tests-that-decide-done)); `split.py` at lean-code's call site ([The split](#the-split)) | | nothing of the product |
| 2 | `Translator.out` as `Option<Box<BlockOut>>`, so no run moves the 408-byte `BlockOut` (sim-engine lib.rs:228, :341-345, :765-768) | 205 a window | In the profile, the copy made the window vary with the run directory, through glibc's `memcpy` and its alignment. Allocation: the box is made at the first run, as the `BlockOut` is today |
| 3 | Done: `lto = "fat"` is on `main` (d17d639ff; the human, 2026-12-03), so the steps start from it, and the author's base is measured with it | 50.7 / 54.7 / 58.7 / 49.4 | No code. `props` keeps `lto = false` (Cargo.toml:132-138). The windows from two run directories are equal (measured) |
| 4 | P1: `Ram` and `Flash` load and store by width through fixed arrays, without the `memcpy` of variable length (memory.rs:322-339, :381-393). The author measures the prototype's `#[inline]` hints under fat LTO, one by one, and keeps only those that save | 35.4 / 35.1 / 43.2 / 2.5 | The bus fault past the bytes and the little-endian value: the models' tests. `even-ends` stays: `Pieces::split` is unchanged |
| 5 | P2: an access the core makes one piece takes the one-piece path. `Translate::align` returns `Parts` ([Decisions](#decisions), 1). `Armv8m::align` (translate/mod.rs:626-628) and `memory_map::align` (memory_map.rs:26-33) are `#[inline]`, the aligned arm first: `Piece::new` gives `One`; the refused and the split arms are built in a `#[cold] #[inline(never)]` function of memory_map.rs, so the hot helper never builds a split. The helper matches: `One` takes `Soc::read_piece` or `::write_piece`, which route and access one piece; `Split` takes `Soc::read` or `::write`, which loop over them. Files: sim's memory.rs and exec/block.rs, sim-isa-armv8m's memory_map.rs and translate/mod.rs, sim-engine's native.rs. First, the step measures this outlined form against the prototype's engine-side test, each on step 4's tree: more than 3 host instructions per access dearer on any of the four benchmarks goes to the human | 40.2 / 43.1 / 29.9 / 37.6 (**E**) | The core decides every access, as today: the engine tests no alignment. Instants: the helper computes the instant before `align`, as today (native.rs:482-483). Faults: the helper builds `FaultKind::Bus` at the access's address from a `BusFault`, as `Soc::read` and `::write` do at `pieces.addr`. Device memory: an aligned access there is one piece today too (memory_map.rs:29). Marks and `CodeKey`: `write_piece` keeps the marks' test and `write_marked` (memory.rs:924-929, :938-954), and the key compare (native.rs:442-446) stays one function both paths use |
| 6 | P3b: a route table of 256 entries on the address's top byte ([The route table](#the-route-table)); where it doesn't name one window, the bisection decides (memory.rs:956-964) | 16.6 / 15.7 / 16.7 / 25.8 | `description-sorted` and `route-index` ([models.md](models.md#invariants-not-enforced-by-types)): `Soc::new` builds the table from its windows, in the `Soc`, no allocation; no window changes after it. The [route tests](#tests-that-decide-done) hold before and after the step |
| 7 | P4: one helper per form, 10 instances of `helper::<I, FORM>`, `FORM` an index of `AccessForm::ALL`, out of range a compile error; a byte has one alignment. `Layout.access` is the `AccessTable` of their addresses, the call site's `mov rax` the address of its form; the access word keeps the constant alone | 18.6 / 18.3 / 13.8 / 17.9 | The call site's instructions stay, so `generated` and `cold-paths-bounded` hold. The form lives in the helper, not also in the word: one source per fact |
| 8 | P7: the split path and the fault's result `#[cold]` and `#[inline(never)]` in `native.rs`, so the aligned helper saves fewer registers: `split::<FORM>(context, soc, pieces, value, at)`, five arguments, clippy's limit, and `bus_fault::<FORM>(context, address)`, which builds the `Fault`; the prototype's `unaligned` also computed the instant, after the alignment test | 12.3 / 2.7 / 10.6 / 16.8 (**E**) | Piece order and the Device stop: `split` takes the `Pieces` that `align` returned and decides nothing again, then `Soc::read` or `::write`. The instant is computed before the alignment test and passed. Faults: `SLOW_FAULT` with the fault in the context, as today. `split` takes the helper's `&mut Soc` and context, with no dereference of its own |
| 9 | P8: `Soc::write_piece` `#[inline(always)]`, its `#[expect(clippy::inline_always)]` naming the measured saving, as `reach`'s does (native.rs:427-431) | 5.3 / 14.1 / 1.8 / 2.2 | `write_marked` stays cold and out of line. P6, `#[inline]` on both piece functions, saved 0.2 or less after fat LTO; its share is in this row |
| 10 | `./x bench --write`: `bench/numbers.toml` anew | | |

No step adds `unsafe` to `sim`. Steps 5, 7, and 8 change `extern "C"` functions in `native.rs`, the engine's one module
with `unsafe` ([coding guidelines](../../architecture/coding-guidelines.md#unsafe)); the author runs the engine's tests
under valgrind's memcheck with `--smc-check=all`, as feature 4 did, and reports the run.

## The route table
Per 16 MB of the address space, by the address's top byte, a `Slot`: a newtype of `u8`, private to memory.rs, which
only its constructors make and which decodes into the enum `Region`:

| `Slot` | `Region` | The route |
|---|---|---|
| 0 to 253 | `One(index)`: the one window that meets these 16 MB | `addr >= base` and, in `u64`, `addr - base + bytes <= size` |
| 254 | `None`: no window meets them | no target |
| 255 | `Several`: several windows meet them, or the one that does has an index that doesn't fit | the bisection |

A window meets 16 MB if one of its bytes lies there; an empty window meets none. A window that holds an access holds
its first byte, so the slot of the access's address is enough. An index above 253 makes the slot `Several`: the table
never truncates one. The table is derived from the windows: `Clone` copies it, and `PartialEq`, which compares the
windows, ignores it.

## The split
`split.py` matches feature 7's call site and lines. The draft measured with a copy that changes three things, which
the feature commits in `measurement/split.py`, with a bound on the unattributed share:
- the call site's moves: `mov esi, eax`, `mov edx, word`, `mov rdi, rsp` or `lea rdi, [rsp + N]`, `mov r8, r15`,
  `mov rax`, `call rax` (exec/block.rs:886-900); the code test `cmp BYTE PTR [rsp + N], 0` (block.rs:928-938); a
  stage's word loads only at offsets below 64, since the code reads the context through rsp too;
- the Rust ranges at the new lines: `helper` native.rs:469-486, `access` :398-410, `instant` :414-423, `result`
  :451-459, `reach` :439-446, `Armv8m::align` translate/mod.rs:626-628; sim's memory.rs and memory_map.rs keep
  feature 7's lines;
- from step 7, every helper instance and the cold functions as one tree, a call's `mov rax` any of the 10 addresses.

Each step from 4 on moves lines: the author redoes the Rust ranges at every one, `memory_map.rs` and the cold split of
step 5, `read_piece` and `write_piece`, the route table of step 6, and the cold functions of step 8 among them. A run
whose unattributed share is over 5 % of the access cost, the bound of feature 7's spike
([measurement.md](measurement.md)), ends `split.py` with an error, so a stale range doesn't pass as a saving.

The same-code check holds at d83db02f0: each of the four line-table windows equals `bench/numbers.toml`'s
`generated` plus `rust` exactly.

## Speed
**The base**, measured at d83db02f0 with the adapted `split.py` (line tables, counts.py's callgrind command), host
instructions per access; "Other" is the flag stores, the stage, and the unattributed, 1.97 to 2.46 % of the access
cost:

| Benchmark | Accesses | Window | Per access | Saves | Call | Instant | Alignment | Lookup | Target | Code test | Other |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| `coremark` | 807 554 | 240.9 M | 282.8 | 24.0 | 51.2 | 8.0 | 92.4 | 39.2 | 59.1 | 2.9 | 6.0 |
| `embench-statemate` | 954 517 | 284.7 M | 294.0 | 24.0 | 52.7 | 8.0 | 96.5 | 39.6 | 57.9 | 8.3 | 6.9 |
| `membench-arrays-dot` | 215 249 | 84.5 M | 319.4 | 24.0 | 50.5 | 8.0 | 110.8 | 46.0 | 70.8 | 1.1 | 8.3 |
| `membench-registers-poll-short` | 1 060 801 | 304.6 M | 270.8 | 24.0 | 50.4 | 8.0 | 89.2 | 48.1 | 43.5 | 1.3 | 6.3 |

Against feature 7's tip, the call costs 2 more per access: lean-code's `mov r8, r15` in the call site and the budget's
store in `helper`. The rebase onto fast-tests left every part per access as it was at 7fe5cb747, and the windows
0.0005 % (`membench-registers-poll-short`) to 0.017 % (`membench-arrays-dot`) smaller, all outside the accesses. After
step 3, measured at 7fe5cb747: 232.1, 239.3, 261.2, and 221.4 per access.

**The estimate after step 9, and the target** the diff read checks with `split.py` and `bench/numbers.toml`. The
target is the estimate plus about 10 % of it, for the prototypes' error, the enum's cost (at most 3), and the rebase:

| Benchmark | Per access, estimate | Window, estimate | Per access, target | Window, target |
|---|---:|---:|---:|---:|
| `coremark` | 103.8 | 96.2 M (-60 %) | at most 114 | at most 104.4 M |
| `embench-statemate` | 110.2 | 109.3 M (-62 %) | at most 121 | at most 119.6 M |
| `membench-arrays-dot` | 145.1 | 46.9 M (-45 %) | at most 160 | at most 50.1 M |
| `membench-registers-poll-short` | 118.6 | 143.2 M (-53 %) | at most 130 | at most 155.3 M |

Every other benchmark's window falls; `generated` stays equal, since no step changes an instruction of the generated
code; no guest cycle changes. A step that saves under half its estimate goes to the lead
before the next, steps 5 and 8 by their sum ([principles](../../architecture/principles.md#measured-not-assumed)). The
milestone's 2 % stays the fast path's: its baseline is main's translator ([README](README.md#goal)), and CoreMark's 96
M is still 5.4 times its 17.7 M (main 5e903148d's `bench/numbers.toml`). `./x bench main` compares with it on the 20
benchmarks that file holds; `./x bench 865aa8648` is refused, since its file has another format.

## Tests that decide "done"
- Oracle tests: the line under the status, unedited: the ISA vectors, a test per file and encoding; the benchmark tests
  with their stored cycles and checksums, CoreMark, the 19 Embench kernels, and the membench benchmarks,
  `membench-registers` on the bench machine; 5a's code-in-RAM firmware at every slicing; and the slicing tests.
- New. No expectation comes from today's code: the instants are worked out by hand from the test's costs at 6 250 ps a
  cycle, as instants.rs does; the pieces and the faults come from the sections memory_map.rs cites [DDI0553 rB.z
  §E2.1.419 p.2088 lines 40-47] [§E2.1.302 p.2046 lines 20-24, 39-43] [§B7.6 p.228 RWCVX] [§E2.1.101 p.1960-1961].
  Each test stays under fast-tests' 100 ms of CPU, a sweep a test per combination by `sim_test_support::test_each!`.

| Test | Through | File | Step |
|---|---|---|---|
| Each form, aligned and at each misalignment, in Normal memory, in Device memory, and from Normal into Device memory, on a recording target: the pieces, the instant, the value (zero-extended and masked), and the fault at the access's address; a fault of the route and of the target; a store that changes a marked halfword, which stops the run | guest code: `LDRB` and `STRB`; `LDRH`, `STRH`, `LDR`, and `STR` for `Any`; `LDAH`, `STLH`, `LDA`, and `STL` for `Natural` | sim-engine tests/unit/forms.rs | 1 |
| The route ([below](#the-route-tests)) | `Soc::read` and `::write` | sim tests/unit/route.rs | 1 |
| `Ram` and `Flash` at each width at their first and last offsets and past them | `MemoryMapped` | sim tests/unit/models.rs, what its tests (:27-96) don't cover yet | 1 |
| A value a target answers, or a store carries, above the piece's width is masked | `Soc::read` and `::write` | sim tests/unit/pieces.rs | 1 |
| `Piece::new` at each width and offset; `read_piece` and `write_piece` at a window's ends, past them, over a target's `BusFault`, both masks, and over a mark, which changes the `CodeKey` only for a changed byte | the two methods | sim tests/unit/pieces.rs | 5 |
| `Slot`'s encoding at 253 and 254, and a `Soc`'s clone and equality | the module; `Soc` | memory.rs; sim tests/unit/route.rs | 6 |
| Each form's call site loads that form's address, the 10 addresses of the test's `Layout` distinct, and the word is the constant; a byte's two alignments are one form; `ALL` holds each form once | `BlockOut::read` and `::write` | exec/block.rs | 7 |

The tests of step 1 compile against today's interfaces and pass before any step; the others come with their step.

- The allocation tests (sim-engine tests/unit/allocations.rs, sim-model-cortex-m tests/unit/allocations.rs) pass
  unedited under `sim-test-support`'s counting allocator.
- Changed expectations of other authors' tests, drafted by the author under [Decision 2](#decisions), the expected
  values the same where only the form of the interface changes:
  - step 5: sim-isa-armv8m tests/unit/align.rs, whose `parts` (:60-68) reads what `Armv8m::align` returns, and the
    doctest before `align` (translate/mod.rs:612-625);
  - step 7: the access word's tests (block.rs:1525-1553; native.rs:562-570, :609-619; `assert_access`,
    translate/tests.rs:704-738, and the doc at :831), and the `Layout`s that set `access` (block.rs:1052,
    translate/tests.rs:140).
- Docs the steps rewrite: `Translate::align`'s contract (block.rs:180-182, step 5); `Layout.access` (:432-434), the
  access word (:487-490), and `call` (:870-873), with `BlockCycles`' bits 31:9 (:303), at step 7; native.rs's docs of
  the word and the helper; memory.rs's `Pieces`, `Soc`, and `write_marked`.

### The route tests
The expected route of an access is a linear scan of the description's public `Target::base` and `size`: the one window
that holds every byte of it, or none, which is a bus fault. The test never calls the route or the bisection: it
observes the target, the offset, and the width a recording target saw, through `Soc::read` and `::write`, for every
width, at each window's ends, each end less and plus one access, and each 16 MB boundary. route.rs has a description
made for each case, each target with functions of its own, by a `const` parameter, so that a wrong target shows:
one window in 16 MB; several; one across a 16 MB boundary, and one over many; adjacent windows, and a 16 MB boundary
between them; the top of memory, whose end is 2^32; an empty window alone and beside another; no window; and 257
windows, 253 of them in one 16 MB, and the last four alone in 16 MB each, at the indices 253 to 256, which crosses the
first index that doesn't fit and the first that a `u8` truncates.

The shared check covers every other description outside the oracle tests' files: `sim_test_support::test_routes!`, a
macro as `test_each!` is, expands at the caller to a test of one description, against the caller's own `sim`. The test
builds a description of the same windows whose targets record offset and width, and runs the same scan over it; the
windows have distinct bases, so the offset names the window. Each description gets this test of its own beside its
`description-sorted` test, which stays unedited. `sim-test-support` takes no dependency on `sim`, so the crate graph
and its layers stay; `sim`, `sim-model-bench`, and `sim-vectors` take `sim-test-support` as a dev-dependency, as
`sim-engine` does. The oracle tests hold the routes of their own descriptions.

## Risks
- The estimates are the prototypes' on 9a50f5f8f, stacked in the prototypes' order; a step's share moves with the
  order, and fat LTO's inlining can shift a count in code a step doesn't touch (`FAILED_APPROACHES.md`, "A row moved in
  code the change didn't touch"). The target holds for the sum.
- Instructions aren't cycles: P7's cold path and P4's 10 instances move code, which callgrind doesn't price; wall time
  stays `./x bench-reference`'s ([measurement-report.md](measurement-report.md#wall-time)).
- Fat LTO lengthens every release build: a clean build of the gate's benchmark class, every test binary in release,
  took 66 s against 42 s at 7fe5cb747; the two runners' 32 s against 30 s in the profile.
- P2's enum may cost more than the engine-side test: LLVM may keep a stack slot for `Split`'s `Pieces` in the hot
  helper. Step 5 measures it first, and past 3 per access [Decision 1](#decisions) sends it to the human.
- A later rebase, and every step from 4 on, moves the lines. `split.py` fails on a call site it doesn't know, but a Rust
  range that moved fails nothing by itself: its instructions become unattributed, which the 5 % bound catches only past
  it, or another part's. The author redoes the ranges at each step ([The split](#the-split)).

## Mechanisms added, each with what it replaces
- `Piece`, `Soc::read_piece` and `::write_piece`, and `Parts::One`: the loop over the pieces for an access the core
  makes one piece; `Soc::read` and `::write` keep the loop for a split one, over the same functions.
- The cold split of memory_map.rs: the same arms inline in `align`.
- The route table: the bisection on every access, which stays for a `Several` slot.
- `AccessForm`, `AccessTable`, and 10 helper instances: one helper that decodes width, direction, and alignment from
  the word.
- `test_routes!` of `sim-test-support`: nothing; no check covers a description's routes today.
- `split` and `bus_fault`, cold: the same code inline in `helper`.

## What it deletes
The `memcpy` of variable length in `load` and `Ram::write`; the access word's bits 8:0, which the helper's form
replaces, with `access_word` and `native::access`; the single helper's address, `helper_address`; `Pieces`' widths and
`largest`, which `Piece` replaces.

## Decisions
The human's, 2026-12-03:
1. **Where an access becomes one piece (step 5): the core decides.** `Translate::align` returns an enum, one piece or
   the pieces of a split (option C of the draft), and the helper matches it; the engine tests no alignment, since the
   alignment rule is the ISA's ([feature 4, Decision 1](helper.md#decisions)). The helper is generic over the ISA and
   the release build has fat LTO, so the core's test of the aligned case inlines into it. Step 5 first measures the
   enum's cost against the prototype's engine-side test; if it is more than a few instructions per access dearer, the
   engine-side test (the draft's option A, an invariant `aligned-one-piece` at `Translate::align`'s doc) goes back to
   the human, as it puts the ISA's knowledge into the engine. A crate interface change, no public API.
2. **Other authors' tests:** as in features 3 to 5, the author drafts the changed expectations, uncommitted; the lead
   commits them, and the diff read checks that no other assertion changed. Step 7 changes the access word and
   `Layout.access`, which feature 4's tests and every test `Layout` name.

## Changes by the author
Confirmed by the diff read; accepted by the lead (2026-12-03) unless it says otherwise:
- `Parts` is `#[repr(u8)]`, and memory_map.rs's cold function returns `Pieces`: without them the compiler rereads the
  tag and loses a constant width, which cost about 10 host instructions per access on
  `membench-registers-poll-short`.
- `Pieces::split` and `until` are straight-line over `Piece::widest`.
- `Soc::read_piece` is `#[inline]` (about 6 per access on `membench-arrays-dot`) and `bisect` is `#[cold]`; `reach` and
  `noting_change` are `#[inline(always)]`, with their measured reasons.
- The direction of a split access is dispatched in the one non-generic `reach_pieces`, since coverage counts one copy of
  a generic function and a match in each form's instance couldn't reach 100 %. It costs `membench-arrays-dot` 3.6 per
  access, on split accesses. The human keeps it (2026-12-03).
- An out-of-range form is a compile error, through an associated constant.
- The step 5 measurement: in the same tree the engine-side test was 0, 0, +0.6, and 0 host instructions per access from
  the enum, and against the final tree it is never cheaper. A first form of the step was 8.5 and 9.9 dearer on
  `embench-statemate` and `membench-arrays-dot`, from `write_piece` out of line and a slow `split`, not from the enum,
  and the author went on.

## Changes after the design read
The lead's, 2026-12-03, from this feature's design read; each rewrites the section it names:
- `align` is `#[inline]`, the aligned arm first, and its refused and split arms are cold in memory_map.rs, which joins
  step 5's files; the enum is `Parts`, `One` or `Split`; step 8's cold path takes the `Pieces` and decides nothing
  again. Decision 1's "a few instructions" is 3 host instructions per access on any of the four benchmarks, measured
  on the outlined form. The estimates of steps 5 and 8 are marked as the engine-side prototype's, and judged by their
  sum ([The steps](#the-steps)).
- `Piece`, sealed, is what `Parts::One` carries and the two piece methods take; the methods answer `BusFault`, the
  callers build the `Fault`, and both mask the value ([Public API](#public-api)).
- The table's encoding, its one-window test, the index that doesn't fit, `Clone`, and `PartialEq`
  ([The route table](#the-route-table)).
- The route's tests by a linear scan on recording targets, and the shared check, a macro of `sim-test-support`,
  which takes no dependency on `sim`, so the crate graph and its layers stay ([The route tests](#the-route-tests)).
- Expected values by hand and from DDI0553, and each test's way in and step
  ([Tests that decide "done"](#tests-that-decide-done)).
- `AccessForm` and `AccessTable`, with `Direction` public, and the test of each form's call site; 10 forms, as a byte
  has one alignment ([Public API](#public-api)).
- The cold path's five arguments at clippy's limit, and the instant before the alignment test ([The steps](#the-steps),
  5 and 8).
- `split.py`'s ranges redone at every step from 4 on, its 5 % bound, and the corrected risk ([The split](#the-split),
  [Risks](#risks)).
- P1's `#[inline]` hints stay only where they save under fat LTO ([The steps](#the-steps), 4).
- The test and doc edits of steps 5 and 7, complete, under Decision 2
  ([Tests that decide "done"](#tests-that-decide-done)).

## Commits not kept
The commits this note names that neither main nor memory-access holds (d17d639ff, d83db02f0, 7fe5cb747, 9a50f5f8f,
5e903148d and 865aa8648) were prototypes, spikes, baselines, or states before a rebase; they weren't kept, and the
numbers here stand.
