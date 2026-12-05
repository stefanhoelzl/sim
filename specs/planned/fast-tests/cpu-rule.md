# Feature 6: the CPU limit per unit test

Status: agreed by the human (2026-12-05) after its Linux spike (worktree-agent-a28efbe2ff63fb24e, 484f3d73e): a
watchdog thread in each test binary, plain `cargo test`. The earlier wrapper-script design (branch
worktree-agent-a5fb0b3c63a157ffb) is replaced. Milestone: [fast-tests](README.md).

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
- **Per platform:** Linux reads `/proc/self/task/*/stat`; a limit signals the thread (`tgkill`), whose handler writes
  its own full name (`thread::current().name()`; `comm` keeps 15 bytes) and aborts, or the watchdog aborts with the
  `comm` after 1 s. The same handler names a test that aborts or faults (SIGABRT, SIGSEGV). Windows (`GetThreadTimes`)
  and macOS (`thread_info`) follow.
- **`unsafe` (the human, 2026-12-05):** a named exception in coding-guidelines.md "unsafe" for sim-test-support's
  watchdog: the signal handler and `tgkill`, `gettid`, `ctor` (`=1.0.13`, no default features); each block with its
  `// SAFETY:`, the handler async-signal-safe (no allocation). Wall time by `Instant`, under an `#[expect]` with its
  reason (test support, not simulated time).
- **The runner: plain `cargo test` (the human, 2026-12-05).** The spike: 41.5 s of CPU against nextest's 85 to 88 s
  for sim-vectors' and sim-isa-armv8m's tests, the watchdog +1.2 % at a 2 ms poll. nextest goes: the gate's unit,
  coverage (`cargo llvm-cov test`), and class runs, `./x check`, `./x mutants` (`--test-tool cargo`), the test classes
  by test target instead of nextest filters (tools/gate/workspace.py), and .config/nextest.toml, in both workspaces.
- **Shared state** a shared process shows, each fixed so the test holds in any process: `cli::tests_a`'s and
  `cli::tests`' scratch folders (`threads{i}`), one per test; `sim-engine` tests/unit
  `a_translator_costs_only_the_pages_it_uses`, which reads the whole process's resident memory.
- **Decided earlier, kept:** the props class goes from both workspaces (`sim-engine`'s tests/props become unit tests
  split by `test_each!`; the cargo profile `props` becomes `fuzz`); the tool tests join the gate (`./x test-tools`);
  testing.md states the rule; .claude/agents/reconciler.md:72 ("a sweep over many values is a property test") becomes
  one test per combination.

## The spike (Linux only, the human): done
The watchdog in sim-test-support, linked into sim-vectors' and sim-isa-armv8m's test binaries: libtest's thread names
under `cargo test` and nextest, and with `--test-threads=1`; the CPU read against a test of known cost (a busy loop of
200 and 400 ms); the overhead on a full test run; a deliberate 350 ms test failing with its full name (Linux keeps
only 15 bytes of a thread's name in `comm`: how the watchdog names the test); under coverage. It stops and reports.

## Public API
None: test support and the gate.

## Tests that decide "done"
A busy test over 300 ms fails with its name, one under passes; a test blocking past 30 s fails; the watchdog's
reading of a thread's CPU against a known loop; `./x gate` with every unit test under the limit.
