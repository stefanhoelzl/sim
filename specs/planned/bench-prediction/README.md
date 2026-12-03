# Milestone: sim's wall time predicted

Status: done, merged into main (the human, 2026-12-03); feature 1 done. On `main` at 6cc3431a4. The human decides each design note's public API and architecture choices.

Replaced (the human, 2026-12-03): `./x bench` counts instructions and nothing else, and `./x bench-reference` only
measures ([bench-tools.md](../vectors-and-speed/bench-tools.md#changed-after-the-feature)). Why: 0 failed forwardings on
every benchmark, the estimate a constant times the generated instructions and blind to Rust, its wall-time prediction
18.1 points off in the mean.

## Goal
Almost every change to sim makes all 20 of its `./x bench-reference` entries stale. Measuring them again takes a quiet
machine and minutes, while the rivals' entries stay valid. `./x bench` already holds a deterministic estimate per
benchmark. Fitted against measured cycles, it misses by 1.1 to 1.7 points per benchmark in the mean
([the spike](../vectors-and-speed/spikes/bench-estimate.md)), below the 5 to 10 % that `./x bench-reference` states
as its own precision.

Done when `./x bench-reference` shows sim's time predicted from the estimate where only sim changed, measures sim only
with `--force` or where nothing predicts it, and `./x gate` passes.

## Features
| # | Feature | Status |
|---|---|---|
| 1 | [sim's time predicted from the estimate](predicted-times.md), `--force` in place of `--all` | done |

## Measured
Feature 1: sim's 20 entries measured again on a quiet machine (load1 1.3 to 3.4, A/A within 1 % but minver -11 % and
nsichneu -4.5 %) against a54f8e006's: predicted 0 to -20 %, measured -9 to -45 %, a mean error of 18.1 points; 10.6 in
host cycles, the clock 4199 MHz then and 4639 MHz now. The error is lean-code's cycle work (aha-mont64 -41 % measured,
-20 % predicted); the benchmarks it barely changed are within 1 to 6 points. A clock difference of 10 % between sessions
moves the rivals' ratios as much. Design read seven findings, folded in; diff read two, fixed. `./x gate` 341 s.
Agents' time, 2026-12-03 13:43 to 15:00 (tools/session-timing.py): the lead 0.8 h, one author 0.4 h, two reads 0.1 h.
