# Feature 2: spike, the budget measured

Status: agreed by the human (2026-12-02), the design read's eleven findings folded in. Milestone:
[lean-code](README.md). A spike: throwaway code on study branches, a report, no product change.

## Goal
Measure what the budget costs on feature 1's code (b99684b41) and what each variant saves, in host instructions and in
cycles, so the human can decide whether one becomes a feature. Each block takes its max off the budget at entry (`sub
QWORD [r15 + budget], max ; js partial`), and an exit that costs less gives the rest back (`add QWORD [r15 + budget],
back`), block.rs `begin` and `give_back` ([feature 9](../vectors-and-speed/early-exits.md)).

## The evidence for a second look
The milestone vectors-and-speed decided "no register for the budget": a register needs as many instructions as memory.
FAILED_APPROACHES.md has two entries on it: the budget as a tail-call argument under Cranelift (+10.2 % on CoreMark, a
lesson of that backend; the own backend measured +0.1 % with it in `r15`), and pinned guest registers, where crc32 lost
5.6 % with the budget pinned beside four guest registers. Both took registers from the guest; variant 3 takes one and
puts that guest register in memory, variant 4 frees one without taking a guest register.

The profile's bound ([spikes/lean-code.md](spikes/lean-code.md#the-bounds)), no budget code on the base before feature 1,
12 benchmarks, 3 rounds: -8.7 % cycles for -7.2 % instructions. statemate (-17.9 % for -7.9 %) is beyond the 3-round
noise; huffbench and st lean the same way, edn and slre the other (edn +1.4 % for -4.7 %). The guess: each block's
read-modify-writes of one memory word form a chain through all blocks, which a register takes out of memory. The spike
settles it.

## Variants
All on b99684b41, each a study branch.
1. **Today,** run twice for the A/A.
1b. **Today with `[r15]`** in mod 00, no displacement, one byte shorter at each entry and give-back (the diff read's
   leftover).
2. **No budget code,** the bound: no check and no give-back. Not correct, and it charges nothing (lib.rs `charge`); run
   on all 20 benchmarks, none of which a deadline stops in its window, with each self-check's verdict reported.
3. **The budget in a host register taken from the map.** First, the profile counts the accesses of each mapped guest
   register in the 20 windows, as the register spike counted R8 to R12; the least used one gives up its host register.
   Its state word is not `reg_field`'s (R14 is at `lr`, not `r_offset(14)`, which is `other_sp`): the unmapped arms
   (emitter.rs:421-458, alu.rs:177-179) take a field per register. `MAP` and `MAP_FIELDS` lose it, `MapReg::new` rejects
   it, the stubs load and store the context's QWORD budget beside the map (stubs.rs:47-49, 92-94), and `change_budget`
   (block.rs:640-652) gets a register form. A slow-path call keeps it as it keeps the map.
4. **The budget in `r14`, freed by one base pointer:** the register spike's variant 3 (`study/register-options-v3`,
   ac3db9ff0), ported to b99684b41: it predates feature 9 and feature 1, so the port adds the state's copy-in after
   `holding()` (lib.rs:530-535) and copy-out before `I::stopped` (lib.rs:474-480), the stop and resume stubs, the
   budget's offset (native.rs:127-133), and the ISA's 53 uses of `r14`.
4c. **Control for 4:** the same port with `r14` holding R12, as ac3db9ff0 did. nsichneu ran 13.2 % faster there with no
   instruction removed, a layout effect; 4 against 4c is the register's own share.
5. **One read-modify-write per block:** the entry compares (`cmp QWORD [r15 + budget], max ; jl partial`) and each exit
   takes its own cost off. Its ceiling: only exits that give back do two today (block.rs:628-635); the profile counts
   their share of the exits first (feature 5's report: 3.35 M give-backs to 10.3 M entries over the whole runs), and
   variant 5 is dropped if under 20 %. To be correct: an entry past the check and at a boundary (lib.rs:383, 455;
   boundaries.rs:117) sets the budget as before the block, the charge becomes signed and saturates (`start` may be
   `i64::MAX`, lib.rs:453), and the Partial and Fault cold paths (block.rs:783-806) take what is charged, not the max.

6. **The budget in `r15`, the context reached through `rsp`** (the human, 2026-12-02, after the report; its design
   read's nine findings folded in, the large one agreed by the human):
   - **The code's stack:** one anonymous mapping of the engine (memmap2 `MmapOptions::new().len(n).stack().map_anon()`,
     held as `MmapRaw`), 2 MiB like a thread's default, its lowest page made `PROT_NONE` by `libc::mprotect`; the context
     lies above the stack's 16-aligned top and is built there in place (the indirect table filled with the miss entry), in
     place of today's `Box<Context>` (lib.rs:183, native.rs:96). Rust code that a slow path calls, a peripheral model
     too, runs on this stack; an overflow hits the guard page and kills the process with SIGSEGV (Rust's handler knows
     only its threads' guard pages), which the human accepts.
   - **The depth has one owner, `BlockOut`:** the ISA's raw `lea rsp` of the LDM stage (memory.rs:222, 251) becomes
     `BlockOut::stage` and `unstage`, so `BlockOut` knows the depth at every point it writes, and every cold path
     (`Cold::Load`, `Cold::Store`, `Cold::Fault`, the slow calls' `mov rdi, ...`) records the depth it was created at.
     A context access is `[rsp + d + depth]`. A crate-interface change.
   - **Each exit leaves at depth 0:** `Cold::Fault` does `lea rsp, [rsp + depth]` before its stores of the context and its
     exit, since the exit stub (stubs.rs:50) reaches `RSP` through `rsp`; today the stub's restore drops the stage. The
     exit stub stores `r15` into the budget's field before it restores the host's `rsp`. Translate's rule "the stack
     pointer as it found it at every exit, call, and access" (block.rs:148-163) and the SAFETY text (translate/mod.rs:
     536-538) become "rsp the context's base less the known depth".
   - **The stop routine and the resume stub** stay at depth 0: `pop QWORD [rsp + FLAGS]` computes its address after the
     increment, `push QWORD [rsp + FLAGS]` before the decrement (Intel SDM vol. 2B, POP, PUSH).
   - **Places:** the entry stub `write_entry` (stubs.rs:84-99), the exit stub (stubs.rs:50), the miss stub (stubs.rs:42-43),
     `exit_indirect`'s table (`[rsp + rcx + table]`, block.rs:707-709), `slow_call` (block.rs:751-777), every `[r15 + d]` of
     the ISA, `BlockOut::CONTEXT` (block.rs:528) and its reader examples/profile.rs:117, which reads `rsp`.
   - **8-bit displacements inside the stage:** the regions' host addresses come first in the context, so each offset plus
     64 stays at most 127; `the_offsets_are_the_fields` (native.rs:434) pins the order. The budget, which hot code no
     longer reads from the context, moves behind them.
   - `r15` holds the budget as variant 4's `r14` does: `sub r15, max ; js partial`; the entry stub loads it.

## Each variant first correct
Variants 1b and 3 to 6 pass `./x check`, feature 9's stop and resume tests, slicing, and feature 1's property test; their
benchmarks' self-checks and window guest cycles equal today's.

## Measurement
- Instructions: `./x bench`'s counts, generated and Rust.
- Cycles: the profile's `ab.py`, 5 interleaved rounds, the minimum, all 20 benchmarks, its SMT share per benchmark; a
  run above its limit is repeated. A delta counts only beyond that benchmark's A/A. Where cycles move more than
  instructions, `ab.py`'s `stli` and `fe` events go beside them, to test the chain guess.
- For variant 6, whose cost is bytes: the code's bytes, in all and per boundary (variant 4 is at 64.2), the context
  accesses with an 8-bit and a 32-bit displacement, and `fe` always.
- `stats().flushes` per variant, since bytes per boundary near the store's 64 (boundaries.rs:13).
- Stops: the longer-blocks spike's `steps` runner (spikes/longer-blocks/steps.rs) with its `__private` seams (`code_range`,
  `guest`, `stats`, `study`) from that branch, a stop every 100 and every 1000 cycles: host instructions and blocks
  compiled per stop. With it, the callgrind attribution per function of the rise from 00f1f0884 to 63156ae23 in a
  stop's cost and in coremark's Rust instructions (feature 1's diff read).

## Decisions (the human, 2026-12-02)
- The decision "no register for the budget" of vectors-and-speed is reopened for this spike: variants 3 and 4 are
  measured. Why: the bound's cycles fell more than its instructions.
- Variant 3 gives up the least used mapped guest register, counted first, not LR by default.
- The control 4c is in.
- After the report: variants 1b and 5 are dropped; variant 6 is measured beside 3 and 4 before the human chooses.
- Variant 6: `BlockOut` owns the stack's depth (`stage`, `unstage`), a crate-interface change; a stack overflow on the
  code's stack kills the process with SIGSEGV. Why: 2 MiB is a thread's default, and the models don't recurse deeply.

## The report
spikes/budget.md: for each variant the change per benchmark in cycles and instructions against the A/A, the stops'
cost, the flushes, the code each needs, and the share of the bound each reaches. The study branches stay.
