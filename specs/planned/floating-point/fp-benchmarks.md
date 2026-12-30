# Feature 6: the FP benchmarks on sim, and the soft float's share

Status: drafted (2026-12-30); its design read is next. Milestone: [floating point](README.md). Builds on features 0
([fpbench.md](fpbench.md)), 2b ([soft-float.md](soft-float.md)), and 3 ([fp-context.md](fp-context.md)).

Oracle tests: the lines of `bench/firmware/fpbench/expected.txt`, on which the competitors agree (feature 0).

## Goal
`fpbench` runs on sim as every other benchmark does, and a profile says what the soft float costs. From it the human
sets the target for the FP speed, and feature 7 takes its operations. Done when:
- the four kernels are in `./x bench`, the benchmark tests, `bench/numbers.toml`, and `./x bench-reference`;
- the numbers of every other benchmark stay as they are;
- the report gives, per kernel, the figures under [The report](#the-report);
- `./x gate` passes.

## Public API
None.

## How
- **The list:** `build.FPBENCH` goes to the end of `common.BENCHMARKS`. With it change the places that feature 0 left
  ([fpbench.md](fpbench.md#how)): `LISTS` in `tools/bench/test_expected.py`, the order's test and the test that no name
  is a benchmark yet in `tools/bench/test_membench.py`, the table `EXPECTED` in
  `crates/sim-model-bench/tests/benchmarks/list.rs`, and `reference.simulators_of`, which leaves Unicorn out of
  `fpbench-switch`.
- **The stored cycles** of the four in `crates/sim-model-bench/tests/benchmarks/cycles.rs` come from the first run,
  whose output the competitors' lines prove. The cycles themselves have no oracle: they are the cost table's.
- **The reference entries:** `./x bench-reference` for the four on every simulator that runs them, on a quiet machine.
  Its gates refuse a run on a loaded one.
- **The profile** takes tools that exist: the callgrind files that `./x bench` leaves in `target/bench/counts/`, whose
  functions name the soft float's (`softfloat::`), and `./x perf` for cycles. No new command, and no counter in the
  product.

## The report
`fp-benchmarks-report.md`, per kernel:
- the window's host instructions: the generated code's, the soft float's, and the rest of Rust's; and the soft float's
  share of the cycles by `./x perf`, since a count of instructions doesn't see a stall;
- the soft float's part by operation: how often it is called, its instructions per call, and its share of the window;
- what a native path could save at most per operation: its share less that of about 20 host instructions per call, an
  estimate of a guard and the SSE operation, marked as one;
- the real-time factor, and the wall time beside QEMU, QEMU `-icount`, Renode, and Unicorn;
- the operations whose share is above 5 %, the milestone's threshold ([native paths](README.md#native-paths)).

## Tests that decide "done"
- The benchmark tests of the four: the verdict, the stored cycles with the fast path on and off, and in slices.
- The tool tests of the lists.
- `bench/numbers.toml`: no line of another benchmark changes.

## Risks
- **The windows are long in host work:** about 4 M guest instructions with up to 73 % FP, at 89 to 664 host
  instructions per operation, are about 1 G, below `sigbench`'s 12 G but above every other benchmark's. The author gives
  what the four add to the time of `./x bench` and of the gate.
- **The speed line's median** of the gate gets four slow benchmarks. It is a report, not a limit.

## Mechanisms added, each with what it replaces
None.

## What it deletes
Feature 0's test that no `fpbench` name is a benchmark.
