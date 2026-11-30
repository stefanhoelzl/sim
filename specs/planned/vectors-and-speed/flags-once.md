# Feature 7: flags stored once before a conditional branch

Status: agreed by the human (2026-11-30); the design read next. Milestone: [vectors-and-speed](README.md).

## Goal
A conditional branch ends its block with two exits, and each stores the flags the host flags register holds, up to
four `setcc` on each path: the flag stores before an exit are 6.1 % of the generated code in the bench window over
all 20 benchmarks (feature 5's report). Done when a conditional branch stores them once, before its test, the report's
"flag stores before an exit" falls, and `./x gate` passes with the speed check's counts lower (a new baseline).

## How
- `setcc` leaves the host flags as they are, so the flags can go to their words before the branch's test and the test
  still reads them. Both paths then start with every flag in its word, and their exits store nothing
  (`Emitter::leave`, crates/sim-isa-armv8m/src/translate/emitter.rs:372-376, finds nothing to store).
- Where: `if_condition` and the conditional branch's emitter (emitter.rs:466-532); `join` already stores on both paths
  where the tracked flags differ, which the change leaves as it is for a body that doesn't exit.
- The state stays exact at every exit, as today.

## Public API
None.

## Tests that decide "done"
- A unit test: a conditional branch's code holds each flag's `setcc` once.
- The ISA vectors (the conditional branches at every IT position), the stored benchmark cycles, and slicing unchanged.
- The speed check's counts lower; the new baseline written in this feature.

## Risks
- A conditional branch whose flags are already in their words stores nothing today and nothing after; no path stores
  more than it does today.
