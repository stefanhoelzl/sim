# Feature 15: models inlined into the access

Status: built, on memory-access; agreed by the human (2026-12-06, [Decisions](#decisions)), its public API text
included; its design read's findings are in ([Changes](#changes-after-the-design-read)). Milestone:
[memory-access](README.md). It builds on feature 13's frameless helper ([route.md](route.md)) and feature 14's answer
of a write ([code-tracking.md](code-tracking.md)). The code it cites is memory-access's at 1e2059198 (features 1 to
14), the base of the numbers. Evidence, none of it merged: the studies' reports and result tables are in
[spikes/data/](spikes/data/); their prototypes (the branches and commits named below), scripts, listings, and dumps
weren't kept, and the numbers here stand:
- the inlining study on 3386e0c41, [inline-model.md](spikes/data/inline-model/inline-model.md), and the
  frameless study on c2b35af76, [frameless-bus.md](spikes/data/frameless-bus/frameless-bus.md) (V1:
  `#[inline(always)]` on the bench model and on named target functions; with the frameless helper, 19 to 26 host
  instructions fewer per peripheral access);
- this note's prototypes, branch `feature-15-proto` on 1e2059198 (not kept), each against 1e2059198:
  - N (`patch-named.diff`): named target functions `#[inline(always)]` alone; the binary of 1e2059198;
  - Q (uncommitted): `read_block` `#[inline(always)]`, closures; `BenchCounter::read` stays a call, 3 pushes;
  - Q3 (uncommitted): `BenchCounter::read` `#[inline(always)]` alone; `read_block` stays a call, 3 pushes;
  - **Q2 (ac657fa98), this design**: `read_block` and `BenchCounter::read` `#[inline(always)]`, closures kept;
  - R (ddef3212b): Q2 with named target functions, the same binary as Q2;
  - V1 (5dd0dd688): R and `write_block` `#[inline(always)]`; V1c (466f29bf3): V1 and `BenchCounter::write`
    `#[cold]`; RC (b2bc74536): R and `BenchCounter::write` `#[cold]`;
  - S1 (c9d5b27b5) and S2 (7d74bb2a5): Q2 with `split_read`'s transfers through an out-of-line `read_one`, or with its
    bus behind `core::hint::black_box` ([Decisions](#decisions), 3);
- the tables of the seven maps, `tables-maps.md` and `tables-split.md` in [spikes/data/f15/](spikes/data/f15/)
  (below, `F15`); its `./x bench` outputs, the frames and sizes, form 0's listings `r0-base.s` and `r0-r.s`, and the
  script `maps.sh`, which ran feature 14's port of the route maps' scripts on any tree, weren't kept.

Oracle tests: as [feature 13's](route.md), at 1e2059198.

## Goal
A peripheral's `read` becomes part of the access that reaches it, so that the helper keeps no frame on any form of any
machine. Today the bench machine's word reads (forms 6 and 7) call `BenchPeripherals::read_block` and push three
registers at their entry, on every path, RAM and flash included; its word writes already build the model in, by the
compiler's own choice. Done when:
- `MemoryMapped`'s doc has the agreed `# Speed` section, as the human settles it ([Decisions](#decisions), 1 and 2);
- `read_block` and `BenchCounter::read` are `#[inline(always)]`, each with its `#[expect(clippy::inline_always,
  reason = "<measured>")]`; the bench blocks' targets stay closures;
- the [listing check](#the-listing-check) passes, and the CPU-only machine's runner is byte for byte 1e2059198's;
- the [targets](#speed) hold, `generated` and the guest cycles are equal, and `./x bench --write` wrote
  `bench/numbers.toml` anew;
- the oracle tests pass with their data and assertions unedited; `./x gate` passes.

Out: the engine, the bus, and the route; the CPU-only machine's RAM and flash, which the compiler builds in today; the
cost of a split read on a chip with a built-in model ([Decisions](#decisions), 3); the fast path.

## Public API
`MemoryMapped`'s doc (`crates/sim/src/memory.rs`) gets this section after its example, word for word (the human,
2026-12-05; its call cost and `#[cold]` sentences corrected by the human, 2026-12-06, Decisions 1 and 2):

```rust
/// # Speed
/// A model's `read` and `write` run inside every load and store that reaches its target. A model that firmware
/// accesses often, such as a status register a driver polls or a FIFO, marks both `#[inline(always)]`, so that the
/// compiler builds them into the access: the width test and the answer then cost nothing, and the access keeps no
/// stack frame. The attribute is the model's choice. Without it, the compiler builds the model in or calls it, at its
/// own choice; called, it costs about 20 host instructions more per access to it, and the reads of the chip's other
/// targets keep a frame of 3 pushes as well. Rare work, such as a reconfiguration, may go into a function of its own
/// marked `#[cold]`, so that the inlined part stays small; its call costs the access forms that hold it a push, and
/// each access form the target answers holds a copy of the rest.
```

Checked on 1e2059198 (the bench machine and the seven maps):
- "the reads of the chip's other targets keep a frame of 3 pushes as well": holds. Forms 6 and 7 push three at their
  entry on every map, before the route, so a RAM or flash word read pays them too; the forms that the model's width
  test turns into a fault (0, 2, 3) push none. With the read built in, no form pushes on any map.
- "about 15 host instructions more per access to it": no longer holds. Features 13 and 14 took the frame off the
  rest of the helper, so a called model now costs about 20: `membench-registers-poll-long`, whose accesses are
  peripheral reads, 22.9 per access; `-poll-short` 19.8 ([Speed](#speed)).
- "A model without it is called as a function": no longer holds for writes. Since feature 14's answer, the word
  writes keep no frame, and the compiler builds `write_block` in without the attribute.
- "marks both" and "goes into a function of its own marked `#[cold]`": the bench model measures better with neither:
  the attribute on `write_block` costs `membench-registers-writes` 1.5 per access, and a cold counter write 2.2 per
  access, since its call returns into the helper and costs every word write one push.

The text above has the human's corrections of Decisions 1 and 2 (2026-12-06).

## Crate interface
None. `Target`'s doc keeps its text: the bench blocks' closures and named `#[inline(always)]` functions give the same
binary (Q2 and R: helpers 4 662 bytes, `.text` 589 709 bytes), so the planned sentence on named functions goes (the
lead, after the design read). In this repository each `#[inline(always)]` carries `#[expect(clippy::inline_always,
reason = "…")]` with its measured reason (coding guidelines).

## What changes
No item is added or removed; two attributes and a doc.

| Today (1e2059198) | Becomes |
|---|---|
| `MemoryMapped`'s doc, its example (sim memory.rs:180-221) | the `# Speed` section after the example |
| `BenchPeripherals::read_block` (sim-model-bench peripherals.rs:135), no attribute | `#[inline(always)]` |
| `BenchCounter::read` (sim-model-bench peripherals/counter.rs:108), no attribute | `#[inline(always)]` |
| `block!`'s closures (machine.rs:96-108), `write_block` (peripherals.rs:153), `BenchCounter::write` (counter.rs:121) | unchanged: no attribute, no `#[cold]` |

## How it works
```text
 load ──► read<I, C, 6> ──► tree of C ──► block's closure ──► read_block ──► BenchCounter::read
                                                              (always)       (always)
   one function, no call, no push: the window check, the width test, the tick, and the
   register's value are instructions of the helper; RAM's and flash's leaves share it
```
- **The minimum.** `read_block` alone built in leaves `BenchCounter::read` (its `%` and `/` by `RELOAD + 1`) a call,
  and the three pushes stay (Q); `BenchCounter::read` alone leaves `read_block` a call (Q3). Both built in, forms 6
  and 7 push none on the bench machine and on the seven maps. The other blocks' reads are small, and the compiler
  builds them in; the closure that calls `read_block` is built in with it.
- **The writes need nothing.** `write_block` and every block's write are already in the word writes at 1e2059198, with
  no push. `#[inline(always)]` on `write_block` makes the compiler merge the two ports' writes into one path through
  a pointer, two instructions more per port write (V1).
- **The narrow forms.** Built in, the model's width test makes forms 0 to 5 of the five blocks a fault, so they hold
  no copy of the model; forms 6 and 7, `read_unaligned`, and `split_read` hold it.

## Invariants
Behavior is the same function of the same state: an attribute changes no answer, no instant, no count. Determinism:
nothing new. No invariant not enforced by types is added or removed.

## Coverage
Nothing generic and no function is added; `read_block`'s and `BenchCounter::read`'s regions don't change, and
sim-model-bench's tests reach them as before.

## Tests that decide "done"
- **Oracle tests:** as listed; no data, count, or assertion changes. The bench machine's benchmark tests keep their
  checksums and cycles.
- **New:** none. Behavior is equal with and without each change, so no test fails without one; the listing check,
  the `cmp` of the CPU-only runner, and `./x bench` show them.
- **Other authors' tests this feature edits:** none.

| Change | Without it | Wrong, a test fails |
|---|---|---|
| `read_block` `#[inline(always)]` | 3 pushes on forms 6 and 7, every path | none can |
| `BenchCounter::read` `#[inline(always)]` | 3 pushes on forms 6 and 7 | none can |

## Speed
Host instructions per access against 1e2059198: the window's change divided by the accesses (callgrind's reads and
writes, the route maps' `counts.txt`). `./x bench` runs the register benchmarks on the bench machine and the others on
the CPU-only machine; "bench runner" is the route maps' run of CoreMark, `membench-arrays-dot`, `embench-statemate`, and
`membench-code` on the bench machine's runner. Frame: pushes before the route, forms 0 2 3 6 7 / 1 4 5 8 9.

| Variant | `poll-short` | `timebase` | `status` | `items` | `writes` | `config` | `poll-long` | `registers` | sum over 55 | frame, bench |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---|
| 1e2059198 | 0 | 0 | 0 | 0 | 0 | 0 | 0 | 0 | 3 729.6 M | 0 0 0 3 3 / 0 0 0 0 0 |
| V1: both | -19.81 | -15.23 | -11.16 | -4.56 | +1.59 | -1.83 | -22.94 | -14.17 | -3.82 % | 0 0 0 0 0 / 0 0 0 0 0 |
| V1c: V1, cold counter write | -19.52 | -14.69 | -10.34 | -4.14 | +3.80 | -0.72 | -22.94 | -13.65 | -3.49 % | 0 0 0 0 0 / 0 0 0 1 1 |
| **Q2 = R: the read (this note)** | **-19.81** | **-15.23** | **-11.16** | **-4.56** | **+0.13** | **-2.39** | **-22.94** | **-14.23** | **-3.92 %** | 0 0 0 0 0 / 0 0 0 0 0 |
| RC: R, cold counter write | -19.52 | -14.69 | -10.34 | -4.14 | +2.35 | -1.28 | -22.94 | -13.71 | -3.59 % | 0 0 0 0 0 / 0 0 0 1 1 |

- `generated` is equal on all 55 in every variant; no window outside the eight register benchmarks changes: the
  CPU-only machine's runner `profile` is byte for byte 1e2059198's under Q2 (`cmp`). Q2's sum over the 55 is
  3 583.3 M.
- On the bench runner Q2 changes CoreMark by -2.14 per access, `statemate` -0.36, `membench-code` -1.73 (the word
  reads' frame gone from RAM and flash), and `membench-arrays-dot` +2.79 ([Decisions](#decisions), 3).
- The seven maps, by the route maps' rule (per map, the mean over 12 benchmarks of window / best window - 1): worst
  regret 1e2059198 11.17 % (the U585 with SRAM1 to SRAM3 apart), V1 0.65 %, V1c 1.53 %, **Q2 0.26 %** (the full
  U585), within the group of the four (`tables-maps.md`).
- Code: Q2's helpers 4 662 bytes on the bench machine against 4 068 (+594), `.text` +656; each word read 538 to 898
  bytes, `split_read` 1 415 to 1 983, and `read_block`'s 507 bytes out of line gone. On the maps +118 (G0 shape) to
  +764 (U585, SRAM apart) bytes of helpers.

### `membench-registers-writes`
+0.13 per access, +0.22 % of its window (+182 k): the byte reads of SRAM, form 0, +332 800, one instruction each. At
1e2059198 form 0 calls no model either; it compares the address against the blocks' windows and then faults
(`r0-base.s`, 202 bytes, lines 22 to 29). With `read_block` built in, the compiler sees the blocks fault for a byte,
merges their compares into the fault (154 bytes), and gives the SRAM leaf a `jmp` to a return tail it shares with the
fault test (`r0-r.s`: `xor eax; jmp` then `cmp $0x1,%eax; je; mov; ret`, against `xor eax; cmp; jne` then `mov; ret`
at the base). Fixes tried: every variant that builds `read_block` in (Q, Q2, R, V1, V1c, RC, S1, S2) has the same
154 bytes; the ones that don't (N, Q3) keep the base's 202 bytes and its frame. No model-side change keeps form 0
apart from the blocks' fold, and the tail is the compiler's. The word writes are equal to the instruction.

Targets: every window at or below 1e2059198's `bench/numbers.toml` but `membench-registers-writes` at most +0.13 per
access ([Decisions](#decisions), 4), `generated` equal; on each of the eight register benchmarks at most 0.3 per access
above Q2's; the CPU-only runner byte for byte 1e2059198's; the listing check. The author measures the seven maps at the
end from the root of the author's tree, uncommitted (these scripts weren't kept): `F15/maps.sh tip` (it applies the maps' hooks,
`F15/maps-src/machine-maps.patch`, on top of the tree's own `machine.rs`, and restores it), then
`uv run --no-project python -I F15/tables.py F15/rm base q2 tip`: worst regret at most 0.5 % in that group. A step
that misses goes to the lead ([principles](../../architecture/principles.md#measured-not-assumed)).

### The listing check
Behavior is equal with and without each change, so no test fails without one. From the tree's root:

```text
./x cargo build --release -p sim-model-bench --example profile --example bench-machine-profile
for ex in profile bench-machine-profile; do
  objdump -d -C --no-show-raw-insn target/native/release/examples/$ex > target/$ex.s
  awk '/^[0-9a-f]+ <sim_engine::native::(read|write)::</ {
         match($0, /native::[a-z]+::/); k = substr($0, RSTART + 8, RLENGTH - 10)
         match($0, /[0-9]>>:$/); name = k "-" substr($0, RSTART, 1); route = 0; n = 0; next}
       name && /^$/ {print name, n; name = ""; next}
       name && /shr +\$0x18|cmp +\$0x[0-9a-f]*,%esi|lea +-?0x[0-9a-f]*\(%rsi\)/ {route = 1}
       name && !route && /push|sub +\$0x[0-9a-f]+,%rsp/ {n++}' target/$ex.s | sort
done
```

It prints each helper `read-F` and `write-F` with its pushes and stack subtractions before the first instruction of the
route. It passes with 0 for all ten forms of `profile` and all ten of `bench-machine-profile`. The cold functions
`read_unaligned`, `write_cold`, `split_read`, and `split_write` keep their frames, which this feature doesn't judge.
The CPU-only runner: copy `target/native/release/examples/profile` built at 1e2059198 aside, build the tip, and `cmp`
the two; they are equal. The author puts the counts and the `cmp` in the report; neither joins the gate.

## Steps
One commit in the author's worktree; it compiles, passes `./x check`, and is measured with `./x bench`, the listing
check, and the `cmp`.
1. The two attributes, each `#[expect]` with its reason from the table above; the doc as the human settles it.
2. The seven maps; `bench/numbers.toml`.

## Alternatives rejected
- **Both marked (V1)**, as the agreed text says: the two ports' writes merged, `writes` +1.59 per access, worst regret
  0.65 %; and `write_block`'s attribute has no measured reason, which the coding guidelines need.
- **The counter's write `#[cold]` (V1c, RC)**: the helpers shrink (R 4 662 to 4 388 bytes), but the cold call returns
  into the helper, and each word write pushes one (stack alignment for the call) on every path: `writes` +2.35 (R
  +0.13), the other register benchmarks 0 to 1.1 per access worse than R, worst regret 1.53 % (V1c).
- **Named target functions (R)**: the same binary as the closures (Q2); an attribute with no measured reason.
- **`#[inline(always)]` on the target functions alone (N)**: the binary of 1e2059198.
- **`read_block` alone (Q), `BenchCounter::read` alone (Q3)**: the other stays a call, and the three pushes stay.
- **The split path kept free of the model (S1, S2)**: see [Decisions](#decisions), 3.

## Risks
- LLVM's choices: whether a model without the attribute is built in, and the shared tail on SRAM's byte reads, are the
  optimizer's; a later change or toolchain can move them without a failed test. The listing check shows a frame,
  `./x bench` measures the rest.
- A split read holds the model ([Decisions](#decisions), 3).
- Code size per model, an estimate: on the bench machine the built-in read adds 360 bytes to each word read form and
  568 to `split_read`, about 1.3 KB for a model whose read was 507 bytes out of line, three copies of it. A word-only
  model of about 1.5 KB built in costs about 3 × 1.5 KB = 4.5 KB; a model of every width, all five read forms and
  `split_read`, 6 × 1.5 KB = 9 KB, and its writes as many again where the compiler builds them in. A chip of 30 such
  models adds 135 KB (word-only reads) to 540 KB (every width, both directions) of helpers, against a 32 KB L1
  instruction cache (this host's): the hot helpers then evict each other, which callgrind's counts don't show. It is
  measured only on the bench model; the first features that build U585 peripheral models measure it with their
  models built in, in instructions and in `./x bench-reference`'s wall time. A model's author chooses the attribute
  per model.
- The about-20 figure is the bench model's; a larger model costs its own call, and a smaller one less.
- Hosts: measured on x86-64 Linux only.

## Mechanisms added, each with what it replaces
None: two attributes; one mechanism per concept stays.

## What it deletes
Nothing. For the lead: route.md's and code-tracking.md's "feature 15 inlines it" are done by this feature.

## Decisions
The human's, 2026-12-06, each as recommended:
1. **The agreed `# Speed` text's call cost and writes**: features 13 and 14 changed two facts it states (the cost and
   "called as a function"). Recommended: in place of "A model without it is called as a function: about 15 host
   instructions more per access to it, and the reads of the chip's other targets keep a frame of 3 pushes as well."
   the sentence "Without it, the compiler builds the model in or calls it, at its own choice; called, it costs about 20
   host instructions more per access to it, and the reads of the chip's other targets keep a frame of 3 pushes as
   well." Why: 19.8 to 22.9 per access measured, and the bench model's write built in without the attribute.
2. **"marks both" and "`#[cold]`" against the bench model**: the bench model marks its read only and puts nothing in a
   cold function, since both measured worse ([Alternatives](#alternatives-rejected)). Recommended: the bench model as
   measured (Q2); the text's last sentence becomes "Rare work, such as a reconfiguration, may go into a function of its
   own marked `#[cold]`, so that the inlined part stays small; its call costs the access forms that hold it a push, and
   each access form the target answers holds a copy of the rest." and "marks both" stays as the advice to a model
   author, who can't know the compiler's choice. Why: a measured exception in the repository's own model is kept in
   its `#[expect]` reasons; the text then states the cost the measurement found.
3. **`membench-arrays-dot` on the bench runner, +2.79 per access** (+2.08 % of its window; +4.19 on the full U585,
   -3.27 on the U585 with SRAM apart), unseen by `./x bench`, which runs it on the CPU-only machine. The 33 903 split
   reads go through `split_read`, which with the model built in loads the bench peripherals' state ahead of its loop
   of transfers and spills it: 152 to 196 instructions per call (+1.47 M), its frame unchanged (six pushes and
   `sub rsp`); the word reads gain -0.76 M. Fixes tried, both in sim-engine:
   - S1, each transfer through an out-of-line `read_one`: the bench runner's `arrays-dot` -1.6 to -2.8 per access on
     every map, but the CPU-only machine's +5.27 per access (+4.68 % of its window, `membench-arrays-hash` +1.07 %);
   - S2, the bus behind `black_box` in the loop: the bench runner -1.7 to -3.4, worst regret 0.07 % against Q2's
     0.43 % in that group (`tables-split.md`), but the CPU-only machine's `arrays-dot` +0.90 per access (+0.80 %),
     `membench-arrays-hash` +0.19 %, and the split paths' code in the engine for a chip-specific effect.

   Recommended: accept it with Q2, no engine change. Why: both fixes move the cost onto the CPU-only machine, whose
   windows are the gate's; unaligned RAM reads on a chip with built-in models are a measured but narrow case; and the
   split path's shape is the fast path's to decide (the milestone's feature 16).
4. **`membench-registers-writes` +0.22 % (+0.13 per access)**, from SRAM's byte reads
   ([Speed](#membench-registers-writes)), against "every window at or below". Recommended: accept. Why: the compiler's
   tail merge on a target the model doesn't touch, no model-side fix, the sum over 55 is -3.92 %, and every other
   window is at or below.

The lead's, after the design read (2026-12-06):
5. **The closures stay**: no named target functions and no `Target` doc text on them. Why: Q2 and R are the same
   binary, and N is 1e2059198's; the attribute on them would have no measured reason.

## Changes after the design read
The design read's findings (2026-12-06), each rewriting the section it names:
1. The closures stay; the crate interface text goes; the former Decision 3 is the lead's, 5 ([Crate
   interface](#crate-interface), [What changes](#what-changes), [Decisions](#decisions)).
2. `arrays-dot` on the bench runner: `split_read`'s cost per call and frame against the base, two fixes measured (S1,
   S2), and a Decision for the human ([Decisions](#decisions), 3).
3. `writes`: the cause corrected from the listings (form 0 called no model at the base; the blocks' compares fold, the
   SRAM leaf jumps to a shared tail), the fixes tried ([Speed](#membench-registers-writes)).
4. The code-size risk is an estimate with its arithmetic, the instruction cache, and the features that measure it
   ([Risks](#risks)).
5. `maps.sh` is reached by absolute path and applies the maps' hooks on top of the tree's own `machine.rs`
   ([Speed](#speed)).
6. The listing check's commands and its pass criterion are this note's; the cold functions' frames are out of it
   ([The listing check](#the-listing-check)).
7. The CPU-only runner's check is a `cmp` ([The listing check](#the-listing-check)).
8. bench-board.md has no line on the targets' functions: the step and the lead's line go.
9. The variants N, Q, Q2, and Q3 are in the evidence.

## Commits not kept
The commits this note names that neither main nor memory-access holds (1e2059198, 3386e0c41, c2b35af76, ac657fa98,
ddef3212b, 5dd0dd688, 466f29bf3, b2bc74536, c9d5b27b5 and 7d74bb2a5) were prototypes, spikes, baselines, or states
before a rebase; they weren't kept, and the numbers here stand.
