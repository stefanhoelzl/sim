# Feature 5: the blocks a stop compiles, kept

Status: draft, the design read's ten findings folded in; two questions wait for the human. Milestone:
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
- **Its size** (question 1): at most one pair per inexact boundary, so the distinct pairs per run are bounded by the
  boundaries with a span; a stale run of n instructions gives up to n blocks, their bytes growing as n squared. The author
  counts the distinct pairs and their bytes over the 20 benchmarks at a stop every 100 cycles, and sizes the table from
  that with a margin; where `insert` finds the table full, the block is taken back as today, so no arena byte leaks.
- **Entered as today, by the lookup alone:** a stop that needs one looks up (key, count) and compiles only on a miss; the
  block is entered past its check with its max charged (lib.rs:390-395). Its exit stays unchained: the span ends at the
  first boundary that reaches the deadline (boundaries.rs:113-125), so the budget is spent at its exit, `exited` returns
  `BudgetSpent` before `chain` (lib.rs:590-592), and its exit's pc lies inside a block, which no path compiles.
- **No boundary records:** a kept block is entered only through the lookup and ends at k, so no deadline falls inside it;
  records would only take the store's room (boundaries.rs:13, 67-69).
- Keys stay apart from resume, `holding`, chain, and fill (lib.rs:520-527, 603, 617): a kept block is never found by the
  translation cache or by `earlier_keys`.

## Mechanisms
Adds the table of kept blocks; replaces the take-back of `once`. Deletes `Arena::take_back`, `Arena::end`, and their test
(arena.rs:94-101, 170-179). Texts that follow: lib.rs:378-379, early-exits.md:40 ("not kept"). The seam
`__private::blocks` (lib.rs:141-163, a crate interface) lists a kept block as its own block, not as the bytes of the one
before it; examples/profile.rs:129's map follows.

## Public API
None.

## Tests that decide "done"
- Oracle tests unchanged: the ISA vectors, slicing, features 1's, 4's, and 6's property and stop tests, the stored cycles,
  the benchmarks' self-checks; feature 9's stop and resume tests but three.
- Three tests of feature 9 assert what this feature removes (question 2): stops.rs:579-596
  `a_stop_past_stale_flags_keeps_no_code` (the map, the range, five blocks), stops.rs:598-623 (a filler run never flushes,
  line 616), stops.rs:563-577 (`blocks()[0].code.len()`). Proposal: they are replaced, their new expected values derived
  from the mechanism (a kept block and its bytes, the flush at the filler's placement), drafted uncommitted by the author,
  taken over by the lead, and checked by the diff read, as early-exits.md:79-82 did.
- The author's own: a stop at the same inexact boundary twice compiles once (the engine's stats count the compiles); every
  stop equals the cap-1 run, also after a flush and after a core with another region layout (lib.rs:313-323); a full table
  takes the block back and leaks no arena byte.
- The stops' cost by the budget spike's `steps` runner (spikes/budget/steps.rs), which needs the seams `__private::study`
  and `guest` (study/budget-today, 120ff4691): the author applies them on a scratch branch of the base and of the feature,
  not in the product; a stop every 100 and every 1 000 cycles over all 20: blocks compiled and host instructions per stop
  against the target; the window's cycles of all 20 as feature 1's (no wait for the machine's load), which should not move.

## Questions for the human
1. The table's size: sized like the translation cache (it can't fill before the arena does) costs 32 MiB of reserved
   memory and a 32 MiB rewrite at each flush; proposal: sized from the measured distinct pairs with a margin, and a full
   table takes the block back.
2. The three tests of feature 9 above: proposal: replaced as drafts, as feature 9 did with its own.
