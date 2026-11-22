# FP fast paths

Status: signed off, not built
Item: `A-fp-P4`
Crates: `sim-ir`, `sim-engine`, `sim-machine`, `sim-cortex-m`
Read first: [FP execution, NOCP, and stack limit](../architecture/fp-and-stack-limit.md),
[engine](../architecture/engine.md), [sim-engine](../../crates/sim-engine/README.md#slow-path-adapters)

Two optional speed-ups for floating-point instructions, built only when a measurement shows the need: floating-point
helpers take more than about 5 % of the host time of a firmware or benchmark. Both keep the Arm results exact. The
built path runs every rounding, comparison, and conversion as a soft-float helper; this design makes the helper call
cheaper (pure-function helpers) and, if that is not enough, skips the helper for the common case (guarded native
fast path).

```text
 FP instruction ──► Helper op ──► pure-function helper path ──► soft-float function
                        │              (no core, bus, or time)
                        └────────► guarded native fast path ──► host FP, if the guard holds
                                          │                      otherwise: helper path
                                          └─ guard: RN, IXC set, finite operands and result
```

## Concepts
- Pure-function helper: a helper declared per `HelperId` as `fn(&[u64]) -> u64`, with no core, no bus, and no time.
- Guard: the run-time check that decides, per operation, whether the host FP result equals the Arm result.
- Guard band: the margin above the smallest normal number that keeps the result clear of underflow and of the
  tininess-before-rounding boundary.

## How it works
Order: first the pure-function helper path. Then, only if the measurement still shows the need, the guarded native
fast path.

### Pure-function helper path
This is an engine change. The instruction set declares a pure function per `HelperId`. The JIT calls it directly
through the int-only adapter, and the interpreter calls it from its plan, with no `core_call`, no booking, and no
`Env`. This leaves about 100 to 250 Ir per operation and keeps exactness. It costs less to build than the native fast
path, so it is measured first.

### Guarded native fast path
The fast path covers VADD, VSUB, VMUL, VDIV, VSQRT, and the VMLA family. The guard requires all of these:
- `FPSCR.RMode` is round to nearest (RN).
- `FPSCR.IXC` is already set, so the inexact flag cannot change.
- All operands are finite, normal, or zero.
- The native result is finite, and `|r|` is above the smallest normal number by the guard band, so that no UFC or
  OFC can occur and the result is clear of the tininess-before-rounding boundary.

If any condition fails, the helper runs. Under these conditions, IEEE RN results are identical on every host and
equal the Arm result.

Blocks with such code hold F32 values, so the per-block adapter choice (see
[slow-path adapters](../../crates/sim-engine/README.md#slow-path-adapters)) picks the full adapters. The S registers stay in the register block
between blocks.

## Guarantees
- Both paths return the Arm result.

## Performance
- Trigger: FP helpers above about 5 % of host time of a firmware or benchmark.
- The pure-function helper path costs about 100 to 250 Ir per operation.

## Limits
- The fast path covers only the listed operations and only the RN rounding mode.
- When the guard fails, the operation runs the helper path.

## Steps
1. Pure-function helper path: moves its description to the `sim-ir` and `sim-engine` rustdoc and the built
   [FP design](../architecture/fp-and-stack-limit.md).
2. Guarded native fast path, only if step 1 does not remove the need: moves its description to the same places.

## Decisions
- Measure the pure-function helper path before the native fast path. Why: it is cheaper to build and keeps
  exactness.
- Use a run-time guard, not a static proof that flags are unread. Why: the proof needs whole-program knowledge,
  and the guard is local. It replaces the idea of skipping flags where they are provably unread.
- Build the fast path only after a measurement shows the need. Why: the design was accepted on the condition that a measurement shows the need first.
- Take the guard from QEMU's "hardfloat" path, with the Arm flush-to-zero and tininess rules added. Why: QEMU,
  Unicorn (QEMU 5.0 core), and Renode (tlib, a QEMU derivative) run Arm FP through softfloat with Arm settings
  (default NaN, NaN propagation order, tininess before rounding, flush-to-zero from `FPSCR`), and none of them uses
  native host FP for Arm guests in general. QEMU's fast path uses a per-operation predicate (`can_use_fpu`:
  round to nearest and the inexact flag already set) together with checks on operand and result classes to use host
  FP for f32 and f64 add, sub, mul, div, fma, and sqrt, and falls back to softfloat otherwise.
