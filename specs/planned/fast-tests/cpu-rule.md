# Feature 6: the CPU limit per unit test

Status: in planning; rewritten with the human (2026-12-05) after features 12a and 12b: a watchdog thread in each test
binary, a Linux spike first. The earlier wrapper-script design (branch worktree-agent-a5fb0b3c63a157ffb) is replaced.
Milestone: [fast-tests](README.md).

## Goal
Every unit test is limited to 300 ms of its own CPU time, and to 30 s of wall time. Tests target under 100 ms; the
300 ms limit only avoids failures under load (the human). The measure doesn't depend on the host's load and works on
every platform the tooling supports. Done when a test over either limit fails with its name, the testing guidelines
say so, and `./x gate` passes.

## The change
- **A watchdog thread, no change to the tests (the human).** libtest has no per-test hook, but runs each test in a
  thread named after the test. The test-support crate starts one thread when a test binary loads (`ctor`); every few
  milliseconds it reads each thread's CPU time in the process, and aborts the process with the thread's name (the
  test) and its time where a test thread passes 300 ms of CPU or 30 s of wall time. Every test binary links the
  crate (one line per crate); plain `#[test]` stays. CPU a test spends in threads it starts itself isn't counted.
- **Per platform:** Linux reads `/proc/self/task/*/stat` and `comm`; Windows (`GetThreadTimes`) and macOS
  (`thread_info`) follow after the spike, each a few dozen lines.
- **The runner** is decided after the spike (the human: reopened, 2026-12-05): plain `cargo test` finds shared state
  between tests in one process, costs no process per test (about 11 ms of CPU each under nextest), and the watchdog
  gives the limits nextest's timeouts gave; nextest isolates a crash to its test. The watchdog works under both.
- **Shared state:** `cli::tests_a` and `cli::tests` scratch folders (`threads{i}`) collide when tests share a process;
  each test gets its own.
- **Decided earlier, kept:** the props class goes from both workspaces (`sim-engine`'s tests/props become unit tests
  split by `test_each!`; the cargo profile `props` becomes `fuzz`); the tool tests join the gate (`./x test-tools`);
  testing.md states the rule; .claude/agents/reconciler.md:72 ("a sweep over many values is a property test") becomes
  one test per combination.

## The spike, first (Linux only, the human)
The watchdog in sim-test-support, linked into sim-vectors' and sim-isa-armv8m's test binaries: libtest's thread names
under `cargo test` and nextest, and with `--test-threads=1`; the CPU read against a test of known cost (a busy loop of
200 and 400 ms); the overhead on a full test run; a deliberate 350 ms test failing with its full name (Linux keeps
only 15 bytes of a thread's name in `comm`: how the watchdog names the test); under coverage. It stops and reports.

## Public API
None: test support and the gate.

## Tests that decide "done"
A busy test over 300 ms fails with its name, one under passes; a test blocking past 30 s fails; the watchdog's
reading of a thread's CPU against a known loop; `./x gate` with every unit test under the limit.
