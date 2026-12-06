# Spike report: the baseline

Status: a spike's report for [feature 1](../spikes.md), measured on 123f4611a.

## Question
What `gen` costs today on the gdbstub oracle: its wall time for every class, and cases per second per class. The
milestone measures it again at its end.

## What was built
Only a timer: `crates/sim-vectors/src/parallel.rs` prints each class's wall time and cases (the generator's
`attempts`) to stderr. It is uncommitted in the spike's worktree. The run script is `scratch/baseline/run.sh`.

## Numbers
Commit 123f4611a with the timer. Both runs write byte-identical vector files: 218 classes (all but WFI), 64 638 cases,
64 311 vectors. A case is the Unicorn trace, one step on each oracle, and a second step on each where the vector's
PRIMASK or FAULTMASK reruns it, and the shrinking of a disagreement.

| Command | Wall time | Cases per second | Load average (16 cores, shared host) |
|---|---|---|---|
| `./x vectors gen --class all --root scratch/baseline/root-j14 --jobs 14` | 61.2 s | 1 056 | 14.5 before, 23.6 after |
| `./x vectors gen --class all --root scratch/baseline/root-j1 --jobs 1` | 211.2 s | 308 | 23.6 before, 16.3 after |

Per class, from the one-thread run (210.0 s summed over the classes), by the class's cases:

| Cases in the class | Classes | Cases | Seconds | Cases per second |
|---|---|---|---|---|
| under 150 | 72 | 6 630 | 24.7 | 269 |
| 150 to 399 | 112 | 32 034 | 89.8 | 357 |
| 400 to 799 | 21 | 12 090 | 40.6 | 298 |
| 800 and more | 13 | 13 884 | 55.0 | 252 |

The median class runs 421 cases per second; the slowest are PLD and PLDW register (70) and TST register (74, its
935 cases in 12.6 s), the fastest UDF (787). The four classes the other reports use:
`bx-bxns` 98 cases in 0.25 s, `ldr-immediate` 351 in 1.16 s, `add-register` 1 248 in 3.54 s, `undefined` 1 956 in
2.53 s. At 14 threads the longest class, `add-register`, takes 21.7 s.

## Verdict
The baseline for the milestone's end: 61 s for `gen --class all` at 14 threads and 211 s at one thread, 308 cases per
second on one thread. The host was shared and loaded (load average 14 to 24 on 16 cores): at 14 threads the same
class takes up to six times its one-thread time.

## Open points for the human
- The end of the milestone compares against these numbers on a host whose load is chance; a quiet host would make
  the two comparable.
