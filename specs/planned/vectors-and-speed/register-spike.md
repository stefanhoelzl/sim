# Feature 8: spike, the register options measured

Status: agreed by the human (2026-11-30); the design read's six findings folded in. Milestone:
[vectors-and-speed](README.md). A spike: throwaway code on a study branch, a report, no product change.

## Goal
Measure two ways to cut the cost of the guest registers R8 to R12, which live in the state and cost 4.1 % of the
generated code in loads and stores (feature 5's report), against today, in host instructions and in cycles. The
human decides from the report whether either becomes a feature.

## First: which register is busiest
overhead.py counts R8 to R12 as one class (overhead/results.txt). The spike splits the class by field and runs it on
all 20 window profiles; the table goes into the report, and variant 3 maps the busiest register (CoreMark's ten
hottest blocks alone give R9, R10, R8, R11, then R12).

## Variants
1. **Today**, the baseline.
2. **Memory operands:** the emitters of data processing, CMP/TST, and MOV use `[r14 + Rn]` as an instruction's operand
   where x86 allows one memory operand (`add esi, [r14 + R8]`, `add [r14 + R8], esi`), with no scratch copy; an
   access's base, a three-operand form whose destination differs from both sources, and two memory operands keep the
   copy.
3. **One base pointer, by a copy of the state in the context:** the context holds the state, copied in at `enter`
   and back at the exit (the R76 spike's layout, `[r15 + offset]`, spikes/direct.md:40-41), so `r14` is free and maps
   the busiest of R8 to R12. It changes the engine's stubs and offsets, `BlockOut::CONTEXT` and `STATE`, `MapReg`,
   the ISA's hard-coded `r15`, and `MAP` from 10 to 11 entries (the design read lists the lines). The other placement,
   `Core` holding the engine's context, changes `sim`'s public `Core` and goes to the human if variant 3 becomes a
   feature.
4. **Variants 2 and 3 combined:** 3 maps one register, 2 covers the other four.

## Each variant first correct
Every variant passes `./x check`, and its benchmarks' self-checks and window guest cycles match today's, before it is
measured; a faster but wrong variant counts for nothing.

## Measurement
- **Instructions:** overhead.py `collect` and `report` for each variant, so the per-class shares also show where
  removed loads reappear.
- **Cycles:** through `./x bench` (or its `core.measure`), which rejects loud and hot runs, in interleaved rounds
  (today, 2, 3, 2+3, today, ...) with their number fixed in advance; and an A/A pair, today against today, as the
  noise floor. The expected gain is at most about 4 % of instructions, so each delta is reported against that floor.
- The machine's load during the runs is stated (other workspaces run long jobs here).

## The report
specs/planned/vectors-and-speed/spikes/register-options.md: the per-register table; for each variant the change per
benchmark in instructions and in cycles, against the noise floor; the share of R8 to R12 accesses removed; the compile
cost per block (overhead.py's compiling phase); for variant 3 the cost of the state copy per entry; the code changed.
The branch `study/register-options` stays.
