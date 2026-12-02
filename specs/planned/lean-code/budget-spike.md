# Feature 2: spike, the budget measured

Status: draft, before its design read; the human agrees it before code. Milestone: [lean-code](README.md). A spike:
throwaway code on study branches, a report, no product change.

## Goal
Measure what the budget costs on feature 1's code and what a variant saves, in host instructions and in cycles, so the
human can decide whether one becomes a feature. Each block takes its max off the budget at entry (`sub QWORD
[r15 + budget], max ; js partial`), and an exit that costs less gives the rest back (`add QWORD [r15 + budget], back`),
block.rs `begin` and `give_back` ([feature 9](../vectors-and-speed/early-exits.md)).

## The evidence for a second look
The milestone vectors-and-speed decided "no register for the budget", by the instruction count: a register needs as many
instructions as memory. The R76 spike measured a register 0 to 3.2 % worse, on a backend with other costs. The profile's
bound ([spikes/lean-code.md](spikes/lean-code.md#the-bounds)), no budget code at all on the base before feature 1, gave
-8.7 % cycles for -7.2 % instructions, and statemate -17.9 % for -7.9 %, huffbench -14.1 % for -11.3 %, st -11.3 % for
-6.4 %: in those the budget costs more than its instructions. Each block's two read-modify-writes of one memory word are
one dependency chain through all blocks, which a register keeps out of memory. That is a guess the spike settles.

## Variants
All on feature 1's code (b99684b41), each first correct as below.
1. **Today.**
2. **No budget code,** the bound: no check and no give-back. Not correct by construction; measured on the benchmarks only,
   which no deadline stops in the window.
3. **The budget in a host register taken from the map:** LR's register (r13) holds the budget, LR lives in its state
   word as R8 to R12 do. The entry is `sub r13, max ; js partial`, the give-back `add r13, back`; the stubs load and
   store it with the map, and a slow-path call keeps it. The cost: LR's loads and stores.
4. **The budget in `r14` freed by one base pointer:** the register spike's variant 3 (`study/register-options-v3`,
   ac3db9ff0: the state copied into the context, `r15` the one base) with `r14` holding the budget in place of R12. The
   cost: the state's copy at each entry and exit.
5. **No give-back RMW:** the check at entry reads the budget without writing it (`cmp QWORD [r15 + budget], max ; jl
   partial`), and each exit takes its own cost off once (`sub QWORD [r15 + budget], cost`): one read-modify-write per
   block in place of up to two. A `cmp` of memory and a constant doesn't macro-fuse on Zen 4 (FAILED_APPROACHES.md, "a
   memory-form budget compare"): measured in cycles, not counted.

## Each variant first correct
Variants 3 to 5 pass `./x check` and feature 9's stop and resume tests, slicing, and the property test of feature 1;
their benchmarks' self-checks and window guest cycles equal today's.

## Measurement
- Instructions: `./x bench`'s counts (generated and Rust) for each.
- Cycles: the profile's `ab.py`, 5 interleaved rounds, the minimum, today twice for the A/A, all 20 benchmarks, the SMT
  share stated.
- Stops: feature 9's `steps` runner, a stop every 100 and every 1000 cycles, host instructions per stop and blocks
  compiled per stop. With them, the attribution per function (callgrind) of feature 1's rise in a stop's cost and in
  Rust's instructions of coremark's window (the diff read's leftover).
- The bytes per block and per boundary, beside the 64 bytes per boundary the boundary store reserves.

## The report
spikes/budget.md: for each variant the change per benchmark in cycles and instructions against the A/A, the stops'
cost, the code each needs, and the share of the bound each reaches. The study branches stay.
