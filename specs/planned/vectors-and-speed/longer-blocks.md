# Feature 10: spike, blocks across direct branches

Status: agreed by the human (2026-11-30). Milestone: [vectors-and-speed](README.md). After features 9 and 13. A spike: a bound
first, then throwaway code on a study branch and a report; the human decides after each.

## Goal
A block ends at every branch, so each executed block pays an exit: the budget (8.8 % of the generated code in the
bench window), the flag stores before an exit (6.1 %), and the jump (2.7 %) (overhead/README.md:115-136, measured
before features 11 to 13). Their sum, 17.6 %, is above anything this spike can gain: the taken exits at a block's end
stay, and feature 9 changes the budget's share. Done when the report says how much of it goes, in instructions and in
cycles, for which loop rule, at what compile cost.

## First: the bound, before any code
As for feature 6, from callgrind's counts and the block map, with no product code:
- each executed exit by kind: B or BL, a conditional branch taken or not, the cap, indirect; the benchmark's share;
- for conditional branches, how often a static guess (backward taken, forward not taken) is right;
- how many exits lead back into their own block (a loop) and how many guest instructions the loop has;
- from those, the best case and a realistic bound per variant, and the code growth. The human decides from it.

## Variants
1. **Today**, at the spike's base.
2. **B and BL inlined:** the block goes on at the target; BL writes LR as today. No side exit.
3. **2, and conditional branches:** the block goes on in the guessed direction; the other is a side exit that stores
   the flags and gives back the budget for the instructions after it.

## The loop rule, the main question
Where the next instruction is already in the block:
- **(a)** end there with a chained exit, as today;
- **(b)** jump back to it inside the block, with the budget check and the flags in their place at that point;
- **(c)** copy the loop's body until the cap.
(a) is the base of 2 and 3; (b) and (c) are measured if the bound shows loops carry the gain. Keeping flags in EFLAGS
around a loop is not a variant (FAILED_APPROACHES.md, "JIT: condition flags").

## What it must keep
- A run stops exactly (feature 9): the entry charges the block's most expensive path, side exits included.
- A fault's state and pc are exact at any instruction of any inlined part; an IT block stays whole.
- A block covers several ranges of guest code. Nothing invalidates code by range today (a region change or a full arena
  flushes everything); memory-access feature 4, "Code that changes", will need each block's ranges. The report says
  what that costs it.
- The cap (48) stays for the first measurement, then 96: the report shows how blocks end.

## Each variant first correct
`./x check`, the ISA vectors, the slicing property, and the benchmarks' window guest cycles match today's before it is
measured.

## Measurement
Instructions by overhead.py; cycles as in feature 6 (interleaved rounds fixed in advance, an A/A pair, the floor the
largest A/A of any benchmark, the idle clock from the fixed clock run, nothing else running). Compile cost per block
and in total, since the same guest code is compiled into several blocks. Decision rule: it pays if the window's total
cycles drop beyond the floor, no benchmark gets slower beyond it, and the whole run's CPU time (user and system) doesn't
rise.

## Public API
None in the spike.

## The report
specs/planned/vectors-and-speed/spikes/longer-blocks.md, the bound in spikes/longer-blocks-bound.md; branch
`study/longer-blocks` stays.
