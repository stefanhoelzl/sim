# Milestone: sim's wall time predicted

Status: in planning. On `main` at 6cc3431a4. The human decides each design note's public API and architecture choices.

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
| 1 | [sim's time predicted from the estimate](predicted-times.md), `--force` in place of `--all` | planned |
