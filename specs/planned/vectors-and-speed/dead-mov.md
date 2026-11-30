# Feature 11: no dead `mov` before an access

Status: agreed by the human (2026-11-30); the design read next. Milestone: [vectors-and-speed](README.md).

## Goal
Before a load or store, an emitter copies a guest register into `eax` (`mov eax, r32`) that the address's `lea eax,
[r32 + offset]` overwrites next: 2.2 % of the generated code in the bench window over all 20 benchmarks, 7.0 % on
nsichneu (feature 5's report, overhead/README.md, "access moves"). Done when no emitter writes a `mov` into a scratch
register that the next instruction overwrites, the report's "access moves" shrink by the dead share, and `./x gate`
passes with the speed check's counts lower (a new baseline, the change per benchmark in the milestone file).

## How
- Find where the pair comes from: `load` and `store` (crates/sim-isa-armv8m/src/translate/memory.rs:163-190) copy
  the address into `eax` unless it is there; the emitters that compute an address (`lea`) into a scratch other than
  `rax`, or take a copy with `owned` first, make the copy dead. The emitters compute the address into `eax` directly.
- No new mechanism: the emitters' choice of register, not a peephole pass.

## Public API
None.

## Tests that decide "done"
- A unit test that writes each load and store form's code and finds no `mov` into a register the next instruction
  overwrites.
- The ISA vectors, the stored benchmark cycles, and slicing unchanged.
- The speed check's counts lower; the new baseline written in this feature.

## Risks
- None beyond the emitters' register choice; the vectors check every load and store form.
