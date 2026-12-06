# Feature 15: models inlined into the access

Status: draft; its public API text agreed by the human (2026-12-05), with three facts for the human to decide
([Decisions](#decisions)). Milestone: [memory-access](README.md). It builds on feature 13's frameless helper
([route.md](route.md)) and feature 14's answer of a write ([code-tracking.md](code-tracking.md)). The code it cites is
memory-access's at 1e2059198 (features 1 to 14), the base of the numbers. Evidence, none of it merged:
- the inlining study on 3386e0c41, `target/scratch/inline-model.md` of worktree `agent-a1320e25a9ee5607e`, and the
  frameless study on c2b35af76, `target/scratch/frameless-bus.md` of worktree `agent-ada351210e1fc6973` (V1:
  `#[inline(always)]` on the bench model and on named target functions; with the frameless helper, 19 to 26 host
  instructions fewer per peripheral access);
- this note's prototype, branch `feature-15-proto` on 1e2059198: V1 (5dd0dd688), V1c (466f29bf3, V1 and the counter's
  write `#[cold]`), R (ddef3212b, this design), RC (b2bc74536, R and the counter's write `#[cold]`); the tables,
  listings, and scripts are in `target/scratch/f15/` of worktree `agent-a0e1b259021eaa91f`, the seven maps with feature
  14's port of the route maps' `maps.rs` (`rm/`).

Oracle tests: as [feature 13's](route.md), at 1e2059198.

## Goal
A peripheral's `read` and `write` become part of the access that reaches them, so that the helper keeps no frame on any
form of any machine. Today the bench machine's word reads (forms 6 and 7) call `BenchPeripherals::read_block` and push
three registers at their entry, on every path, RAM and flash included; its word writes already build the model in, by
the compiler's own choice. Done when:
- `MemoryMapped`'s doc has the agreed `# Speed` section, `Target`'s doc the crate-interface text, each as the human and
  the lead settle them ([Decisions](#decisions));
- the bench model's read is `#[inline(always)]` where measured, each with its `#[expect(clippy::inline_always, reason =
  "<measured>")]`, and the bench blocks' target functions are named functions;
- the [listing check](#the-listing-check) passes: no push before the route on any form of either machine;
- the [targets](#speed) hold, `generated` and the guest cycles are equal, and `./x bench --write` wrote
  `bench/numbers.toml` anew;
- the oracle tests pass with their data and assertions unedited; `./x gate` passes.

Out: the engine and the bus (no change in sim-engine or in the route); the CPU-only machine's RAM and flash, which the
compiler builds in today; the cost of a split read on a chip with an inlined model ([Risks](#risks)); the fast path.

## Public API
`MemoryMapped`'s doc (`crates/sim/src/memory.rs`) gets this section after its example, word for word (the human,
2026-12-05):

```rust
/// # Speed
/// A model's `read` and `write` run inside every load and store that reaches its target. A model that firmware
/// accesses often, such as a status register a driver polls or a FIFO, marks both `#[inline(always)]`, so that the
/// compiler builds them into the access: the width test and the answer then cost nothing, and the access keeps no
/// stack frame. The attribute is the model's choice. A model without it is called as a function: about 15 host
/// instructions more per access to it, and the reads of the chip's other targets keep a frame of 3 pushes as well.
/// Rare work, such as a reconfiguration, goes into a function of its own marked `#[cold]`, so that the inlined part
/// stays small; each access form the target answers holds a copy of it.
```

Checked on 1e2059198 (the bench machine and the seven maps):
- "the reads of the chip's other targets keep a frame of 3 pushes as well": holds. Forms 6 and 7 push three at their
  entry on every map, before the route, so a RAM or flash word read pays them too; the forms that the model's width
  test folds to a fault (0, 2, 3) push none. With the read built in, no form pushes on any map.
- "about 15 host instructions more per access to it": no longer holds. Features 13 and 14 took the frame off the
  rest of the helper, so a called model now costs about 20: `membench-registers-poll-long`, whose accesses are
  peripheral reads, 22.9 per access; `-poll-short` 19.8 ([Speed](#speed)).
- "A model without it is called as a function": no longer holds for writes. Since feature 14's answer, the word
  writes keep no frame, and the compiler builds `write_block` in without the attribute.
- "marks both" and "goes into a function of its own marked `#[cold]`": the bench model measures better with neither:
  the attribute on `write_block` costs `membench-registers-writes` 1.5 per access, and a cold counter write 2.2 per
  access, since its call returns into the helper and costs every word write one push.

The text stays as agreed until the human decides the corrected sentences ([Decisions](#decisions), 1 and 2).

## Crate interface
`Target`'s doc (memory.rs:410-411) gets the lead's text:

```rust
/// Where the model's `read` and `write` are `#[inline(always)]`, `read` and `write` here name functions marked
/// `#[inline(always)]` too, not closures: a closure can't carry the attribute, and the compiler doesn't build a large
/// model in through one.
```

Measured: the bench blocks' closures and named `#[inline(always)]` functions give the same binary (R and its closure
form: helpers 4 662 bytes, `.text` 589 709 bytes); the closure is built in with the model in it. Its last clause doesn't
hold on 1e2059198 ([Decisions](#decisions), 3). In this repository each `#[inline(always)]` carries
`#[expect(clippy::inline_always, reason = "…")]` with its measured reason (coding guidelines); that rule is the
project's, not the public text's.

## What changes
No item is added or removed; every change is an attribute, a doc, or the form of a target function.

| Today (1e2059198) | Becomes |
|---|---|
| `MemoryMapped`'s doc, its example (sim memory.rs:180-221) | the `# Speed` section after the example |
| `Target`'s doc (sim memory.rs:410-411) | the crate-interface text |
| `block!`'s closures (sim-model-bench machine.rs:96-108) | two named functions per block in the macro's block, `#[inline(always)]`, then `Target { read, write, .. }` |
| `BenchPeripherals::read_block` (peripherals.rs:135), no attribute | `#[inline(always)]` |
| `BenchCounter::read` (peripherals/counter.rs:108), no attribute | `#[inline(always)]` |
| `BenchPeripherals::write_block` (peripherals.rs:153), `BenchCounter::write` (counter.rs:121) | unchanged: no attribute, no `#[cold]` |

## How it works
```text
 load ──► read<I, C, 6> ──► tree of C ──► block's read ──► read_block ──► BenchCounter::read
                                           (named, always)   (always)       (always)
   one function, no call, no push: the window check, the width test, the tick, and the
   register's value are instructions of the helper; RAM's and flash's leaves share it
```
- **The minimum.** `read_block` alone built in leaves `BenchCounter::read` (its `%` and `/` by `RELOAD + 1`) a call,
  and the three pushes stay; `BenchCounter::read` alone leaves `read_block` a call. Both built in, forms 6 and 7 push
  none on the bench machine and on the seven maps. The other blocks' reads are small, and the compiler builds them in.
- **The writes need nothing.** `write_block` and every block's write are already in the word writes at 1e2059198, with
  no push. `#[inline(always)]` on `write_block` makes the compiler merge the two ports' writes into one path through
  a pointer, two instructions more per port write (V1).
- **The narrow forms.** Built in, the model's width test folds to a bus fault in forms 0 to 5, so their leaves of the
  five blocks are a fault and no copy of the model; only forms 6 and 7, `read_unaligned`, and `split_read` hold it.
- **Named functions.** A closure can't carry the attribute; named functions in the macro's block keep the inlining
  from depending on the compiler's heuristic, at the same code today.

## Invariants
Behavior is the same function of the same state: an attribute changes no answer, no instant, no count. Determinism:
nothing new. No invariant not enforced by types is added or removed.

## Coverage
Nothing generic is added. The ten functions that `block!` makes are each a function of their own, covered by
sim-model-bench's `each_dummy_window_refuses_and_the_blocks_answer_with_one_count` (tests/unit/main.rs:148), which
reads and writes each block at its base, as the closures were. `read_block`'s and `BenchCounter::read`'s regions don't
change.

## Tests that decide "done"
- **Oracle tests:** as listed; no data, count, or assertion changes. The bench machine's benchmark tests keep their
  checksums and cycles.
- **New:** none. Behavior is equal with and without each change, so no test fails without one; the listing check and
  `./x bench` show them.
- **Other authors' tests this feature edits:** none.

| Change | Without it | Wrong, a test fails |
|---|---|---|
| `read_block` `#[inline(always)]` | 3 pushes on forms 6 and 7, every path | none can |
| `BenchCounter::read` `#[inline(always)]` | 3 pushes on forms 6 and 7 | none can |
| named target functions | the same code today; inlining left to the heuristic | none can |

## Speed
Host instructions per access against 1e2059198: the window's change divided by the accesses (callgrind's reads and
writes, the route maps' `counts.txt`). `./x bench` runs the register benchmarks on the bench machine and the others on
the CPU-only machine; "bench runner" is the route maps' run of CoreMark, `membench-arrays-dot`, `embench-statemate`, and
`membench-code` on the bench machine's runner. Frame: pushes before the route, forms 0 2 3 6 7 / 1 4 5 8 9.

| Variant | `poll-short` | `timebase` | `status` | `items` | `writes` | `config` | `poll-long` | `registers` | sum over 55 | frame, bench |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---|
| 1e2059198 | 0 | 0 | 0 | 0 | 0 | 0 | 0 | 0 | 3 729.6 M | 0 0 0 3 3 / 0 0 0 0 0 |
| V1: both, named | -19.81 | -15.23 | -11.16 | -4.56 | +1.59 | -1.83 | -22.94 | -14.17 | -3.82 % | 0 0 0 0 0 / 0 0 0 0 0 |
| V1c: V1, cold counter write | -19.52 | -14.69 | -10.34 | -4.14 | +3.80 | -0.72 | -22.94 | -13.65 | -3.49 % | 0 0 0 0 0 / 0 0 0 1 1 |
| **R: the read, named (this note)** | **-19.81** | **-15.23** | **-11.16** | **-4.56** | **+0.13** | **-2.39** | **-22.94** | **-14.23** | **-3.92 %** | 0 0 0 0 0 / 0 0 0 0 0 |
| RC: R, cold counter write | -19.52 | -14.69 | -10.34 | -4.14 | +2.35 | -1.28 | -22.94 | -13.71 | -3.59 % | 0 0 0 0 0 / 0 0 0 1 1 |

- `generated` is equal on all 55 in every variant; no window outside the eight register benchmarks changes:
  CoreMark, `embench-statemate`, `membench-arrays-dot`, and `membench-code` run on the CPU-only machine, whose binary is
  the same (`.text` 583 357 bytes, helpers 1 246). R's sum over the 55 is 3 583.3 M.
- On the bench runner R changes CoreMark by -2.14 per access, `statemate` -0.36, `membench-code` -1.73 (the word
  reads' frame gone from RAM and flash), and `membench-arrays-dot` +2.79 ([Risks](#risks)).
- `writes` +0.13 (+0.22 % of its window, 182 k): the byte reads of SRAM (form 0, +332 800). Built in, the blocks'
  narrow leaves fold to the fault, and the compiler gives the SRAM leaf a jump to a shared return tail. The word writes
  are equal to the instruction ([Decisions](#decisions), 4).
- The seven maps, by the route maps' rule (per map, the mean over 12 benchmarks of window / best window - 1): worst
  regret 1e2059198 11.17 % (the U585 with SRAM1 to SRAM3 apart), V1 0.65 %, V1c 1.53 %, **R 0.26 %** (the full U585),
  within the group of the four.
- Code: R's helpers 4 662 bytes on the bench machine against 4 068 (+594), `.text` +656; the word reads 538 to 898
  bytes each, `split_read` 1 415 to 1 983, and `read_block`'s 507 bytes out of line gone. On the maps +118 (G0 shape)
  to +764 (U585, SRAM apart) bytes of helpers.

Targets: every window at or below 1e2059198's `bench/numbers.toml` but `membench-registers-writes` at most +0.13 per
access ([Decisions](#decisions), 4), `generated` equal; on each of the eight register benchmarks at most 0.3 per access
above R's; the CPU-only machine's binary unchanged; the listing check. The author measures the seven maps at the end
with `target/scratch/f15/maps.sh`, uncommitted: worst regret at most 0.5 % in the group of 1e2059198, R, and the tip. A
step that misses goes to the lead ([principles](../../architecture/principles.md#measured-not-assumed)).

### The listing check
From the tree's root, the commands of [route.md's listing check](route.md#the-listing-check), for `profile` and then
for `bench-machine-profile`. It passes with 0 for every `read::<…>` and every `write::<…>` of both runners: the bench
machine's word reads lose their three pushes, and nothing else gains one. The author puts the counts in the report;
the check joins no gate.

## Steps
One commit in the author's worktree; it compiles, passes `./x check`, and is measured with `./x bench` and the listing
check.
1. The attributes and the named functions, each `#[expect]` with its reason from the table above; the docs as the
   human and the lead settle them.
2. The seven maps; `bench/numbers.toml`; bench-board.md's line on the targets' functions.

## Alternatives rejected
- **Both marked (V1)**, as the agreed text says: the two ports' writes merged, `writes` +1.59 per access, worst regret
  0.65 %; and `write_block`'s attribute has no measured reason, which the coding guidelines need.
- **The counter's write `#[cold]` (V1c, RC)**: the helpers shrink (R 4 662 to 4 388 bytes), but the cold call returns
  into the helper, and each word write pushes one (stack alignment for the call) on every path: `writes` +2.35 (R
  +0.13), the other register benchmarks 0 to 1.1 per access worse than R, worst regret 1.53 % (V1c).
- **The closures kept**: the same code today; named functions keep it from resting on the inliner's heuristic.
- **`#[inline(always)]` on the target functions alone**: changes nothing (the binary at 1e2059198): the closures are
  built in already, and `read_block` stays a call.
- **`read_block` alone**: `BenchCounter::read` stays a call, and the three pushes stay.

## Risks
- LLVM's choices: whether a model without the attribute is built in, and the shared tail on SRAM's byte reads, are the
  optimizer's; a later change or toolchain can move them without a failed test. The listing check shows a frame,
  `./x bench` measures the rest.
- A split read holds the model: `split_read` grows by 568 bytes, and `membench-arrays-dot` on the bench runner is +2.8
  per access (+4.2 on the full U585, -3.3 on the U585 with SRAM apart), unseen by `./x bench`, which runs it on the
  CPU-only machine. A firmware that reads RAM unaligned on a chip with built-in models pays it.
- Code size per model: each built-in model is copied into each form it answers (two word reads, `read_unaligned`, and
  `split_read` for a word-only model; all ten forms and both split paths for a model of every width). The bench model
  adds about 600 bytes; a large real chip with tens of built-in models of 1 to 2 KB adds tens of KB to the helpers,
  measured only on the bench model. A model's author chooses the attribute per model.
- The about-20 figure is the bench model's; a larger model costs its own call, and a smaller one less.
- Hosts: measured on x86-64 Linux only.

## Mechanisms added, each with what it replaces
None: attributes and named functions in place of closures; one mechanism per concept stays.

## What it deletes
The closures of `block!`; nothing else. For the lead: route.md's and code-tracking.md's "feature 15 inlines it" are
done by this feature; bench-board.md's targets name the named functions.

## Decisions
For the human, with the recommendation:
1. **The agreed `# Speed` text's call cost and writes**: features 13 and 14 changed two facts it states (the cost and
   "called as a function"). Recommended: in place of "A model without it is called as a function: about 15 host
   instructions more per access to it, and the reads of the chip's other targets keep a frame of 3 pushes as well."
   the sentence "Without it, the compiler builds the model in or calls it, at its own choice; called, it costs about 20
   host instructions more per access to it, and the reads of the chip's other targets keep a frame of 3 pushes as
   well." Why: 19.8 to 22.9 per access measured, and the bench model's write built in without the attribute.
2. **"marks both" and "`#[cold]`" against the bench model**: the bench model marks its read only and puts nothing in a
   cold function, since both measured worse ([Alternatives](#alternatives-rejected)). Recommended: the bench model as
   measured (R); the text's last sentence becomes "Rare work, such as a reconfiguration, may go into a function of its
   own marked `#[cold]`, so that the inlined part stays small; its call costs the access forms that hold it a push, and
   each access form the target answers holds a copy of the rest." and "marks both" stays as the advice to a model
   author, who can't know the compiler's choice. Why: a measured exception in the repository's own model is kept in
   its `#[expect]` reasons; the text then states the cost the measurement found.
3. **The crate interface's last clause** (the lead's text): "the compiler doesn't build a large model in through one"
   doesn't hold today. Recommended: "…not closures: a closure can't carry the attribute, so whether the compiler builds
   the model in through one is its own choice." Why: the closures gave the same binary as the named functions.
4. **`membench-registers-writes` +0.22 % (+0.13 per access)**, from SRAM's byte reads, against "every window at or
   below". Recommended: accept. Why: it is the compiler's tail merge on a target the model doesn't touch, the sum over
   55 is -3.92 %, and every other window is at or below.
