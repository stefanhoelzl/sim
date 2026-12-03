# Feature 8: blocks aligned to 64 bytes

Status: agreed by the human (2026-12-03), the design read's six findings folded in. Milestone: [lean-code](README.md). The human chose the placement spike's variant 2
(2026-12-03). Evidence: [spikes/placement.md](spikes/placement.md), branch `study/placement-2` (9056ca14c).

## Goal
Blocks are aligned to 16 bytes (sim-engine arena.rs:10 `ALIGN`), so where a block starts within a 64-byte line, and so how
many lines its hot code touches, depends on the length of every block placed before it: a change of any block's length
moves the instruction-cache misses by luck (nsichneu +2 % with feature 3, [spikes/nsichneu/](spikes/nsichneu/README.md)).
With every block aligned to 64 bytes, the spike measured -14.7 to -16.0 % modeled L1-I misses over all 20 at each of four
shifts, no model loss by its rule, cycles -1.33 % over all 20 (A/A +0.30 %, load 20), nsichneu -8.3 %, for +4.5 % arena
bytes; the stops' cost and host instructions unchanged, no flushes. Done when blocks are aligned to 64 bytes, the cycles
of all 20 are measured against the base (with feature 5) as feature 1's, no benchmark slower than its base by more than
3 % and its own A/A, and `./x gate` passes.

## How
- `ALIGN` (arena.rs:10) becomes 64, with its reason in its doc: a block's hot code touches the fewest 64-byte lines from a
  line's start, and the layout no longer depends on earlier blocks' lengths. The first block already starts at the next
  line after the stubs (`Arena::place` rounds `used`, arena.rs:89): no code for it.
- **One fact, one place:** with 64-byte alignment every block takes at least 64 bytes by structure, so `SMALLEST_BLOCK`
  (lib.rs:70-73) is derived from `ALIGN` or removed, the translation cache's and the boundary store's sizing
  (lib.rs:239-241, boundaries.rs:58) rest on `ALIGN`.
- `the_smallest_blocks_take_at_least_64_bytes` (tests/unit/allocations.rs:139-153, another author's) checks a fact that
  becomes true by structure, with 16-byte alignment hardcoded: replaced by this feature's alignment test, the removal
  drafted by the author, taken over by the lead, and checked by the diff read (the human, 2026-12-03).
- `BYTES`'s doc (boundaries.rs:10-12) gets the measured bytes per boundary at the least after this feature (63.4 is the
  16-byte layout's).
- `take_back`, `fits`, the kept table, the profile's map, and counts.py's `GAP` hold at any alignment (the design read).

## First: the model on today's base
The spike ran on 376b225d2, without feature 5, whose kept stop blocks now stay in the arena and move later blocks. The
author reruns the spike's model (spikes/placement/, run-model.py) on today's base, today and 64, at the four shifts, with
the spike's loss rule, before building; a model loss stops the feature and goes to the human.

## Public API
None.

## Tests that decide "done"
- Oracle tests unchanged: the ISA vectors, the stored cycles, slicing, the stop and resume tests, the property tests, the
  benchmarks' self-checks.
- A unit test that can fail: the host addresses of the blocks from `__private::blocks` are multiples of the literal 64,
  for blocks whose lengths aren't multiples of 64, the first block after the stubs, a kept stop block (lib.rs:434), and the
  block placed after a `take_back` (lib.rs:417).
- Cycles A/B on all 20 as feature 1's (no wait for the machine's load; a flagged benchmark rerun alone with 10 rounds).
- Decide too: 0 flushes on all 20 (as in the spike), and the stops' cost within the A/A of feature 5's `steps` runner.
  Reported only: the arena's bytes per run.

## Risks
- The spike measured under load 20; the gain is rough. The model's gain held at every shift, so the sign is settled.
