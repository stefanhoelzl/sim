---
name: profile-performance
description: Profile the simulator for an optimization or a failed speed check of the gate - callgrind instruction counts through the gate's speed check first, then perf and interleaved A/B wall clock. Use when a performance target is missed, the gate says the simulator got slower, or an unused peripheral costs something.
---

# profile-performance

Instruction counts are deterministic, so they decide; cycles and wall clock are noisy and come last. The CoreMark
milestone rewrites profiling; until then the tools are the gate's speed check, `callgrind_annotate`, and `./x perf`.

## Steps
1. Reproduce with the gate's speed check: `./x gate --tier task --base <ref> --plan <plan>` measures callgrind
   instructions per iteration of each workload of the perf runners whose crates the change touches, against the
   committed baseline `tools/gate/perf-baseline.json` (2 % at most); `--tier feature` measures every runner of a
   touched workspace. The workspace data names the perf runners (`perf-runners`), and a runner's `--list` names its
   workloads. The summary is `target/gate-summary.txt`; the speed check's log and the directory of
   its callgrind files are in `target/gate-logs/`.
2. Read the deterministic counters the workload reports, where it has any, and compare them with the base. A
   counter jump usually names the cause.
3. For the call tree and inclusive costs, open the callgrind files with `callgrind_annotate --inclusive=yes <file>`.
   Run the same check in a worktree of the base and compare the two annotations function by function.
4. Where cycles matter more than instructions, use `./x perf`, with user-space events only (the `:u` suffix):
   - `./x perf stat -e instructions:u,cycles:u <bin> ARGS`;
   - `./x perf record -e cycles:u -o target/tmp/perf.data <bin> ARGS`;
   - `./x perf report -i target/tmp/perf.data --stdio`, or `./x perf annotate -i target/tmp/perf.data --stdio SYMBOL`.

   Use release or profile binaries with debug info.
5. Form a hypothesis, make the smallest change, and measure the counters and instruction counts again. Change one
   thing at a time.
6. Measure wall clock last: interleaved A/B runs against the base, the median, and runs made under high load
   repeated. The milestone tier of the gate runs this A/B on every runner and reports it.
7. Check that unused peripherals add no events and no MMIO cost.
8. Check that correctness is untouched: the tests pass, and two runs give the same results.

## Avoid
- Changing metric definitions, workloads, or limits to improve a number. An agreed slowdown updates the baseline with
  `./x perf-baseline` on the branch, after the human agrees, so it shows in the diff.
- Trading correctness for speed: skipping checks, dropping events.
- Optimizing without a measured hotspot.
- Optimizing for the benchmark firmware: a fix removes the cost for any firmware that has it.

## Output
```
WORKLOAD: <name>  TARGET: <value>
BEFORE -> AFTER: counters <key deltas>, instructions <delta %>, wall <median delta %>
CAUSE: <one line>   CHANGE: <one line>   DETERMINISM: ok or failed
```
