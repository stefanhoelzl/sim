---
name: profile-performance
description: Profile the simulator for an optimization or a failed speed statement of the gate - deterministic internal counters and callgrind instruction counts first, then perf and interleaved A/B wall clock. Use when a performance target is missed, the gate says the simulator got slower, or an unused peripheral costs something.
---

# profile-performance

Read first: [the manual](../../../legacy/tools/bench/README.md), for the workloads and tools.

## Steps
1. Reproduce on the workload that failed, through `./x env <cmd>`. The runners' `--list` names the workloads.
2. Read the internal counters first, because they are deterministic: blocks compiled, compile time, exits by reason,
   indirect-cache hit rate, events, MMIO calls, slow-path accesses, invalidations. Compare with main. A counter jump
   usually names the cause.
3. Take host instruction counts with `legacy/tools/gate/cgprofile_legacy.py <workload>... [--prof release] [--top N]`
   in `./x env`: `./x profile` moved there with legacy, until CoreMark rewrites profiling. It runs callgrind at two
   iteration counts and reports cost per iteration, in buckets that add up to the total. Run it on main and on the branch
   with `--tag`, and compare the buckets. Options:
   - `--events-per-iter K` gives the cost per event;
   - `--rules FILE` splits out your own pieces;
   - `--config production|compile-first|interpret-only [--lockstep L]` picks the configuration;
   - `--test <name>[:<filter>]` profiles a test binary.

   If the tool lacks something, add it to the tool, not to a throwaway script.
4. For the call tree and inclusive costs, open `target/profile/<tag>/*.cg` with `callgrind_annotate`.
5. Where cycles matter more than instructions, use `./x perf`, with user-space events only (the `:u` suffix):
   - `./x perf stat -e instructions:u,cycles:u <bin> ARGS`;
   - `./x perf record -e cycles:u -o target/tmp/perf.data <bin> ARGS`;
   - `./x perf report -i target/tmp/perf.data --stdio`, or `./x perf annotate -i target/tmp/perf.data --stdio SYMBOL`.

   Use release or profile binaries with debug info. Perf counts are noisy, so decide by instruction counts or interleaved
   A/B.
6. Form a hypothesis, make the smallest change, and measure counters and instruction counts again. Change one thing at a
   time.
7. Measure wall clock last: interleaved A/B runs against main, take the median, and repeat runs made under high load.
8. Check that unused peripherals add no events and no MMIO cost.
9. Check that correctness is untouched: the tests pass, and two runs give the same hashes.

## Avoid
- Changing metric definitions, benchmarks, or limits to improve a number. An agreed slowdown updates the baseline file on
  the branch, after the human agrees.
- Trading correctness for speed: skipping checks, dropping events.
- Optimizing without a measured hotspot.
- Optimizing for the benchmark firmware: a fix removes the cost for any firmware that has it.

## Output
```
WORKLOAD: <name>  TARGET: <value>
BEFORE -> AFTER: counters <key deltas>, instructions <delta %>, wall <median delta %>
CAUSE: <one line>   CHANGE: <one line>   DETERMINISM: ok or failed
```
