# Feature 5: the blocks a stop compiles, kept

Status: draft, before its design read. Milestone: [lean-code](README.md).

## Goal
A stop whose deadline falls at a boundary where the code doesn't hold the state (a flag nobody computed: feature 1's
dropped flags, liveness's unread ones) stops at the last exact boundary before it and runs the instructions between them
as a block of their own ([early exits](../vectors-and-speed/early-exits.md); sim-engine lib.rs `once`). That block is
compiled for the stop, placed at the arena's end, run, and taken back (`take_back`), so the next stop at the same place
compiles it again. Feature 1 raised the share of such boundaries from 5.2 to 7.3 % and the blocks compiled per stop from
0.0336 to 0.0451 (a stop every 100 cycles over all 20; [spikes/budget.md](spikes/budget.md#feature-1s-stop-cost-rise)):
coremark's one-stop blocks from 564 to 1 997, about 10 000 host instructions each. Firmware stopped often (an interrupt
every few microseconds) pays it at each stop. Done when a stop that needs such a block reuses the one compiled before for
the same start and length, a stop's cost is measured as below, and `./x gate` passes.

## How
- **Kept, not taken back:** the block of the first `count` instructions from a key stays in the arena, and a table of
  the engine maps (key, count) to its place: a second table beside the translation cache, of the same kind (sim-engine
  cache.rs), reserved up front so compiling still allocates nothing, cleared on a flush with the cache.
- **Entered as today:** a stop that needs one looks it up first and compiles only on a miss; the block runs as `once`
  runs it now. Its exit is an exit like any block's: chained at its first use, as `once`'s block's is not today; the
  author states which (a chained exit lets a repeated stop run on without returning to Rust; an unchained one keeps the
  stop's path as today).
- **Its boundaries:** a kept block's boundaries are recorded like any block's, so a later deadline inside it stops
  exactly there (feature 9's mechanism unchanged), or the author shows why a stop never falls inside one.
- **The room:** kept blocks take arena bytes and boundary records; a full arena flushes as today. The author reports the
  kept blocks' bytes per run and the flushes.

## Public API
None; the engine's table is internal.

## Tests that decide "done"
- Oracle tests unchanged: the ISA vectors, slicing, feature 9's stop and resume tests, features 1's, 4's, and 6's property
  and stop tests, the stored cycles, the benchmarks' self-checks.
- The author's own: a stop at the same inexact boundary twice compiles once (the engine's stats count the compiles);
  the result of every stop equals the cap-1 run, also after a flush and after code is written (the cache's invalidation,
  if any applies); a stop inside a kept block is exact.
- The stops' cost by the budget spike's `steps` runner (spikes/budget/), a stop every 100 and every 1 000 cycles over all
  20: host instructions per stop and blocks compiled per stop, against the base; the window's cycles of all 20 as feature
  1's (no wait for the machine's load), which should not move.

## Risks
- A kept block per (key, count) can multiply: the count of distinct pairs per run is reported, and the table's size
  derived from it.
