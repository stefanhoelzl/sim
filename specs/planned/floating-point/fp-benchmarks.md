# Feature 6: the FP benchmarks on sim, and the soft float's share

Status: built (2026-12-30; [report](fp-benchmarks-report.md)). Milestone:
[floating point](README.md). Builds on features 0 ([fpbench.md](fpbench.md)), 2b ([soft-float.md](soft-float.md)), and
3 ([fp-context.md](fp-context.md)).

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
  ([fpbench.md](fpbench.md#how)): `LISTS` in `tools/bench/test_expected.py`, in `tools/bench/test_membench.py` the
  order's test, `SigbenchTest`'s that `sigbench` is last, and the test that no name is a benchmark yet, the table
  `EXPECTED` in `crates/sim-model-bench/tests/benchmarks/list.rs`, and `reference.simulators_of`, which leaves Unicorn
  out of `fpbench-switch`.
- **The stored cycles** of the four in `crates/sim-model-bench/tests/benchmarks/cycles.rs` come from the first run,
  whose output the competitors' lines prove. The cycles themselves have no oracle: they are the cost table's.
- **The reference entries:** `./x bench-reference --benchmark` with the four names, 19 runs, on a quiet machine. Its
  gates refuse a run on a loaded one. Without the names it would also run sim's 69 entries, which features 1 to 3 made
  stale.
- **The profile by instructions:** the callgrind files that `./x bench` leaves in `target/bench/counts/`. An operation's
  figure is the inclusive count of its `extern "C"` entry (`callgrind_annotate --inclusive=yes`), since the entries
  share `fp_round` and others; its calls are those of the window, from the generated code's callers.
- **The profile by host time:** `./x perf` with AMD's IBS (`ibs_op/swfilt=1/u`), on the competitor build's ELF files for
  `sim`, which run 0.1 to 3.4 s. Not `cycles:u`: its samples land behind the instruction that took the time, and it
  gave the generated code 4.8 % where callgrind counts 16 % (the design read's measurement). The split by micro-ops
  (`cnt_ctl=1`) is checked against callgrind's first.
- **No new command,** and no counter in the product.

## The report
`fp-benchmarks-report.md` holds its own numbers, since feature 7 makes the entries of sim stale. Per kernel:
- the window's host instructions, and its host time by IBS: the generated code's, the soft float's, the rest of Rust's;
- per group of operations that one native path would serve, such as VFMA with VFMS, VMUL with VNMUL, and VADD with VSUB:
  the calls, the instructions per call with the call's own, about 20 in the generated code, and the share of the window
  by instructions and by host time. **The share of host time decides** near the milestone's 5 %
  ([native paths](README.md#native-paths));
- the window and the real-time factor as they would be with each group above 5 % native, at an estimated 20 host
  instructions for a guard and the SSE operation, marked as an estimate;
- the real-time factor today, and the wall time beside QEMU, QEMU `-icount`, Renode, and Unicorn.

## Tests that decide "done"
- The benchmark tests of the four: the verdict, the stored cycles with the fast path on and off, and in slices.
- The tool tests of the lists.
- `bench/numbers.toml`: no line of another benchmark changes.

## Risks
- **The windows** are 185 M to 569 M host instructions, 1.58 G in all, and a callgrind run takes 1 to 2 s (the design
  read measured them). They fit every limit of the tests, the gate, and `./x bench-reference`.
- **A host without IBS** can't repeat the profile by host time. The report names the CPU.
- **The speed line's median** of the gate gets four slow benchmarks. It is a report, not a limit.

## Mechanisms added, each with what it replaces
None.

## What it deletes
Feature 0's test that no `fpbench` name is a benchmark. The texts that become false change with it:
`specs/architecture/benchmarks.md` (`fpbench`, the list, and what Unicorn runs), the docs of `FpbenchTest`, of
`cycles.rs` and `main.rs` in `crates/sim-model-bench/tests/benchmarks/`, and of `simulators_of`.
