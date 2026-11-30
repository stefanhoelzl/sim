# Feature 8: spike, the register options measured

Status: agreed by the human (2026-11-30); the design read next. Milestone: [vectors-and-speed](README.md). A spike: throwaway code on a study
branch, a report, no product change.

## Goal
Measure two ways to cut the cost of the guest registers R8 to R12, which live in the state and cost 4.1 % of the
generated code in loads and stores (feature 5's report), against today, in host instructions and in cycles. The
human decides from the report whether either becomes a feature.

## Variants
1. **Today**, the baseline: R8 to R12 loaded into a scratch register before a read and stored after a write.
2. **Memory operands:** the emitters use `[r14 + R8]` directly as an instruction's operand where x86 allows it (`add
   esi, [r14 + R8]`, `add [r14 + R8], esi`), with no scratch copy.
3. **One base pointer:** the engine's context placed next to the state, so `r14` reaches both and `r15` is free; `r15`
   maps one more guest register, the one of R8 to R12 the profile finds busiest.

## Measurement
- Host instructions per guest cycle in the bench window, on all 20 benchmarks (`./x bench`'s window, as feature 5
  measured).
- Cycles (`./x perf stat -e cycles:u`), CoreMark and aha-mont64 in detail, interleaved A/B runs, the median, on a
  quiet machine (the profile-performance skill).
- The report: per variant, the change per benchmark in both, and what each variant costs in code (lines changed, the
  engine's interface for variant 3).

## Where
A branch `study/register-options`, kept; the report in specs/planned/vectors-and-speed/spikes/register-options.md.

## Risks
- Cycles on a shared machine are noisy: the report states the machine's load and the spread of the runs.
