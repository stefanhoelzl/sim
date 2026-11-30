# Feature 10: spike, blocks across direct branches

Status: agreed by the human (2026-11-30); the design read's eleven findings folded in, its three questions open (last
section). Milestone: [vectors-and-speed](README.md). After features 9 and 13. A spike: a bound first, then throwaway
code on a study branch and a report; the human decides after each.

## Goal
A block ends at every branch, so each executed block pays an exit: budget 8.8 %, flag stores before an exit 6.1 %,
jumps 2.7 % of the generated code in the bench window (overhead/README.md:115-136, before features 11 and 12). That
sum is no ceiling: feature 9 changes the budget (about 3 to 4 instructions per direct exit stay, 8.6 to 11.4 %), most
flag stores move to the next access instead of going (FAILED_APPROACHES.md:413-417: 0 to 40 % of dead live-out
stores reachable), and liveness through an inlined B also removes flag *computation*. Done when the report says what
goes, in instructions and cycles, for which loop rule, at what compile cost.

## First: the bound, before any code
overhead.py's classifier is updated to feature 9's code first (its budget, exit, and look-ahead patterns no longer
match) and takes the exits' kinds from the ELF. Then, forming the new blocks from today's actual heads with edges
taken as independent, plus a best case:
- each executed exit by kind (B, BL, conditional taken or not, CBZ, the cap, indirect), and how often a static guess
  (backward taken, forward not) is right;
- each direct edge by what its successor does first: overwrites the flags, an access, a clobber, an exit; only a store
  that goes, or moves to a side exit, counts;
- loops as cycles of the edge graph within 48 and 96 instructions, not only blocks that lead to themselves;
- one row per variant and loop rule, the added give-backs of side exits, the code growth.

## Variants
1. **Today**, at the spike's base. 2. **B and BL inlined**, not in an IT block, where they are conditional. 3. **2, and
conditional branches and CBZ/CBNZ:** the block goes on in the guessed direction; the other is a cold side exit written
from a tracker snapshot, storing the flags and giving back the budget.

**The loop rule,** where the next instruction, by pc and ITSTATE, is already in the block: (a) end there with a chained
exit; (b) jump back inside the block; (c) copy the body until the cap. (a) is the base; it leaves CoreMark's three
hottest blocks (25.3 %), loops to themselves, as they are.

**Mechanism:** `Effects` gets a direct branch's kind and target; the refill is charged where the branch is inlined;
a target that can't be fetched, isn't read-only code, or whose branch isn't emitted ends the block.

## What it must keep
- **Feature 9:** only faults leave before the last instruction there; side exits end that. The engine restores a patch
  on every return (a chained side exit leaves with it armed), and `max` covers the side exits. Rule (b) also needs a
  charge and a `partial` at the loop head, and a back jump can land inside a patch; its flags are in words at the head.
- A fault's state and pc are exact in any inlined part. `b .` writes no code: boundaries share an offset.
- Blocks span ranges of guest code: the report gives the 16-byte granules per block and those in several blocks, for
  memory-access feature 4 (concept.md:101).
- The cap stays 48 first. 64 and 128 cost 9 and 20 % before (FAILED_APPROACHES.md:305-311); the report says how
  blocks end. 96 changes `BLOCK_CAP`, `COLDS`, `CODE_BYTES`, and the arena's minimum.

## Each variant first correct
The ISA vectors run at cap 1 and never inline, and the slicing programs rarely loop. So: a property over structured
programs (backward loops, forward conditionals, BL and return, CBZ, a branch last in an IT block, a fault after an
inlined part, an unfetchable target, `b .`) compares registers, flags, ITSTATE, memory, cycles, and fault pc at random
deadlines with a cap-1 run. Plus `./x check` and the benchmarks' window guest cycles.

## Measurement
Instructions by overhead.py; cycles on the bench build as in feature 6 (rounds and matrix fixed after the bound, an A/A
pair, the floor the largest A/A of any benchmark, nothing else running); the whole run's CPU time, user and system,
on the gate build too, with its own A/A; a run stopped every N cycles (blocks compiled and cost per stop); compile
cost, code bytes, stubs. Decision rule: it pays if total window cycles drop beyond the floor, no benchmark gets slower
beyond it, and the whole run's CPU time doesn't rise beyond its own; of those that pay, the simplest that no other
beats beyond the floor.

## Public API and report
None. spikes/longer-blocks.md, the bound in spikes/longer-blocks-bound.md; branch `study/longer-blocks` stays.

## For the human
1. A guessed direction and loop rules are cross-instruction choices (principles.md:51-53): may the spike measure them?
   They change cost only, never what firmware observes.
2. Does (b) stay? Proposal: decide from the bound, as the cap of 96.
3. The bound after feature 9 is in, so that it counts the real budget code?
