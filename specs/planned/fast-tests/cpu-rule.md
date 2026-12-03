# Feature 6: the 100 ms CPU rule in the gate

Status: agreed by the human (2026-12-03); the design read's ten findings folded in. Milestone: [fast-tests](README.md).
Lands last, after features 4, 5, and 7.

## Goal
`./x gate` runs every unit test once, under coverage, and fails a unit test whose own process used more than its
limit of CPU (100 ms on a quiet host); a unit test's process dies at 1 s of CPU; nextest's wall-time bound only
catches a test that blocks. The props class is gone from both workspaces: every test the gate runs is a unit test, a
compile test, or a benchmark test. Done when the gate does that, the testing guidelines state it, and `./x gate`
passes.

Today (tools/gate/gate.py:149-182): the `nextest` check runs the unit tests plain (`unit_filter`) and, in the full
gate, each test class (`props` in its cargo profile, `compile`); the `coverage` check runs the unit tests again under
`cargo llvm-cov nextest`. Both nextest configs kill a unit test at 10 s of wall time. Wall time follows the host's
load (a test of 0.36 s alone took 2.58 s in a full run); CPU time barely does (the spike's wrapper at a load of 40 to
45), and coverage adds about 6 % of CPU (measured on 606 tests).

## The change
- **The wrapper:** tools/gate/cpu-wrapper.sh, a nextest wrapper script (nextest 0.9.148, `experimental =
  ["wrapper-scripts"]`) on the unit tests only: its `[[profile.default.scripts]]` filter is the unit filter's
  expression (`not (binary(compile) | binary(benchmarks))` in the root workspace, as `workspace.unit_filter` derives
  it), so compile tests' rustc and the benchmarks are never limited. It sets `ulimit -c 0` and `ulimit -t 1` (SIGXCPU
  at 1 s; nextest shows the test with exit code 152), runs the test, and, only where `SIM_TEST_CPU_DIR` is set,
  appends the test's user plus system CPU (bash's `times`, written to a file, not a subshell) with
  `$NEXTEST_BINARY_ID` and `$NEXTEST_TEST_NAME` to a file in that directory.
- **The hang bound:** `slow-timeout` becomes 30 s of wall time: only a test that waits without using CPU reaches it.
- **One unit run, three steps:** in the full gate the `nextest` check runs only the compile tests. The `coverage`
  check builds first (`cargo llvm-cov nextest --no-run` with the unit filter), then samples the load, clears and sets
  `SIM_TEST_CPU_DIR` (an absolute directory under the workspace's target directory, one per check, removed with the
  failing-loudly rule of FAILED_APPROACHES), runs the unit tests, and lists them (`cargo nextest list` with the unit
  filter). `./x check` keeps its plain unit run, with the 1 s kill and no verdict.
- **The verdict,** whatever the run's exit code: every listed test needs a CPU line (one killed on the hang bound
  writes none and fails for it); a test over the limit fails, with its binary, name, and CPU, the slowest first. The
  limit is 100 ms x (1 + min(load / logical CPUs, 1)) (the human): the one-minute load of `psutil.getloadavg()` and
  `psutil.cpu_count()`, with psutil a pinned dependency of gate.py's inline script metadata (`# /// script`, which
  `uv run --script` installs; the human), sampled after the build and before the run, so neither the gate's build nor
  its own tests count (the human). This host has 8 cores of 2 hardware threads; a test that shares its core gets
  about half of it (feature 4's split tests: 40 to 45 ms quiet, 80 to 90 ms at a load of 10). The summary line prints
  the load and the limit.
- **The props class goes:** `workspace.TEST_CLASSES` keeps `compile`; the `props` nextest profiles,
  `CARGO_PROFILES`' entry, and the gate's props run go in both workspaces. `sim-engine`'s tests/props binary becomes
  tests/cuts, unit tests counted for coverage; a cut test over the limit in the debug coverage build splits by its cut
  schedule (`test_each!`). The root cargo profile `props` becomes `fuzz`, for `./x fuzz` only; hardware/fw's
  `[profile.props]` (Cargo.toml:105-112) goes. The `junit.path` lines and the stale `nextest_with_retry` comment
  (.config/nextest.toml:8) go.
- **The docs:** testing.md: "Unit test" gets the rule; "Property or differential test" goes (a differential check is
  a unit test per combination), and so do the props runs in "Unit tests" (:74-79) and its decisions (:203-205);
  `./x fuzz` stays. The milestone's goal line on property tests follows. FAILED_APPROACHES: the 10 s wall-time
  limit's failures under load.

## After the build (the human, 2026-12-03)
- **The tool tests join the gate:** a `tools` check runs `./x test-tools` (the Python tool tests of tools/gate,
  tools/bench, and tools/hw: 8.9 s of wall time, 1.9 s of CPU), as the gate did before the lean process; AGENTS.md's
  "run them when you change a tool" follows.
- **The 1 s kill** is a soft limit of 1 s under a hard one of 2 s (`ulimit -t 2; ulimit -S -t 1`): at the hard limit
  Linux sends SIGKILL, and only the soft one gives SIGXCPU and exit 152.
- **The coverage check's steps** run in `cargo llvm-cov show-env`'s environment on one set of instrumented binaries
  (clean, build, sample, run, list, verdict, report): `cargo llvm-cov nextest --no-run` is a report, not a build.
- **.claude/agents/reconciler.md:72** ("a sweep over many values is a property test") becomes one test per
  combination.

## Public API
None: the gate and its configs.

## Tests that decide "done"
- tools/gate tests on temporary data (a bug here passes a slow test silently): the verdict (101 ms fails at no load,
  100 ms passes, the limit at 8 of 16 CPUs is 150 ms and at 32 of 16 is 200 ms, a listed test without a line fails);
  the wrapper on a short busy loop (its line's fields and CPU) and on a 2 s loop (killed, exit 152).
- `./x gate` on the tip with every unit test under its limit.
