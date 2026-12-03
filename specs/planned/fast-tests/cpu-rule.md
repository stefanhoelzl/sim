# Feature 6: the 100 ms CPU rule in the gate

Status: in planning. Milestone: [fast-tests](README.md). Lands last, after features 4, 5, and 7.

## Goal
`./x gate` runs every unit test once, under coverage, and fails a unit test whose own process used more than 100 ms of
CPU; a test process dies at 1 s of CPU; nextest's wall-time bound only catches a test that blocks. The props class
is gone from both workspaces, and every test the gate runs is a unit test or a compile test. Done when the gate does
that, the testing guidelines state it, and `./x gate` passes.

Today (tools/gate/gate.py:149-182): the `nextest` check runs the unit tests plain (`unit_filter`) and, in the full
gate, each test class (`props` in its cargo profile, `compile`); the `coverage` check runs the unit tests again under
`cargo llvm-cov nextest`. .config/nextest.toml (and hardware/fw/.config/nextest.toml) kill a unit test at 10 s of
wall time. Wall time follows the host's load (a test of 0.36 s alone took 2.58 s in a full run); CPU time barely does
(the spike's wrapper at a load of 40 to 45; coverage adds about 6 % of CPU, measured on 606 tests).

## The change
- **The wrapper:** tools/gate/cpu-wrapper.sh, a nextest wrapper script (nextest 0.9.148, `experimental =
  ["wrapper-scripts"]`, `[scripts.wrapper.cpu]`, a `[[profile.default.scripts]]` entry with `filter = "all()"` and
  `run-wrapper = "cpu"`, in both workspaces' nextest configs): `ulimit -t 1` (SIGXCPU at 1 s of CPU), runs the test,
  and writes its user plus system CPU (bash's `times`, into a file, not a subshell) to
  `target/nextest-cpu/$NEXTEST_RUN_ID/` as one line per test (`$NEXTEST_BINARY_ID`, `$NEXTEST_TEST_NAME`). As the
  spike was. The kill holds in `./x check` and in the gate.
- **The hang bound:** `slow-timeout` becomes 30 s of wall time: only a test that waits without using CPU reaches it.
- **One unit run:** in the full gate the `nextest` check runs only the compile tests; the unit tests run once, in
  the `coverage` check. `./x check` keeps its plain unit run.
- **The verdict:** after the coverage run, gate.py reads the run's CPU lines and fails the check with each test over
  the limit (its binary, name, and CPU), the slowest first. The limit scales with the host's load (the human): 100 ms
  x (1 + min(load / logical CPUs, 1)), the load the higher of `psutil.getloadavg()`'s one-minute value at the start
  and at the end of the unit run, the CPUs `psutil.cpu_count()` (psutil is in env/python-requirements.lock; no
  `/proc` read of our own, the human). So 100 ms on a quiet host and up to 200 ms on a saturated one: this host has 8
  cores of 2 hardware threads, and a test sharing its core gets about half of it (feature 4's split tests: 40 to 45 ms
  quiet, 80 to 90 ms at a load of 10). The summary line prints the load and the limit used.
- **The props class goes:** `workspace.TEST_CLASSES` keeps `compile`; the `props` nextest profiles, `CARGO_PROFILES`'
  entry, and the gate's props run go. `sim-engine`'s tests/props binary becomes tests/cuts, unit tests counted for
  coverage; a cut test over 100 ms in the debug coverage build splits by its cut schedule (`test_each!`). The cargo
  profile `props` becomes `fuzz`, for `./x fuzz` only.
- **The docs:** testing.md's "Unit test" gets the rule (100 ms of CPU in its own process, under coverage; killed at
  1 s); "Property or differential test" goes, a differential check being a unit test per combination; `./x fuzz`
  stays. tooling-guidelines and FAILED_APPROACHES: the 10 s wall-time limit's failures under load.

## Public API
None: the gate and its configs.

## Tests that decide "done"
- tools/gate tests (a tool bug would pass a slow test silently): the verdict on a written CPU file (a test at 101 ms
  fails at no load, at 100 ms passes, the limit at a load of 8 of 16 CPUs is 150 ms and at 32 of 16 is 200 ms, a missing line fails), on temporary data.
- A test that burns 2 s of CPU dies with its name; one that sleeps 31 s fails on the hang bound (both run once by
  hand, not committed).
- `./x gate` on the tip with every test under the rule.
