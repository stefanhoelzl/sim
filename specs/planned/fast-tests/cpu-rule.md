# Feature 6: the CPU limit per unit test

Status: done (gate passed on 1290681e3). Agreed by the human (2026-12-05) after its Linux spike
(worktree-agent-a28efbe2ff63fb24e, 484f3d73e) and its design read: a watchdog thread in each unit-test binary, nextest
in the gate, plain `cargo test` in `./x check`. The earlier wrapper-script design (worktree-agent-a5fb0b3c63a157ffb)
is replaced. Milestone: [fast-tests](README.md).

## Goal
Every unit test is limited to 300 ms of its thread's CPU and 30 s of wall time; tests target under 100 ms, and the
300 ms limit only avoids failures under load (the human). Done when a test over a limit fails with its name, every
unit-test binary of both workspaces runs the watchdog (the gate fails one that doesn't), nextest is gone, the docs
say so, and `./x gate` passes.

## The change
- **The watchdog** (sim-test-support, Linux): a `ctor` (`=1.0.13`, `features = ["std"]`) starts one thread per test
  binary; every 2 ms it reads `/proc/self/task/*/stat`. libtest runs each test on a thread named after it (the
  spike: under `cargo test` and `--test-threads=1`). A thread past 300 ms of CPU or 30 s of wall time gets
  `tgkill(SIGRTMIN)`; the handler writes its name with `libc::write(2, ..)` (the name read through `Thread::name`
  of the handle std made for a thread it spawned, which allocates nothing) and aborts; without an answer in 1 s the
  watchdog aborts with `comm` (15 bytes). Every thread but the main one and the watchdog is held to the limits
  under its own name: a test's worker threads (sim-vectors parallel.rs:40, qemu/tests.rs:27) included. Crashes keep
  std's own messages (panics, stack overflow); no SIGABRT or SIGSEGV handler.
- **The watch step is pure:** a function of the threads' readings and the limits returns the thread to stop; unit
  tests cover it with injected readings. One test re-runs its own binary on an ignored test of 350 ms and checks the
  abort and the full name on stderr; the abort path's lines leave no profraw, a Limits entry in testing.md.
- **Every binary, checked:** each unit-test target links the crate (`use sim_test_support as _;`, one line per test
  target; hardware/fw's host crates take it as a path dependency). Where `SIM_WATCHDOG_MARKS` names a directory, the
  watchdog writes its binary's name there; the gate lists the test executables it ran (`--message-format json`) and
  fails one without a mark. Compile (trybuild) and bench binaries don't link it; each runs under a wall bound of the
  gate's own (180 s, as nextest's today).
- **Other platforms (the human):** on a host other than Linux the watchdog prints once that the limits aren't
  enforced; the gate runs on Linux. Backlog `B-watchdog-platforms`: Windows (`GetThreadTimes`) and macOS
  (`thread_info`).
- **`unsafe` (the human):** a named exception in coding-guidelines.md "unsafe": the watchdog's handler, `tgkill`,
  `gettid`, `write`, and `ctor`; each block with its `// SAFETY:`; the section's "no other `unsafe`" sentence of
  sim-test-support follows; its sanitizer run is ThreadSanitizer on the watch thread's test. `Instant` for the wall
  bound under an `#[expect]` with its reason.
- **Plain `cargo test` (the human):** nextest goes from tools/gate (gate.py's unit, coverage as `cargo llvm-cov test`,
  and class runs; workspace.py's classes by test target instead of filtersets; mutants.py as `--test-tool cargo`
  with `-- --test-threads=N`), `./x check`, `x`'s NATIVE_TOOLS, env/versions.toml:69-71, env/Containerfile:24-29,
  env/README.md:18, .config/nextest.toml in both workspaces, Cargo.toml:122-123, the compile tests' headers
  (crates/sim and sim-isa-armv8m tests/compile/main.rs:1, hardware/fw's two, fw-core build_id.rs:16), AGENTS.md:63,
  specs/process/README.md:96 and :103, testing.md:58-68, implement-peripheral's SKILL.md:25, sim-engine
  tests/unit/main.rs:690, the Vale vocabulary, and FAILED_APPROACHES.md:188, :203-205 (trybuild's lock covers one
  process: one compile binary), :218, :258, :860, each rewritten or marked superseded.
- **Shared state a process shows,** fixed: `cli::tests_a`'s and `cli::tests`' scratch folders, one per test;
  `a_translator_costs_only_the_pages_it_uses` (sim-engine tests/unit/main.rs:681-701) measures the resident pages of
  the translator's own mapping, not the process's; counting-allocator.md:69-72's one-process assumption follows.
- **Kept:** the props class goes from both workspaces (tests/props become unit tests by `test_each!`; the profile
  `props` becomes `fuzz`); the tool tests join the gate; reconciler.md:72 becomes one test per combination.

## Risks
An abort ends its binary: a run shows the first test over a limit only. The gate's wall time under `cargo test` (one
binary after another) is measured before the switch and reported.

## Tests that decide "done"
The watch step's unit tests (300 ms fails, 299 passes, 30 s, the main and watchdog threads skipped); the re-run test;
the mark check fails a binary without the watchdog; `./x gate`, no unit test over its limit.

## Decisions while building (the human, 2026-12-05)
- **The gate keeps nextest; `./x check` runs plain `cargo test`** (replacing "plain `cargo test`" above). Under
  `cargo test` a binary's test threads share its coverage counters, which inflates each thread's CPU (`top_a`: 20 ms
  alone, over 300 ms in the parallel coverage run); nextest's process per test doesn't. The gate runs the unit tests
  once, under coverage (`cargo llvm-cov nextest`), with the watchdog's limits; `./x check`'s plain run keeps finding
  state shared within a process. The watchdog, the marks, the shared-state fixes, and the props class's removal stay.
- Tests over 300 ms under coverage are split by `test_each!`; the lead allows it for tests of other authors (only how
  a test is built changes).
- **`coverage-exempt-files` (the human):** a gate key that leaves one file out of the coverage check, because an
  aborting process writes no profile; it holds only the watchdog's system calls (the handler's entry, the `write` of
  a prepared message, the abort): the message, the name's choice, and the formatting are pure functions covered by
  unit tests. Stable Rust can't exclude single statements (`#[coverage(off)]` is unstable). testing.md's Limits
  names it.
- The pages test reads the translator's own mappings through crate interfaces of sim-engine (`#[doc(hidden)]`
  `__private::cache_range` beside `code_range` and `code_stack`), not public API (the lead, after the diff read).
