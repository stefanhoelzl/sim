# Milestone: lean generated code

Status: started by the human (2026-12-01); feature 1's note waits for the human after its design read. On
[vectors-and-speed](../vectors-and-speed/README.md), at a0f637b6e of its branch. The human decides each design note's
public API and architecture choices.

## Goal
The generated code of the translator does the guest's work with fewer host cycles, on the benchmarks where it is
nearest to QEMU first. The evidence is the [profile](spikes/lean-code.md): sim's cost per guest instruction is nearly
flat (1.3 to 2.4 host cycles, nsichneu 4.2), QEMU's is not (1.3 to 6.8, nsichneu 16.5), so the ratio to QEMU is low
where QEMU stays in its generated code.

Done when:
- feature 1's parts are built, no benchmark slower than its base by more than 3 % and its own A/A, with the cycles of all
  20 measured against the base;
- the budget's cost is measured on feature 1's code, its variants beside each other, and the human decides what is
  built;
- `./x gate` passes on the tip.

Out of scope: the region checks, of which feature 1 changes one displacement (the bound is [in the profile](spikes/lean-code.md#the-bounds); the
[memory-access](../memory-access/README.md) milestone redesigns that path).

## Features
| # | Feature | Status |
|---|---|---|
| 1 | [Less code for the same work](less-code.md): flags stored only where they are read, native shifts and `imul`, short encodings | the human's questions |
| 2 | The budget, after feature 1: a spike first, which measures what is left of the budget's cost and the ways to lower it, against the dead ends on the budget in [FAILED_APPROACHES.md](../../../FAILED_APPROACHES.md) | not started |

## Decisions
- One feature for the three prototypes of the profile (P1, P2, P4); the budget is looked at after it (the human,
  2026-12-01).
