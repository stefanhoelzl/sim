# Feature 5: the blocks a stop compiles, kept

Status: agreed by the human (2026-12-03), the design read's ten findings folded in, its questions decided. Milestone:
[lean-code](README.md).

## Goal
A stop whose deadline falls at a boundary where the code doesn't hold the state (a flag nobody computed: feature 1's
dropped flags, liveness's unread ones) stops at the last exact boundary before it and runs the instructions between them
as a block of their own ([early exits](../vectors-and-speed/early-exits.md); sim-engine lib.rs:380-399 `once`). That
block is compiled for the stop, placed at the arena's end, run, and taken back (`Arena::take_back`, arena.rs:94-101), so
the next stop at the same place compiles it again. Feature 1 raised the share of such boundaries from 5.2 to 7.3 % and the
blocks compiled per stop from 0.0336 to 0.0451 (a stop every 100 cycles over all 20; spikes/budget.md, "Feature 1's
stop-cost rise", lines 160-166): about 6.8 k host instructions each in coremark, 5.3 k in aha-mont64. Firmware stopped
often (an interrupt every few microseconds) pays it at each stop. **Target:** blocks compiled per stop at most 0.0336 (the
base before feature 1) at a stop every 100 cycles over all 20, and host instructions per stop at most the base's 2 419.
Done when the target holds, the oracle tests pass, and `./x gate` passes.

## How
- **Kept, not taken back:** the block of the first `count` instructions from a key stays in the arena after its run, and
  a table of the engine maps (key, count) to its place. The table is the translation cache's type (cache.rs), made
  generic over its key, or with the count packed into the key's word (the author states which, by the code it needs);
  reserved up front, so compiling still allocates nothing, cleared on a flush with the cache.
- **Its size** (decision 1): at most one pair per inexact boundary, so the distinct pairs per run are bounded by the
  boundaries with a span; a stale run of n instructions gives up to n blocks, their bytes growing as n squared. The author
  counts the distinct pairs and their bytes over the 20 benchmarks at a stop every 100 cycles, and sizes the table from
  that with a margin; where `insert` finds the table full, the block is taken back as today, so no arena byte leaks, and
  the author reports whether the table filled in any run (LRU is the next step if a real workload fills it).
- **Entered as today, by the lookup alone:** a stop that needs one looks up (key, count) and compiles only on a miss; the
  block is entered past its check with its max charged (lib.rs:390-395). Its exit stays unchained: the span ends at the
  first boundary that reaches the deadline (boundaries.rs:113-125), so the budget is spent at its exit, `exited` returns
  `BudgetSpent` before `chain` (lib.rs:590-592), and its exit's pc lies inside a block, which no path compiles.
- **No boundary records:** a kept block is entered only through the lookup and ends at k, so no deadline falls inside it;
  records would only take the store's room (boundaries.rs:13, 67-69).
- Keys stay apart from resume, `holding`, chain, and fill (lib.rs:520-527, 603, 617): a kept block is never found by the
  translation cache or by `earlier_keys`.

## Mechanisms
Adds the table of kept blocks; replaces the take-back of `once`, which stays only for a full table (decision 1), so
`Arena::take_back` and `Arena::end` stay with their test. Texts that follow: lib.rs:378-379, early-exits.md:40 ("not kept"). The seam
`__private::blocks` (lib.rs:141-163, a crate interface) lists a kept block as its own block, not as the bytes of the one
before it; examples/profile.rs:129's map follows.

## Public API
None.

## Tests that decide "done"
- Oracle tests unchanged: the ISA vectors, slicing, features 1's, 4's, and 6's property and stop tests, the stored cycles,
  the benchmarks' self-checks; feature 9's stop and resume tests but three.
- Four tests of feature 9 assert layout this feature changes (decision 2): stops.rs:852-873 `a_resume_compiles_nothing`
  (`blocks().len()`), stops.rs:579-596
  `a_stop_past_stale_flags_keeps_no_code` (the map, the range, five blocks), stops.rs:598-623 (a filler run never flushes,
  line 616), stops.rs:563-577 (`blocks()[0].code.len()`). They are rewritten as drafts, taken over by the lead, and checked
  by the diff read: their behavior assertions (the state against the cap-1 run) stay; their layout assertions (maps,
  ranges, byte lengths, block lists) give way to the engine's counters (`stats()`: a repeated stop compiles once, the
  flushes the mechanism gives); nothing else is asserted.
- The author's own, by behavior and the engine's counters only, no layout: a stop at the same inexact boundary twice
  compiles once (`stats().blocks`); every
  stop equals the cap-1 run, also after a flush and after a core with another region layout (lib.rs:313-323); a full table
  takes the block back (`stats()` and the run's results, not the arena's map).
- The stops' cost by the budget spike's `steps` runner (spikes/budget/steps.rs), which needs the seams `__private::study`
  and `guest` (study/budget-today, 120ff4691): the author applies them on a scratch branch of the base and of the feature,
  not in the product; a stop every 100 and every 1 000 cycles over all 20: blocks compiled and host instructions per stop
  against the target; the window's cycles of all 20 as feature 1's (no wait for the machine's load), which should not move.

## Decisions (the human, 2026-12-03)
1. The table is sized from the measured distinct pairs with a margin; a full table takes the block back, and the author
   reports whether it filled. Why: the arena is append-only, so an LRU eviction frees no byte until a flush.
2. Tests check behavior against the cap-1 run and cost through `stats()`, never the layout; feature 9's three tests are
   rewritten that way as drafts.
3. Two cases under decision 2 (the human, 2026-12-03): `a_resume_compiles_nothing` is rewritten as the other three;
   the author's `the_block_map_lists_a_kept_span_as_a_block_of_its_own` reads `blocks()`, the one test of the seam's own
   contract (its pcs only), and stays.
