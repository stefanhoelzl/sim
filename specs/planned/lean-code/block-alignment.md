# Feature 8: blocks aligned to 64 bytes

Status: draft, before its design read. Milestone: [lean-code](README.md). The human chose the placement spike's variant 2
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
- `ALIGN` becomes 64, with its reason in its doc: a block's hot code touches the fewest 64-byte lines from a line's start,
  and the layout no longer depends on earlier blocks' lengths.
- What depends on it, checked by the author: the arena's room and `fits`, `SMALLEST_BLOCK` and the translation cache's
  size, the boundary store's reserve (one boundary per 48 bytes, feature 3), feature 5's kept blocks, and
  `the_smallest_blocks_take_at_least_64_bytes`; the author reports the arena bytes per run and the flushes.
- The stubs at the arena's start stay where they are; the first block starts at the next 64-byte line.

## Public API
None.

## Tests that decide "done"
- Oracle tests unchanged: the ISA vectors, the stored cycles, slicing, the stop and resume tests, the property tests, the
  benchmarks' self-checks.
- A unit test: every placed block starts at a multiple of 64 from the arena's base.
- Cycles A/B on all 20 as feature 1's (no wait for the machine's load; a flagged benchmark rerun alone with 10 rounds),
  arena bytes, flushes, and the stops' cost.

## Risks
- The spike measured under load 20; the gain is rough. The model's gain held at every shift, so the sign is settled.
