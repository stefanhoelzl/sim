# Feature 6: the flags across a clobbering scope in a register

Status: draft, before its design read. Milestone: [lean-code](README.md). Before feature 4 (the human, 2026-12-02).

## Goal
A guest flag that lives across host code which destroys EFLAGS goes through memory: `clobber` (translate/flags.rs)
stores it with `setcc BYTE [r14 + flag]`, and its reader loads it back (`cmp BYTE [r14 + C], 1 ; cmc` before an `adc`,
flags.rs `carry_in`). In aha-mont64's add-with-carry loop (`adds` ... `orr` ... `adc`) that round trip sits on the
critical path. Feature 4 (the budget in `r15`) makes it show: aha-mont64 +6.2 % against an A/A of -0.1 %, 10 rounds at
load 3 (scratchpad of feature 4's first step, to be copied into spikes/), while the budget's memory chain had paced the
loop. The milestone vectors-and-speed parked the same item: the flag stores around a clobbering scope, 3.3 % of the
generated code, waited for a cheap way to save and restore them. Done when such a flag stays in a host register across
the scope where one is free, aha-mont64 is measured with feature 4's code on top within the done limit (3 % and its
A/A against the base before feature 4), no benchmark slower than its base by more than 3 % and its A/A, and `./x gate`
passes.

## First: a spike in the feature
The author measures on feature 1's code (b99684b41) with feature 4's study code on top (`study/budget-6`) and without:
- **a. today:** the store and the reload.
- **b. `lahf` and `sahf`:** CF, ZF, SF in `ah` across the scope, where rax is free; OF, if kept, by `seto` into a free byte
  register and `add r8, 0x7F` after it. `sahf` writes CF, ZF, SF, PF, AF from `ah`.
- **c. one flag in a free scratch:** `setc r8` (or the flag the scope keeps) before, and `bt r32, 0` after for CF, or
  `test r8, r8` for Z; for CF in the inverted sense, `cmp r8, 1`.
- Which scratch registers are free at each clobbering scope: the scopes (53 sites of `clobbers_flags` and the like in the
  descriptions) use rax, rcx, and rdx as their own; the count per site and per executed scope decides b against c.
FAILED_APPROACHES.md rejects `lahf` and `seto` for packing all four flags into one stored word (more instructions per
store, rax clobbered); this keeps a flag in a register for the length of one scope and stores nothing.

The author reports the variants' cycles on all 20 with the A/A (feature 1's `ab.py`), with and without feature 4's study
code, and builds the one that keeps aha-mont64 within the limit with feature 4 at least cost; if none does, the author
stops and reports, and the human decides.

## How (for the variant built)
- The tracker gets a place for a flag held in a register across a scope (`Loc::Reg` with its register and sense), set by
  `clobber` instead of a store where the flag is in `keep` and a register is free, and read by `carry_in`, `carry_into`,
  `jump_unless`, and `store_flag` like `Host`. At an access, an exit, a join, or the block's end, the flag goes to its word
  as today (`store_all`).
- A boundary inside such a scope: the flag is in neither EFLAGS nor its word; the boundary's word gets a place for it, or
  the boundary's span counts it, as a dropped flag does (feature 1), whichever the spike shows cheaper for stops.

## Public API
None.

## Tests that decide "done"
- Oracle tests unchanged: the ISA vectors, the stored cycles, slicing, feature 9's stop and resume tests, feature 1's
  property test (its generator gains logic and shift instructions without flags between a setter and an ADC, SBC, or
  conditional), and the benchmarks' self-checks.
- Unit tests: `adds; orr; adc` holds C in a register, stores no flag, and loads none; a scope with no free register stores
  as today; a stop at each boundary inside such a scope equals the cap-1 run.
- Cycles A/B on all 20 as feature 1's; aha-mont64 with feature 4's study code on top, 10 rounds.

## Risks
- Free registers are few; the share of scopes that find one decides the gain.
- `sahf` and `lahf` are one micro-op on Zen 4 by the vendor's tables, not measured here.
