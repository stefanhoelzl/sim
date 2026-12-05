# Feature 13: the bus's route and the frameless helper

Status: draft, for the design read; its route and its benchmark description are the human's (2026-12-05,
[Decisions](#decisions)). Milestone: [memory-access](README.md). It reshapes feature 12's bus ([bus.md](bus.md)) and
takes the backlog's `A-frameless-helper` ([ideas](../../backlog/ideas.md)). The code it cites is c2b35af76's, which is
memory-access's code at ca13adc23, the base of the numbers. Evidence, none of it merged:
- the earlier draft of this feature, `frameless-helper.md` on branch `feature-13-draft` (eebbb13ec), and its prototype
  `feature-13-proto` (e47ec2bb5); superseded by this note: its `Several`, the invariant `several-of-the-description`,
  the write's 16 MB flag on the hot path, and its Decisions 2 to 4;
- the route study, `target/scratch/route-study.md` of worktree `agent-a31d0b5f803c1a5a5`: the realistic bench machine
  (`route-study-map`, 00b962f98) and the schemes A, B, and C (`route-study-c`, 893db7b55);
- the route maps, `target/scratch/route-maps.md` of worktree `agent-a1cb41f5cab1a3b21`: A+P+K, C, C-x, and C+M on
  seven chip shapes (`route-maps-c`, ea8db5ee0, with the maps in `crates/sim-model-bench/src/maps.rs`);
- this note's prototype, `proto-f13-covers` (80b73aebc): `route-maps-c` with the write's hot test `Code::covers` in
  place of the flag alone (native.rs:629), measured on the seven maps; its tables are in `target/scratch/n1314/` of
  worktree `agent-a897bb82fa97421c6`.

Oracle tests: c2b35af76 `tests/vectors/thumb/` `crates/sim-isa-armv8m/tests/isa/main.rs`
`crates/sim-model-cortex-m/tests/benchmarks/` `crates/sim-model-bench/tests/benchmarks/`
`bench/firmware/coremark-port/expected.txt` `bench/firmware/membench/expected.txt` `bench/firmware/code-in-ram/`
`crates/sim-model-cortex-m/tests/unit/end_to_end.rs` `crates/sim-engine/tests/props/`

## Goal
Three steps, each measured on the one before. First the bench machine becomes the benchmark description the human
adopted: the five bench blocks as five targets among U585-like peripheral windows, so that `membench-registers`
measures a route through a crowded 16 MB, as a real chip's is; its numbers are the new baseline. Then the route is one
comparison tree over all windows, built at compile time from `C::TARGETS`, for `read`, `write`, and `peek` alike; the
slot table and every 16 MB structure of the bus go. Last, the helper keeps no frame: each rare case leaves it by a tail
call. Done when:
- the bench machine has 53 targets ([The bench machine](#the-bench-machine)); its firmware, checksums, and guest cycles
  are unchanged, and step 1 wrote `bench/numbers.toml`, the baseline of the targets below;
- `Bus` holds the chip's state and nothing else; `Routes`, `Slot`, `Region`, `At`, `ARMS`, `read_rare`, `write_rare`,
  and `Routes::bisect` are gone ([What it deletes](#what-it-deletes));
- the [listing check](#the-listing-check) passes, the [targets](#speed) hold, `generated` and the guest cycles are
  equal, and `./x bench --write` wrote `bench/numbers.toml` anew;
- the oracle tests pass with their data and assertions unedited;
- `./x gate` passes, and the engine's tests pass under memcheck with `--smc-check=all`, since `native.rs` changes.

Out: the code tracking by the target's answer ([feature 14](code-tracking.md)), which deletes the core's marks, their
16 MB flag and areas, and `parts`; the models inlined into the access ([feature 15](inline-models.md)), which takes the
frame off the word reads of a chip whose model is called; the fast path.

## Interfaces
No public API changes. `Bus`'s items (`new`, `state`, `state_mut`, `read`, `write`, and `peek` as
`ExecutableMemory`), `Chip`, `Target`, `Transfer`, `Transfers`, `Alignment`, `Translate`, and `parts` stay word for word
but for two lines of doc:
- `Chip` (crate interface): "The description has at most 512 windows; a chip of more doesn't compile." A `const`
  assertion with a `// compile-time:` comment carries it, approved by the human ([Decisions](#decisions), 4).
- `Bus` (crate interface): "The route is a comparison tree over the windows of `C`'s description, built by the
  compiler; it holds no table." in place of "The route searches a table of the windows".

Every other item is private:

| Item | Crate, file | Kind |
|---|---|---|
| the tree: `Keys`, `List`, `Span`, `Whole`, `Below`, `Above`, `Node`, `Visit`, `find`, `split`, `leaf` | sim `memory/tree.rs` | private, new (the study's) |
| `All<C>`: `List` of every non-empty window of `C`, its `KEYS` a constant | sim memory.rs | private, new |
| `ReadLeaf`, `WriteLeaf`, `PeekLeaf`: the visitors that reach a leaf's target | sim memory.rs | private, new |
| `Visit::none`: the answer of a chip without a window | sim `memory/tree.rs` | private, new |
| `read_unaligned`, `write_rare`: `#[cold] #[inline(never)] unsafe extern "C"`, the helper's signature | sim-engine native.rs | private, new |
| `transfers(Alignment) -> Result<(Transfers, Option<FaultKind>), FaultKind>`, not generic | sim-engine native.rs | private, new |
| `unaligned`: `#[inline]` in place of `#[cold] #[inline(never)]` | sim-isa-armv8m memory_map.rs:38-52 | private |

## The bench machine
Step 1, before any route changes, on c2b35af76's route. The description of sim-model-bench's `BenchMachine` becomes
the route study's realistic map without its build knob (`ROUTE_STUDY_WINDOWS`): flash and SRAM as today; the 46
nonsecure windows of the U585's APB1, APB2, and AHB1 in the 16 MB at `0x4000_0000`, from TIM2 at `0x4000_0000` to
GTZC1_MPCBB3 at `0x4003_3400` (RM0456 Rev 7 §2.3.2 Table 6, the SVD's windows), each a target that answers every access
with a bus fault, as the route miss it replaces did; and the five bench blocks as five targets of 4 KB at
`0x4040_1000`, `0x4040_2000`, `0x4040_3000`, `0x4040_4000`, and `0x4040_D000`, which share `BenchPeripherals` and its
one count through `read_block` and `write_block`. 53 targets, 51 in one 16 MB. The firmware, its checksums, and the
guest cycles don't change: the blocks' addresses are bench-board.md's.

On c2b35af76's route each peripheral access costs about 135 host instructions more than on the machine of one bench
target: the cold `read_rare` (about 58) and `Routes::bisect` over 53 windows (about 69). Over the 55 windows the sum
goes from 4 819.5 M to 5 914.0 M (+22.7 %; `membench-registers-poll-short` 106.94 M to 240.01 M). Step 1 writes these
numbers into `bench/numbers.toml`: they are `membench-registers`' baseline from here on, in place of feature 6's
([milestone](README.md#goal); the human, 2026-12-05).

## How it works
```text
 load ──► read<I, C, FORM> ──► I::align: Aligned(t)? ──yes──► Bus::read(t) ──► tree of C ──► leaf i ──► target i
                                     │ no                                       (compares     (window check,
                                     ▼                                        against        the model's read)
                       jmp read_unaligned(same five arguments) ──► align again ──► split_read or faulted
 store ──► write<I, C, FORM> ──► Aligned(t) and not Code::covers(t)? ──yes──► Bus::write(t) ──► tree ──► leaf
                                     │ no
                                     ▼
                       jmp write_rare(same five arguments) ──► align again ──► code::write, split_write, faulted
 fetch ──► Fetching ──► Bus::peek ──► the same tree ──► leaf i: peek of target i, or a bus fault
```
- **The tree.** `All<C>::KEYS` is a constant the compiler computes from `C::TARGETS`: the bases of the non-empty
  windows in description order, which is ascending (invariant `description-sorted`), and each window's index. A node of
  the tree is a type (`Whole`, then `Below` and `Above` of a node); each node's function is a constant, a leaf's or a
  split's, so the compiler instantiates no node below a leaf and each split compares the address with an immediate, its
  pivot. The leaf of the last window whose base is at or below the address, or of the first window, calls its visitor
  with the window's index, a constant there; the visitor reaches `C::TARGETS[index]`, so the target's functions are
  built in as the arms built them in, and the window check of `read_at`, `write_at`, or the peek decides whether the
  window holds the transfer. With 53 windows an access compares six times; the CPU-only machine's two windows compare
  once. No table is loaded, and no pointer to the chip is followed for the route.
- **No rare path in the bus.** Every window is a leaf, so a transfer reaches its target or a window check that
  refuses: there is no slot of several windows, no bisection, and nothing to compile out per chip. A chip without a
  window is a tree without a leaf; its `FIND` is `Visit::none`, a bus fault.
- **`peek` on the same tree.** `ExecutableMemory::peek` of `Bus` is `find` with `PeekLeaf`, whose leaf takes the
  target's `peek` as a constant: none, a bus fault; some, the window check and the peek. The translator's fetch and the
  core's cold compare reach it; no 16 MB structure remains in the bus.
- **The tail calls.** A helper answers only `Alignment::Aligned`; on any other answer, and for a store where
  `Code::covers(t)` is true, it returns the call of its cold function with its own five arguments (`entry`, `address`,
  `word`, `value` or the unused fourth, `budget`). With the same `extern "C"` signature and nothing to do after it,
  LLVM emits a `jmp`. The cold function starts over: `entered`, `I::align`, then today's rare path. `faulted` stays a
  call on the fault branch, after the route; LLVM shrink-wraps it.
- **`unaligned` inline.** Out of line, the ISA's `unaligned` call stays in the aligned path as dead code, since its
  loop may not return, and keeps four or five pushes on forms 2 to 9 (the draft's `ab-unaligned`). Inlined, the
  helper's `let Alignment::Aligned(t) = … else` drops it.
- **The read's cold path through one conversion.** `read_unaligned` never sees `Aligned`, so a match of its own would
  have an arm no test reaches; it matches `transfers(I::align(…))`, which maps `Aligned(t)` to one transfer and isn't
  generic. `write_rare` keeps the match: its `Aligned` arm is the store over a marked halfword.
- **The write's hot test is today's `Code::covers`**, the 16 MB flag and the bits, as feature 12 built it. The draft's
  flag alone (`Code::near`) would be a mechanism that feature 14 deletes ([Decisions](#decisions), 6); `covers` costs
  one push on every write form and 2.2 to 3.0 host instructions per write against the flag alone, and saves 6.7 to 36 per
  write of `membench-code`, whose writes into SRAM no longer take `write_rare` ([Speed](#speed)).

## Today, and what it becomes
| Today (sim unless named) | Becomes |
|---|---|
| `Routes { windows, slots }` (memory.rs:646-697), built in `Bus::new` (:754) | none: `Bus { state }`; the tree is a constant of `C` |
| `Slot`, `Region` (:511-566), `Slot::table` over `parts` (:537) | deleted |
| the eight arms `At::<C, I>` and the pointer arm (:568-590, :789-905) | the tree's leaves, each a constant index |
| `read_rare`, `write_rare`, `Routes::bisect` (:686-691, :909-934) | deleted: no rare path in the bus |
| `ExecutableMemory for Bus`: `Routes::route`, then `peek` (:937-944) | `find` with `PeekLeaf` |
| `read_at`, `write_at`, `#[inline]` (:704-743) | the same, `#[inline(always)]` with their measured reason |
| the helpers' `Split` and `Refused` arms (sim-engine native.rs:557-617) | `read_unaligned`, `write_rare`, reached by `jmp` |
| `unaligned`, `#[cold] #[inline(never)]` (sim-isa-armv8m memory_map.rs:38-52) | `#[inline]` |
| `BenchMachine`'s three targets (sim-model-bench machine.rs:28-52) | 53: flash, SRAM, 46 refusing windows, five blocks |
| `BenchPeripherals::read`, `::write` over the window of 0xE000 bytes | `read_block`, `write_block` per block |

## Invariants
- Instants, transfers and their order, faults at the access's address, values masked both ways, and changes of code:
  the same functions, tested by the same tests. Determinism: nothing new.
- The tree finds every window a linear scan finds, by construction from the description: one constant, `All::KEYS`,
  computed from `C::TARGETS` for the route and the peek alike, so no table can disagree with the description.

### Invariants not enforced by types
- **`rare-from-scratch`**, new: up to its tail call, a helper does nothing with an effect. Its path to the jump is
  `I::align`, `entered` (pointer arithmetic), and `Code::covers` (loads); the cold function, total over every
  alignment, redoes them from the same five arguments and makes the access once. No type carries it: Rust has no
  effect in a signature. Exit: a transfer made twice, a peripheral's register read twice, observable. The entry's
  assumption: `Translate::align` is a function of its arguments; its signature takes no state (sim
  exec/block.rs:194-198). Sites: a comment `// invariant-not-enforced: rare-from-scratch …` at each `return` of a cold function in `read` and
  `write`. Tests from outside: forms.rs's targets record each transfer and its instant for every form, aligned, split,
  and refused, in Normal and Device memory (forms.rs:435-450); sim-engine's wide.rs's `seen` shows a store over a mark
  made once.
- **`route-index`** stays, its site the leaf's `C::TARGETS[index]`: the index is a constant from `All::KEYS`, built
  from the same description.
- **`description-sorted`** gets a reader: `All::KEYS` takes the windows in description order as ascending bases. Its
  tests stay (route.rs:174, the bench machine's in sim-model-bench tests/unit/main.rs).
- **`space-is-the-core`** (bus.md) stays, with two more sites: `read_unaligned` and `write_rare` call `entered` under
  the helper's contract; in `write`, `entered`'s references are not used past the jump. **`even-ends`** stays.

## Coverage
llvm-cov counts a function's best single instance per test binary ([chip-type.md](chip-type.md#coverage)).
- **The tree** (sim): `split::<N, V>` is one generic function; its best instance, the root of a test chip's tree, takes
  both sides when a test reaches both sides of the root's pivot, which route.rs's chips do. `leaf`, `find`, and each
  visitor's `leaf` have one region. `Visit::none` runs in route.rs's `NoWindow` and `Empty` chips. `All::KEYS`, `PIVOT`,
  `INDEX`, and `FIND` are constants, not instrumented. `Keys::add` is a `const fn` that runs only in constants; a unit
  test calls it at run time, past `MOST` too (`FAILED_APPROACHES.md`, "Const fns evaluated only inside `const` items").
- **The visitors** have no branch on a chip's property: the leaf indexes a constant and the window check is
  `read_at`'s. `PeekLeaf`'s match on the target's `peek` is a branch on a constant: one instance runs one side, so the
  match goes into a function that isn't generic over the chip, `peek_at(peek: Option<Peek<S>>, …)`, generic over the
  state alone; `Wide`'s instance reaches a target with and without `peek`.
- **The engine**: `read`, `write`, `read_unaligned`, and `write_rare` are generic over the chip and the form. One
  instance of `write_rare` takes `Aligned` over a mark with a write that succeeds and one that faults, `Split`, and
  `Refused`: forms.rs's chip, whose instances take `Refused` (`device`), gets stores over its translated code per store
  form, one that changes it and one that faults past the code window. `transfers` isn't generic; a unit test in
  native.rs takes its three cases. `unaligned` isn't generic.
- The author runs llvm-cov over the gate's unit filter at step 3 and at the end, and lists any region left.

## Tests that decide "done"
- **Oracle tests:** as listed; no data, count, or assertion changes. The bench machine's benchmark tests keep their
  stored checksums and cycles on the 53 targets.
- **New**, the author's, each in the first commit where it compiles:
  - sim, tests/unit/tree.rs: `find` over lists of 1 to 9 windows and of 512, every base, base - 1, and a gap between,
    against a linear scan; route.rs's `check` (through `sim_test_support::routes`) on a chip of 512 windows; `peek` at
    each window's ends, of a target without `peek`, and of no window; `Keys::add` at run time, past `MOST`.
  - sim, tests/compile: a chip of 513 windows doesn't compile, its `.stderr` naming the limit.
  - sim-model-bench, tests/unit: each dummy window refuses a read and a write; the five blocks answer at their bases
    and share one count.
  - sim-engine, forms.rs: per store form, a store over translated code that changes it and flushes once, and one past
    the code window, a bus fault at its address ([Coverage](#coverage)); native.rs: `transfers` of an `Aligned`, a
    `Split` with and without its fault, and a `Refused`.
- **Other authors' tests this feature edits** (the author drafts them uncommitted, the lead commits them, the diff read
  checks that no other assertion changed):
  - sim memory.rs's unit tests `a_slot_holds_the_indices_below_254` and `the_table_names_the_one_window_of_each_16_mb`:
    deleted with `Slot`.
  - sim-model-bench tests/unit/main.rs `the_bench_machine_description_is_sorted_and_its_ends_are_even`: its expected
    windows and its executable list, as `route-study-map` changed them (the memories first, the five blocks last, two
    targets with `peek`).
  - sim-model-bench machine.rs's doctest, the description's bases: the first two only.
  - comments only: route.rs:1-3 and :81-130 (the slots and the 254th index), sim tests/unit/wide.rs:137, and
    sim-test-support wide.rs:6 name the slot table or the bisection.
- **What shows each change, and what checks it.**

| Change | Without it | Wrong, a test fails |
|---|---|---|
| the tree | the slot table, the arms, `read_rare`: 3 to 5 pushes on every form of the bench machine | the route tests, the tree tests, the benchmarks |
| the leaf's index a constant (`#[inline(always)]`) | a call through a pointer: 3 to 5 pushes on all ten forms (the study's K) | none can: the same answers |
| the tail calls | five pushes and `sub rsp` on every form | none can |
| `unaligned` inline | four or five pushes on forms 2 to 9 | none can |

- **Mutants** at the milestone's end: the tail-call conditions replaced by `true` change only speed: expected
  survivors, which `./x bench` sees.

## Speed
Host instructions per access against c2b35af76: the window's change divided by the accesses (callgrind's reads and
writes, the route maps' `counts.txt`); CoreMark, `embench-statemate`, `membench-arrays-dot`, and `membench-code` on the
CPU-only machine against c2b35af76's numbers, `membench-registers-poll-short` on the bench machine against step 1's
baseline. Frame: pushes before the route, forms 0 2 3 6 7 / 1 4 5 8 9.

| Scheme | CoreMark | `statemate` | `arrays-dot` | `poll-short` | `membench-code` | frame, CPU-only | frame, bench |
|---|---:|---:|---:|---:|---:|---|---|
| the draft (bisection, flag alone)* | -17.76 | -12.69 | -24.73 | -4.2 | | 0 / 0 | 3 4 4 4 4 / 4 5 5 5 5 |
| A+P+K (flag alone) | -17.73 | -12.69 | -21.31 | -118.9 | -7.40 | 0 / 0 | 0 0 0 3 3 / 0 0 0 0 0 |
| C (flag alone) | -20.31 | -14.43 | -25.03 | -127.1 | -8.97 | 0 / 0 | 0 0 0 3 3 / 0 0 0 0 0 |
| **C, `covers` on the path (this note)** | **-19.63** | **-13.05** | **-24.83** | **-126.8** | **-12.63** | 0 / 1 1 1 1 1 | 0 0 0 3 3 / 1 1 1 1 1 |

- \* The draft's CPU-only numbers divide by [instant.md](instant.md#speed)'s accesses, the route study's table 2; the
  other rows by `counts.txt`'s, so they differ by up to 3.5 per access on `membench-arrays-dot` at equal windows
  (A+P+K's -21.31 is the draft's -24.73).
- The word reads (forms 6 and 7) push three on the bench machine in every scheme: the bench model's call returns a value
  into the helper. Feature 15 inlines it.
- Over the seven maps, by the route maps' rule (per map, the mean over 12 benchmarks of window / best window - 1; the
  least worst regret wins): this note's scheme 4.40 % worst (the full U585), against A+P+K 17.45 %, C-x 10.34 %, and
  C+M 12.71 %; C with the flag alone had 5.61 %. Code: the helpers grow about 57 bytes per window, 7.3 KB on the bench
  machine, 17.4 KB on the full U585 (219 targets).

Targets: every window at or below step 1's `bench/numbers.toml` (for the CPU-only machine's benchmarks, c2b35af76's
numbers), `generated` equal; on each of CoreMark, `embench-statemate`, `membench-arrays-dot`,
`membench-registers-poll-short`, and `membench-code` within 0.3 per access of this note's prototype; the listing check.
The author measures the seven maps at the end with the route maps' `maps.rs` and `measure.sh`, uncommitted: worst regret
at most 5 % against the study's A+P+K, C-x, and C+M numbers. A step that misses goes to the lead
([principles](../../architecture/principles.md#measured-not-assumed)).

### The listing check
Behavior is equal with and without each change, so no test fails without one. The commands, from the tree's root:

```text
./x cargo build --release -p sim-model-cortex-m --example profile --features testing
./x cargo build --release -p sim-model-bench --example bench-machine-profile
objdump -d -C --no-show-raw-insn target/native/release/examples/profile     # and bench-machine-profile
  | awk '/^[0-9a-f]+ <sim_engine::native::(read|write)::</{p=1} p&&/^$/{p=0} p'
```

Per helper, from its label to the route's first instruction (the tree's first compare of `%esi`), count the lines with
`push` or with `sub` into `%rsp` (the route maps' `measure.sh` does it). It passes with 0 in every read and 1 in every
write of `profile`, and on the bench machine 0 in forms 0, 2, and 3, 3 in forms 6 and 7, and 1 in every write. The
author puts the counts in the report at each step; the check joins no gate.

## Steps
Commits in the author's worktree, which the lead squashes; each compiles, passes `./x check`, and is measured with
`./x bench` and the listing check.
1. The bench machine of 53 targets, its sim-model-bench tests, and `bench/numbers.toml`: the baseline.
2. The new tests that compile against today's code: forms.rs's stores, tree.rs's scans through the bus.
3. The tree in `memory/tree.rs`, `All`, the three visitors, `Bus` without `Routes`; the slot table, the arms, and the
   rare paths deleted; the compile test.
4. `unaligned` inline, the tail calls with `read_unaligned`, `write_rare`, and `transfers` with its test.
5. The llvm-cov run; memcheck of the engine's tests; the seven maps; `split.py`'s ranges, `bench/numbers.toml`, the
   docs.

## Alternatives rejected
The route maps' numbers, worst regret over the seven maps:
- **A+P+K**, the slot table first and an inlined tree over the crowded 16 MB: 17.2 %. RAM and flash are one load only
  where each is alone in its 16 MB and the arms are the first eight targets; on the U585 and the RP2040 shape every
  form pushes 3 to 5 before the route, and with SRAM1 to SRAM3 apart RAM pays +6.2 per access.
- **B**, a fine table per crowded 16 MB: slower than A on 6 of 8 register benchmarks; it pays a dependent load chain
  and the compares (the route study).
- **C-x**, the executable windows compared first: 9.4 %. Best on RAM and flash everywhere, but every peripheral access
  pays the executable compares first, and LLVM pushes three on the word writes on three maps; a bet that memory
  accesses outweigh peripheral ones.
- **C+M**, the core's marks per executable window, no 16 MB: 11.6 %; a compare per executable window on every write and
  one push on every write form. The 16 MB flag stays until feature 14 deletes the marks.
- **C with the flag alone** (`Code::near`, the draft's Decision 3): 5.6 %, and a mechanism that feature 14 deletes.
- **The bisection with `Several`**, the draft: three pushes on all ten forms of any chip with several windows in one
  16 MB, every access, and 135 per peripheral access on the bench machine.
- **A compile error for a chip without a window** (the route study's fix for coverage): an edit of route.rs's
  `NoWindow` chip; `Visit::none` covers it without one.

## Risks
- LLVM's choices: the `jmp`, the shrink-wrapped `faulted`, and the inlined tree are the optimizer's; a later change or
  toolchain can undo them without a failed test. The listing check shows it, `./x bench` measures it.
- Code size grows with the windows, about 57 bytes per window per form: 17.4 KB of helpers on the full U585, 14 KB at
  150 windows in one 16 MB. A chip near 512 windows has about 30 KB.
- A chip of many windows pays log2 of them in compares before RAM: about eight on a whole U585. The maps measured it;
  RAM and flash stay below c2b35af76's on every map but the full U585 (+0.22 per access).
- The constant `All::KEYS` (512 bases and indices) runs in the compiler per chip; the route maps saw no build time
  above the noise of a loaded machine (5 to 11 s per incremental build, fat LTO).
- Hosts: measured on x86-64 Linux, whose five register arguments make the tail call a sibling call; Win64 passes the
  fifth on the stack. Not measured.
- `rare-from-scratch` assumes `I::align` takes no state.
- Step 1 makes `membench-registers` slower by design (+22.7 % over the 55): the gate's speed check reports the rise
  against main's file; the human adopted it.

## Mechanisms added, each with what it replaces
The comparison tree, built at compile time from the description: the slot table, the arms, the pointer arm, the
bisection, and `read_rare` and `write_rare`. `PeekLeaf`: `Routes::route` for the peek. The tail calls to
`read_unaligned` and `write_rare`: the cold arms inside today's helpers. `transfers`: the cold read's own match. The
bench machine's 53 targets: its one target of 0xE000 bytes.

## What it deletes
`Routes`, `Slot`, `Region`, `At`, `ARMS`, `Window` as the route's list, `read_rare`, `write_rare`, `Routes::bisect`,
`Routes::route`, `Slot::table`'s use of `parts`, the helpers' `Split` and `Refused` arms, and `#[cold] #[inline(never)]`
on `unaligned`. `parts` stays for the core's marks until feature 14.

For the lead: bus.md's [The frameless helper](bus.md#the-frameless-helper) and the backlog's `A-frameless-helper` are
done by this feature; the draft `frameless-helper.md` is superseded and stays on its branch. chip-type.md's and
bounds.md's arms and slots are records of built features: a line "reshaped by feature 13". bench-board.md's "In the
memory-access milestone" says five targets. memory.rs's and native.rs's docs change with the code.

## Decisions
The human's, 2026-12-05, recorded as taken:
1. **The realistic bench machine is the benchmark description**: the five bench blocks as five targets among U585-like
   peripheral windows; firmware, checksums, and guest cycles unchanged; a new baseline for `membench-registers`.
   Why: a route is judged on a crowded 16 MB, as a real chip's is.
2. **No optimizing against one machine**: a scheme is judged across the seven maps, the least worst regret. Why: a
   scheme fit to one map encodes its layout (the route maps, "Layout assumptions").
3. **Route C**: one comparison tree over all windows, built at compile time from `C::TARGETS`; `Bus::peek` moves onto
   it; the slot table, `Slot`, `Several`, the bisection, the arms, and `read_rare` and `write_rare` go; no 16 MB
   structure remains anywhere at the milestone's end. Why: worst regret 5.6 % against A's 17.2 %, C-x's 9.4 %, and
   C+M's 11.6 %; no layout assumption.
4. **At most 512 targets**, a compile error beyond (with feature 14's `TargetId`). Why: the tree's keys and the core's
   ranges are fixed arrays.
5. **The frameless helper**: tail calls to the cold rare paths, `unaligned` inline, no engine-only `Bus` method.

New, for the human, with a recommendation:
6. **The write's hot test in this feature is today's `Code::covers`**, not the draft's flag alone. Recommended. Why: the
   flag alone is a mechanism feature 14 deletes, against "nothing carried for a later feature to delete"
   ([process](../../process/README.md#principles), 7); measured, it costs one push per write form and 2.2 to 3.0 per
   write, and its worst regret over the seven maps is 4.40 %, below C with the flag's 5.61 %.
