# Feature 8: a cheaper slow path

Status: agreed by the human (2026-12-03), its two decisions taken; on memory-access rebased onto main 5e903148d, with
features 1 to 4 of fast-tests; it waits for its design read.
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
- the [target](#speed) holds on the four benchmarks, every window of `bench/numbers.toml` falls, and `generated` and
  `estimate` stay equal;
- the oracle tests pass with their data and assertions unedited, and the benchmark tests with their stored cycles;
- `measurement/split.py` splits the access at the new call site and helpers ([The split](#the-split));
- `./x gate` passes.

## Public API
None. Crate interfaces ([process](../../process/README.md#public-api)): `Soc::read_piece` and `Soc::write_piece` and
the contract of `Translate::align` (step 5, [Question 1](#decisions)); `Layout.access` as one address per access kind
and the access word without its kind's bits (step 7).

## The steps
Each step is one commit in the author's worktree, measured with `split.py` on the four benchmarks before the next; the
lead squashes them into one. The saving is per access, on CoreMark / `embench-statemate` / `membench-arrays-dot` /
`membench-registers-poll-short`. Steps 2 and 3 are measured on 7fe5cb747, whose base per access is the tip's
([Speed](#speed)); the rest are **estimates**: the profile study's prototypes (fat LTO, on 9a50f5f8f), each
prototype's window delta divided by 7fe5cb747's accesses, which are the tip's.

| # | Step | Saving | What it touches, and how it's kept |
|---|---|---|---|
| 1 | The tests ([Tests](#tests-that-decide-done)); `split.py` at lean-code's call site ([The split](#the-split)) | | nothing of the product |
| 2 | `Translator.out` as `Option<Box<BlockOut>>`, so no run moves the 408-byte `BlockOut` (sim-engine lib.rs:228, :341-345, :765-768) | 205 a window | In the profile, the copy made the window vary with the run directory, through glibc's `memcpy` and its alignment. Allocation: the box is made at the first run, as the `BlockOut` is today |
| 3 | `lto = "fat"` in a `[profile.release]` of Cargo.toml, which has none today | 50.7 / 54.7 / 58.7 / 49.4 | No code. `props` keeps `lto = false` (Cargo.toml:132-138). The windows from two run directories are equal (measured) |
| 4 | P1: `Ram` and `Flash` load and store by width through fixed arrays, without the `memcpy` of variable length (memory.rs:322-339, :381-393) | 35.4 / 35.1 / 43.2 / 2.5 | The bus fault past the bytes and the little-endian value: the models' tests. `even-ends` stays: `Pieces::split` is unchanged |
| 5 | P2: an access the core makes one piece takes the one-piece path. `Translate::align` returns an enum, one piece or the pieces of a split ([Decisions](#decisions), 1); the helper matches it and calls `Soc::read_piece` or `::write_piece`, which route and access one piece; `Soc::read` and `::write` loop over them. The step first measures the enum's cost against the prototype's engine-side test | 40.2 / 43.1 / 29.9 / 37.6 (the prototype's; the enum's is measured) | The core decides every access, as today: the engine tests no alignment. Instants: the helper computes the instant before either path. Faults: a route miss or a `BusFault` is `FaultKind::Bus` at the access's address, as today. Device memory: an aligned access there is one piece today too (memory_map.rs:29). Marks and `CodeKey`: `write_piece` keeps the marks' test and `write_marked` (memory.rs:924-929, :938-954), and the helper the key compare (native.rs:442-446) |
| 6 | P3b: a route table of 256 entries on the address's top byte, naming the one window that meets those 16 MB, none, or several; for several, the bisection decides (memory.rs:956-964) | 16.6 / 15.7 / 16.7 / 25.8 | `description-sorted` and `route-index` ([models.md](models.md#invariants-not-enforced-by-types)): `Soc::new` builds the table from its windows, a `[u8; 256]` in the `Soc`, no allocation; no window changes after it. A test compares the table's route with the bisection's at every window's ends and every 16 MB boundary of each description |
| 7 | P4: one helper per width, direction, and alignment, 12 instances of `helper::<I, W, WRITE, NATURAL>`; `Layout.access` the table of their addresses, the call site's `mov rax` picking by kind; the access word keeps the constant alone | 18.6 / 18.3 / 13.8 / 17.9 | The call site's instructions stay, so `generated` and `cold-paths-bounded` hold. The kind lives in the helper, not also in the word: one source per fact |
| 8 | P7: the unaligned path and the fault's result `#[cold]` and `#[inline(never)]` in `native.rs`, so the aligned helper saves fewer registers | 12.3 / 2.7 / 10.6 / 16.8 | Piece order and the Device stop: the cold path is today's, `I::align`, then `Soc::read` or `::write`. Faults: `SLOW_FAULT` with the fault in the context, as today. The cold path takes the helper's `&mut Soc` and context, with no dereference of its own |
| 9 | P8: `Soc::write_piece` `#[inline(always)]`, its `#[expect(clippy::inline_always)]` naming the measured saving, as `reach`'s does (native.rs:427-431) | 5.3 / 14.1 / 1.8 / 2.2 | `write_marked` stays cold and out of line. P6, `#[inline]` on both piece functions, saved 0.2 or less after fat LTO; its share is in this row |
| 10 | `./x bench --write`: `bench/numbers.toml` anew | | |

No step adds `unsafe` to `sim`. Steps 5, 7, and 8 change `extern "C"` functions in `native.rs`, the engine's one module
with `unsafe` ([coding guidelines](../../architecture/coding-guidelines.md#unsafe)); the author runs the engine's tests
under valgrind's memcheck with `--smc-check=all`, as feature 4 did, and reports the run.

## The split
`split.py` matches feature 7's call site and lines. The draft measured with a copy that changes three things, which
the feature commits in `measurement/split.py`:
- the call site's moves: `mov esi, eax`, `mov edx, word`, `mov rdi, rsp` or `lea rdi, [rsp + N]`, `mov r8, r15`,
  `mov rax`, `call rax` (exec/block.rs:886-900); the code test `cmp BYTE PTR [rsp + N], 0` (block.rs:928-938); a
  stage's word loads only at offsets below 64, since the code reads the context through rsp too;
- the Rust ranges at the new lines: `helper` native.rs:469-486, `access` :398-410, `instant` :414-423, `result`
  :451-459, `reach` :439-446, `Armv8m::align` translate/mod.rs:626-628; sim's memory.rs and memory_map.rs keep
  feature 7's lines;
- from step 7, every helper instance and the cold functions as one tree, a call's `mov rax` any of the 12 addresses,
  and the ranges of `read_piece`, `write_piece`, and the route table.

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
target is the estimate plus about 10 % of it, for the prototypes' error and the rebase:

| Benchmark | Per access, estimate | Window, estimate | Per access, target | Window, target |
|---|---:|---:|---:|---:|
| `coremark` | 103.8 | 96.2 M (-60 %) | at most 114 | at most 104.4 M |
| `embench-statemate` | 110.2 | 109.3 M (-62 %) | at most 121 | at most 119.6 M |
| `membench-arrays-dot` | 145.1 | 46.9 M (-45 %) | at most 160 | at most 50.1 M |
| `membench-registers-poll-short` | 118.6 | 143.2 M (-53 %) | at most 130 | at most 155.3 M |

Every other benchmark's window falls; `generated`, `forwardings`, and `estimate` stay equal, since no step changes an
instruction of the generated code; no guest cycle changes. A step that saves under half its estimate goes to the lead
before the next ([principles](../../architecture/principles.md#measured-not-assumed)). The milestone's 2 % stays the
fast path's: its baseline is main's translator ([README](README.md#goal)), and CoreMark's 96 M is still 5.4 times its
17.7 M (main 5e903148d's `bench/numbers.toml`). `./x bench main` compares with it on the 20 benchmarks that file holds;
`./x bench 865aa8648` is refused, since its file lacks the hash of `counts.py`.

## Tests that decide "done"
- Oracle tests: the line under the status, unedited: the ISA vectors, a test per file and encoding; the benchmark tests
  with their stored cycles and checksums, CoreMark, the 19 Embench kernels, and the membench benchmarks,
  `membench-registers` on the bench machine; 5a's code-in-RAM firmware at every slicing; and the slicing tests.
- New, the author's first commit: each kind's helper on a recording target, aligned and at each misalignment under
  both alignments, its instant, value, and fault equal to today's `helper` for the same access; `read_piece` and
  `write_piece` at a window's ends, past them, and over a mark, where a change sets the context's `changed`; the route
  table against the bisection on every description; `Ram` and `Flash` at each width at their first and last offsets
  and past them. Each test stays under fast-tests' 100 ms of CPU, a sweep a test per combination by
  `sim_test_support::test_each!`.
- The allocation tests (sim-engine tests/unit/allocations.rs, sim-model-cortex-m tests/unit/allocations.rs) pass
  unedited under `sim-test-support`'s counting allocator.
- Changed expectations of other authors' tests, drafted by the author ([Question 2](#decisions)): the access word's
  tests (block.rs:1525-1553, native.rs:562-570, :609-619; `assert_access`, translate/tests.rs:704-738), the `Layout`s
  that set `access` (block.rs:1052, translate/tests.rs:140), and the code-shape tests that look for the helper's
  address.

## Risks
- The estimates are the prototypes' on 9a50f5f8f, stacked in the prototypes' order; a step's share moves with the
  order, and fat LTO's inlining can shift a count in code a step doesn't touch (`FAILED_APPROACHES.md`, "A row moved in
  code the change didn't touch"). The target holds for the sum.
- Instructions aren't cycles: P7's cold path and P4's 12 instances move code, which callgrind doesn't price; wall time
  stays `./x bench-reference`'s ([measurement-report.md](measurement-report.md#wall-time)).
- Fat LTO lengthens every release build: a clean build of the gate's benchmark class, every test binary in release,
  took 66 s against 42 s at 7fe5cb747; the two runners' 32 s against 30 s in the profile.
- P2's rule that an aligned access is one piece moves into the engine for every ISA ([Question 1](#decisions)).
- A later rebase may move the lines and the call site again; the author rereads them, and `split.py` fails loudly on a
  call site it doesn't know.

## Mechanisms added, each with what it replaces
- `Soc::read_piece` and `::write_piece`, and `Translate::align`'s one-piece variant: the loop over the pieces for an
  access the core makes one piece; `Soc::read` and `::write` keep the loop for a split one, over the same functions.
- The route table: the bisection on every access, which stays for 16 MB that several windows share.
- 12 helper instances and `Layout.access`'s table: one helper that decodes width, direction, and alignment from the
  word.
- The cold unaligned path and fault: the same code inline in `helper`.

## What it deletes
The `memcpy` of variable length in `load` and `Ram::write`; the access word's bits 8:0, which the helper's kind
replaces; the single helper's address, `helper_address`.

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
