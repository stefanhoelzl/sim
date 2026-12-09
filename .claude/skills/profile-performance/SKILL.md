---
name: profile-performance
description: Profile the simulator for an optimization - callgrind instruction counts first, then perf and interleaved A/B wall clock. Use when a performance target is missed, a change looks slower, or an unused peripheral costs something.
---

# profile-performance

Instruction counts are deterministic, so they decide; cycles and wall clock are noisy and come last. `./x bench [REF]`
shows what changed per benchmark: the window's host instructions of the generated code and of Rust. The gate's speed
check compares the same numbers. The real-time factor `./x bench` prints (`~`) assumes time proportional to instructions;
it decides nothing. To find where the instructions go, the tools are `valgrind --tool=callgrind`, `callgrind_annotate`,
and `./x perf`.

## Steps
1. Reproduce with instruction counts: `./x bench REF` for a benchmark. Run another workload under
   `valgrind --tool=callgrind --smc-check=all --callgrind-out-file=target/tmp/cg.out <bin> ARGS`, in this tree and in a
   worktree of the base, and compare the instructions per iteration. `--smc-check=all` lets valgrind see the code the
   translator changes, which lies in a memory file.
2. Read the deterministic counters the workload reports, where it has any, and compare them with the base. A
   counter jump usually names the cause.
3. For the call tree and inclusive costs, open the callgrind files with `callgrind_annotate --inclusive=yes <file>`.
   Run the same check in a worktree of the base and compare the two annotations function by function.
4. Where cycles matter more than instructions, use `./x perf`, with user-space events only (the `:u` suffix):
   - `./x perf stat -e instructions:u,cycles:u <bin> ARGS`;
   - `./x perf record -e cycles:u -o target/tmp/perf.data <bin> ARGS`;
   - `./x perf report -i target/tmp/perf.data --stdio`, or `./x perf annotate -i target/tmp/perf.data --stdio SYMBOL`.

   Use release or profile binaries with debug info.

   Instruction counts can't see the host's micro-architecture. When runs of one binary split into fast and slow, or
   wall time moves while instructions don't, compare a fast run's counters with a slow run's: on AMD Zen 4
   `bp_de_redirect:u` (decoder redirects: stale branch targets), `op_cache_hit_miss.op_cache_miss:u`, and the
   mispredicts. Callgrind's branch model can't show these: it treats direct jumps as always predicted and runs the
   same way every time. Two causes found so far: the context's words far from the stack (memory-access feature 18) and
   a chained exit's jump retargeted after the host ran it (feature 19).
5. Form a hypothesis, make the smallest change, and measure the counters and instruction counts again. Change one
   thing at a time.
6. Measure wall clock last: interleaved A/B runs against the base, the median, and runs made under high load
   repeated.
7. Check that unused peripherals add no events and no MMIO cost.
8. Check that correctness is untouched: the tests pass, and two runs give the same results.

## Avoid
- Changing metric definitions, workloads, or limits to improve a number. An agreed slowdown goes to the human with its numbers.
- Trading correctness for speed: skipping checks, dropping events.
- Optimizing without a measured hotspot.
- Optimizing for the benchmark firmware: a fix removes the cost for any firmware that has it.

## Output
```
WORKLOAD: <name>  TARGET: <value>
BEFORE -> AFTER: counters <key deltas>, instructions <delta %>, wall <median delta %>
CAUSE: <one line>   CHANGE: <one line>   DETERMINISM: ok or failed
```
