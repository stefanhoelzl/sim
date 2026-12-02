# Milestone: lean generated code

Status: started by the human (2026-12-01); feature 1 done, feature 2 next. On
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

Out of scope: the region checks, of which feature 1 changes one displacement (the bound is
[in the profile](spikes/lean-code.md#the-bounds); the [memory-access](../memory-access/README.md) milestone redesigns
that path).

## Features
| # | Feature | Status |
|---|---|---|
| 1 | [Less code for the same work](less-code.md): flags stored only where they are read, native shifts and `imul`, short encodings | done |
| 2 | The budget, after feature 1: a spike first, which measures what is left of the budget's cost and the ways to lower it, against the dead ends on the budget in [FAILED_APPROACHES.md](../../../FAILED_APPROACHES.md) | not started |

## Measured
Feature 1 (63156ae23): cycles over all 20 benchmarks -7.74 % (A/A +0.04 %), host instructions -2.78 %; aha-mont64 -38.3 %,
nsichneu -14.5 %, st -11.5 %, nettle-sha256 -11.1 %; no benchmark slower
([cycles.txt](spikes/lean-code/cycles.txt)). Boundaries with a span 5.2 % to 7.3 %, a stop's cost about +3 % (aha-mont64
+19 %), Rust's instructions in the bench window +6.2 % (coremark's stops, by the diff read). Design read twelve findings,
two of them defects of the prototype's flags; diff read two findings, fixed. `./x gate` 120 s. Agents' time,
2026-12-01 22:17 to 2026-12-02 (tools/session-timing.py): one author 2.0 h, the diff read 0.1 h.

The diff read's leftovers, for feature 2's spike or the human's backlog: dynasm's redundant REX and SIB bytes on dynamic
registers; the budget's `[r15 + 0]` as mod 00, a byte shorter; the boundary store's 64 bytes per boundary, which
nettle-sha256's 63.4 now nears; the stops' cost, attributed per function before feature 2 builds on it.

## Decisions
- One feature for the three prototypes of the profile (P1, P2, P4); the budget is looked at after it (the human,
  2026-12-01).
