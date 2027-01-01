# Testing

Crates: every crate of the workspace
Read first: [coding guidelines](coding-guidelines.md), [the gate](../process/README.md#the-gate)

The test concept: five layers, from one Rust function to whole firmware images and system properties, each with
the oracle that decides what's right. Each kind of part has its own way in: an instruction set and a core have
tests by instruction vectors recorded on the silicon, an STM32U575, a peripheral model by the requirement tests of
its spec, a board by firmware runs, and the engine configurations by comparing the guest's behavior with the
reference configuration. Adding a core, a peripheral, or a board adds tests in its layer; the concept stays the
same. The tests belong to the development harness, not to the product.

```text
 layer                what runs                              oracle                     in ./x gate
 ─────────────────────────────────────────────────────────────────────────────────────────────
 unit tests           Rust tests per module, compile         the test's own assertions  yes
                      tests, doctests
 ISA tests            one instruction from a given state     the STM32U575, recorded    yes
                      (stored vectors, replayed)             by the hardware oracle
 model tests          core and machine tests                 the manual's               yes
                                                             pseudocode
                      register stimulus on one peripheral    the requirement spec       yes
                      model, no firmware, exact timing
 firmware tests       corpus images on a board binary        the image's pass criteria  first board
                      the core vendor's validation suite     the suite's report         later
                      test firmware's output                 QEMU's golden outputs      later
 system tests         every test firmware in every engine    the reference              yes
                      configuration, split runs, snapshots;  configuration; the bench   speed too
                                                             numbers

 ISA vector plan ──► inputs ──► record on the board (./x hw) ──► results ──► expect ──► expected outcomes
                                                                                            ──► replayed by the tests
```

A check marked "later" in the table joins the gate with the first code it checks.

## Concepts
- **Test layers**: the five layers of the table, unit tests, ISA tests, model tests, firmware tests, and system
  tests, each a kind of test with its own oracle.
- **Oracle**: another implementation, or the hardware, whose result decides whether the simulator's result is right.
- **ISA vector**: one instruction run from a given state with the outcome the STM32U575 gave.
- **Test machine**: a machine with a test core in place of a CPU, fake time, and recorded outputs, which runs a
  model without firmware.
- **Requirement test**: a model test named after its requirement ID that drives one model through its registers on
  a test machine.
- **Corpus**: the pinned upstream firmware suites in `corpus/suites.toml`, built in the pinned environment.
- **Reference configuration**: the engine configuration the tests compare every other engine configuration with.
- **Determinism**: the same firmware and the same host inputs give the same run, observation for observation.

- **Unit test**: small and fast, one rule each; next to the code (`#[cfg(test)]`) or in a crate's `tests/`. A unit
  test targets under 100 ms of CPU and never takes 300 ms of its thread's CPU or 30 s of wall time: the watchdog
  aborts its binary (see [Unit tests](#unit-tests)). A check of many systematic cases, an evaluator-against-JIT diff,
  or an edge sweep is unit tests too, one per case or combination (`test_each!`), the same cases on every run: no
  random seed. Only unit tests count for coverage. ISA vector replays count as unit tests.
- **Compile test**: a compile-time rule (macro misuse, const asserts) checked by compiling: trybuild UI tests and
  fixture builds in the crate's `tests/compile/` binary, the test target `compile`, which is `test = false`, so that
  `cargo test` runs it only by name (`--test compile`). Not counted for coverage.
- **Benchmark test**: every benchmark of `./x bench` (CoreMark, the Embench kernels, `membench`, `irqbench`,
  `sigbench`, `dmabench`) run to its end on the bench machine, an entry of one list, `bench/numbers.toml`'s `[elfs]`,
  checked by one pattern: its own verdict, its stored cycles at its triggers and its end, with the fast path on and
  off, and split into slices, ending as one run ([the benchmark tests](benchmarks.md#the-benchmark-tests)). It lives in
  `sim-model-bench`'s `tests/benchmarks/` binary beside the tests of a mechanism on test firmware: the class `bench`,
  the test target `benchmarks`, `test = false` like the compile tests. A class only of the workspaces whose gate data
  sets `bench`; the gate runs it in the `release` profile on the ELF files of `tools/bench/build.py`. Not counted for
  coverage and not in `./x check`.
- **Mutant**: a small change to the code, such as a flipped condition or a replaced return value, that the tests
  should catch. A mutant that no test catches survives.

## How it works
### Unit tests
Rust tests per module. The Rust test harness runs each test on a thread named after it. `./x check` runs them with
plain `cargo test`, the tests of a binary in one process, which shows state they share; the gate runs them once, under
coverage with nextest, a process per test, so that no two tests share the coverage counters, whose contention inflates
a thread's CPU. The gate also runs the compile tests and the doctests. `./x check` and the gate skip the checks of a
workspace that the change against `main` can't reach; `./x gate --full` runs every check. See
[the gate](../process/README.md#the-gate).
- Every rule has a test of its class: a runtime rule a unit test, a compile-time rule a compile test.
- The watchdog (`sim-test-support`) holds every unit test to its limits. Each unit-test target links the crate
  (`use sim_test_support as _;`), and a constructor starts one thread in its binary that reads each thread's CPU time
  every 2 ms. A thread other than the main thread and the watchdog's at 300 ms of CPU or 30 s of wall time gets a
  signal, whose handler writes the thread's name, the test's, to the standard error and aborts the binary; a thread
  a test starts meets the same limits on its own. Where `SIM_WATCHDOG_MARKS` names a directory, each binary leaves
  its mark there, and the gate fails a unit-test binary without one. The limits don't apply where the environment holds
  one of two switches: `SIM_WATCHDOG_MEMCHECK`, which only `./x memcheck` sets ([Memcheck](#memcheck)) and which also
  tells a test that it runs under valgrind, or `SIM_WATCHDOG_MUTANTS`, which only `./x mutants` sets
  ([Mutation testing](#mutation-testing)) and only the watchdog reads. `x` clears both at the start of every command, so
  no other command's tests, the gate's and the check's included, run without the limits. The compile and benchmark
  binaries don't link the watchdog; the gate bounds each to 180 s of wall time.
- The JIT backend and generated code are also covered by differential (ISA) tests and the cut tests.
- The cut tests of `sim-engine` (`tests/cuts/`) run every encoding of the decode tables in the rows of a covering
  design (`sim_vectors::design`), a test per encoding, and check that a run cut at every cycle, every second, every
  fifth, or once ends as one run and stops where the run at block cap 1 does; earlier failures stay as fixed cases, a
  test each. Programs of flag setters, flag-clobbering scopes, and readers of the carry stand in the rows of their own
  designs and stop and resume as the run at block cap 1 does.
- `./x fuzz SECONDS` runs random cases of the same generator outside the gate and prints a failure as the line that
  adds it to the fixed cases.
- Tests come first: for the core as for a peripheral, whose tests the reconciler writes before the implementation.

### ISA tests: an instruction set and a core
- The vector generator (`crates/sim-vectors`, `./x vectors`) takes its cases from the instruction set's decode
  tables: for every encoding the rows of a covering design over its columns (the classes of the values its fields
  choose from their types' test values and the UNPREDICTABLE edges between them, a register's group or the same
  register as an earlier field among them, the values of the registers it reads with five edges and a list each, the
  flags, the state it reads), so that a row shows every pair of levels of every two columns that a word that stands
  can show (by the translator's verdict) and each register field every register a word stands with, the triples of
  an operation with two edges, and places in IT blocks; the plan fixes every other part of a case: each value of a
  list with the fault it shows, a marker, or a function of the row's number, no random draw. Three steps link only by
  files (tests/vectors/README.md): `inputs` writes the cases from the plan alone; `record` steps a class's cases on the
  board, an STM32U575 (`vectors-oracle` in hardware/fw, its runner in SRAM, under `./x hw`), and writes its results;
  `expect` takes the expected outcomes from those results alone. A case compares the registers, the flags, the special
  registers and both stack pointers, and the memory writes.
- An instruction of the FPU has its cases by the same plan, from the FPU's decode tables: every two operands' values,
  each with FPSCR's modes, an FP context or none, and CP10's access. Such a case compares S0 to S31, FPSCR, and
  CONTROL.FPCA too, also behind an exception ([ISA vectors](isa-vectors.md#an-fp-case-on-the-board)). TestFloat checks
  the soft float beside them, over many more operands.
- The board's outcomes are the expected outcomes, a line per input; the inputs and the expected outcomes change only
  by the human's decision (the integer vectors, vectors-and-speed features 3 and 17, fast-tests features 8 and 12b,
  vector-pipeline features 2 and 3, hw-oracle features 2, 3c1, 3c2, and 4; the FP vectors, floating-point feature 4).
  The ISA tests replay them, the FP cases in their blocks' stepping versions too.

### Model tests: a core and a peripheral
A model test runs one model without firmware: a core and its machine against the manual's pseudocode, a
peripheral model against its requirement spec.
- A core's exception logic follows the manual's pseudocode one to one and keeps its function names, so a
  reviewer reads it line by line against the specification.
- The core's and the machine's tests exercise exception entry, return, tail chaining, floating point, and faults.
- The core's own registers, the interrupts, SysTick, and waking have the board's outcomes as their oracle: short
  programs recorded on the STM32U575, which a test of the core model replays
  ([the board's programs](board-programs.md)). What the board can't record takes an author's test from the manual's
  rule, named at that rule in `tests/vectors/programs/rules.txt`.
- The tests of a peripheral model are the requirement tests of its spec: register stimulus scripts with no firmware
  and exact timing, on a test machine. The extractors and the reconciler write them, and they're
  oracle tests. Every requirement ID links to at least one test.
- A pin test that expects a new pin level reads it at least one cycle after the change, or in the same instant
  through the test machine.

### Firmware tests: firmware on a machine
A firmware test runs firmware on a machine against a verdict from outside the simulator.
- With the first board, the gate runs the corpus images on a board binary with a simulated-time budget. The verdict
  is one of two:
  - the semihosting console, compared with the pass criteria of the image's corpus manifest entry;
  - for an image that prints nothing, what it drives on its indication pins, the clock it reached, and the core's
    end state (not locked up, not in a fault handler).
- The core vendor's validation suite joins the gate with the first core and runs on a machine with the memory
  map it's built for; its report is the verdict.

### System tests: the engine configurations and the system
- Every test firmware runs the same in every engine configuration as in the reference configuration: exits,
  time, cycles, counters, semihosting output, core registers, all of memory, and the configuration-independent JIT
  counters.
- A run split into slices with absolute ends leaves the same state as one long run; a replay of the logged host
  inputs gives the same run (determinism).
- The gate's speed check measures the benchmarks of `./x bench` under callgrind (`tools/gate/speed.py`): the window's
  host instructions of the generated code and of Rust, the same under any machine load. The committed
  `bench/numbers.toml` must be current, within 0.1 %, else the check fails. Its line reports, and doesn't fail on, the
  benchmarks whose window's instructions rise more than 2 % over `main`'s file (on `main`'s own commit, over its
  parent's) and those it skips for another ELF, or why nothing is comparable (no file or no `main`, another format, or
  other tools). It ends with the median, the minimum, and the maximum of the approximate real-time factor, which no verdict
  uses: the last measured factor of each benchmark, scaled by its window's instructions
  (`specs/planned/vectors-and-speed/bench-tools.md#approximate-real-time-factor` at `983c36404`). `./x bench --write`
  writes the file. The check runs on every host with the CPU flags `bench.tools()` requires, whose model doesn't
  matter: under valgrind each sees the same synthetic CPU. Another `rustc`, valgrind, or C library fails it.

### Where each change gets its tests
- Every code change: unit tests.
- A change to an architecture's translation or to the JIT: the ISA vector replay, and the system tests'
  configuration equivalence.
- A change to a core or its exception model: its model tests, and the firmware tests that exercise exceptions.
- A change to a peripheral model: its requirement tests.
- A change to a board: its firmware tests.
- A change on the hot path: the speed check of the system tests.
- A design may name mutation checks: deliberate breakages of a rule that its tests must catch. The reviewer
  checks that each one fails.

### Mutation testing
- `./x mutants --base <ref>` runs cargo-gamma on the Rust code changed since the ref, once per Cargo workspace with a
  `gamma.toml`, cargo-gamma's configuration: the packages it mutates, the test packages whose tests decide, the
  profile, the mutation kinds (`mutators`), and the build timeout. cargo-gamma compiles every mutant into one build
  behind a runtime switch and runs, for each mutant, the tests that reach it. The command cuts the diff of the
  workspace to the `src/` of the packages it mutates; the code outside `src/` is tests and examples.
- Scope: in the root workspace, `sim`, the architecture, the engine, the Cortex-M model, the vector crates, and the
  bench machine; in `hardware/fw`, the library crates of the firmware and its host side. `sim-macros` and
  `sim-test-support` stay out: the tests of the crates that use the macros cover their code, and a wrong count of the
  counting allocator fails its own unit tests and the allocation tests of the crates that use it.
- The build is the profile `mutants`: optimized, with debug assertions and overflow checks. The tests run under
  cargo-gamma's own runner, not nextest. cargo-gamma's default mutation kinds run, without the two string-literal ones,
  whose mutants are each a `Debug` or a name string.
- The watchdog holds no limit in the run. With every mutant in it, the build is slower than a test's limit allows, 15
  times and more for a test of the bench machine, and cargo-gamma counts a test process that the watchdog aborts as a
  caught mutant. So the command sets `SIM_WATCHDOG_MUTANTS` in cargo-gamma's environment, which the test processes
  inherit. cargo-gamma's own time limit for each mutant covers one that hangs, and reports it as a timeout.
- cargo-gamma copies the tracked tree and builds the copy below `target/mutants/cache/`, so the source tree stays
  untouched, and a run reuses the last build. Per workspace, `target/mutants/<ws>/` holds cargo-gamma's report and
  `survived.txt`, one line per mutant that no test caught: a survivor, a timeout, an out-of-memory mutant, an uncovered
  one, a pending one, one not built, or a flaky one. The command prints a line of the counts per workspace, and exits
  1 when cargo-gamma fails or `survived.txt` lists a mutant.
- `--survivors` reruns, by its ID, every mutant that the last full run's `survived.txt` lists, so each gets a fresh
  verdict, a timeout and an uncovered one included; cargo-gamma's own `--only-survivors` reruns only the plain
  survivors. The rerun writes its report to `target/mutants/<ws>/rerun/` and its list to `survived-rerun.txt`, keeps
  the full run's `survived.txt`, and exits 1 when its own list holds a mutant.
- It runs once per milestone, at its last feature, beside `./x gate` and before the diff review; it's review input, not
  a gate. The author sorts every line of `survived.txt`: it writes a missing test; it marks an equivalent mutant
  with `// #[gamma::skip(<mutator>, reason = "...")]` beside its code; it lists noise, such as a `Debug` impl or a log
  text, with a reason; and a survivor that only an oracle test could catch becomes a backlog item for the spec
  pipeline. Then `./x mutants --base <ref> --survivors` shows in `survived-rerun.txt` that the new tests catch their
  mutants. The diff review checks the sorting against both lists.

### Memcheck
A design note that changes `unsafe` code may ask that the engine's tests pass under valgrind's memcheck; its author
runs `./x memcheck [-p PACKAGE]... [FILTER...]` by hand. It's review input, not a gate.
- Scope: without `-p`, `sim-engine` and every package of the workspace that depends on it (by `cargo metadata`):
  generated code runs only through `sim-engine`'s entry, and Rust's checks cover neither. A FILTER narrows the tests
  as nextest's filters do.
- The command is `cargo nextest run`, a process per test, with `valgrind --tool=memcheck --smc-check=all` as the
  target's runner: the engine's code lies in a file-backed map, whose changed code valgrind's default check ignores.
  The check compares a checksum, which can miss a change, so the engine also discards valgrind's translations of each
  range of code it writes, by valgrind's client request ([unsafe](coding-guidelines.md#unsafe)); the option stays as the
  backstop.
  A memcheck error ends the test with exit code 99, so nextest counts it as failed and the command exits nonzero.
- Under memcheck a program runs about 20 to 30 times slower (Valgrind User Manual, Quick Start Guide, section 3), so
  the runner sets `SIM_WATCHDOG_MEMCHECK` for the test processes, and the watchdog then holds no limit. The nextest
  profile in `tools/memcheck/nextest.toml` ends a test at 300 s in its place: by an estimate of 50 times, a unit test
  takes at most about 15 s, so 300 s leaves 20 times that for valgrind's start and a loaded machine.

### The scoped gate and CI
The gate's checks and its summary are [the process's](../process/README.md#the-gate); here is why it skips and where
it runs.
- **The unit of a skip is a whole check group**, never a part of one: the checks of a workspace (the speed check with
  those of the root workspace), the tool tests, or the builds of the capture boards. The change is the paths that differ
  between the merge-base with `main` and the working tree, untracked files and both names of a moved file included
  (`tools/gate/change.py`).
- **The skip lists** are one file, `tools/gate/scope.toml`, a table per group, each entry a glob of paths known not
  to reach the group, with its reason; a glob matches by `PurePosixPath.full_match`, whose `*` stays inside a path
  segment. A path no list names runs every group. `tools/gate/scope.py` reads the file from the working tree, never
  from the base, and refuses a workspace without a table or a table without a workspace; without a `[board]` table
  every change reaches the capture boards. The files every tool test
  loads, the `Cargo.toml` of each workspace and its `coverage-exempt-files`, never skip the tool tests; `scope.py`
  derives them from the manifests. The link check and Vale always run, on the whole tree.
- **The capture boards' builds.** `gate.board_checks()` gives a check `board <name>` for each directory of
  `hardware/boards/` with a `src/target.py`: `./x board build <name>`, every step of the board. The check is strict on
  every host: no host condition skips it, and a build that fails or can't run fails the gate. So each input comes with
  the checkout or from a pin. The tool module `tools/tool/kicad.py` has KiCad, with its simulator and its libraries; a
  board's downloads come from `env/versions.toml` through `tools/tool/fetch.py`, and the Python packages from the
  library's `uv.lock`. What no script can fetch, the target's I/O Buffer Information Specification (IBIS) file, comes
  with the board's checkout.
- **CI** is `.github/workflows/gate.yml` on GitHub's hosted `ubuntu-24.04`: on every pull request and on demand it
  runs `./x gate --full`, the speed check included, after installing valgrind, and writes the summary and the speed
  table into the job's summary and `target/gate-summary.txt`, `target/gate-speed.md`, and `target/gate-logs/` into an
  artifact kept 14 days. A push to `main` only fills the caches that pull requests restore: the Rust toolchain and the
  crates, keyed by `rust-toolchain.toml` and the lock files, and the tool cache, keyed by `env/versions.toml` and the
  tool modules, both in the setup that the two jobs share (`.github/actions/setup`). The workflow reads only
  (`contents: read`), uses no secret, runs on `pull_request`, never `pull_request_target`, cancels a superseded run
  except on `main`, and ends a job at 15 minutes.

## Details and edge cases
- Failure output reports the first divergence and a short context around it. Test output stays terse; the gate
  writes full logs to `target/gate-logs/`.
- A test uses `expect` with a message that names what it expected, never `unwrap`, so that a failure says what broke;
  `clippy.toml` enforces it.
- Areas where other simulators have known bugs have a mark in the core's reference notes.
- A peripheral with an external line can have tests with a loopback partner on that line.

## Guarantees
- Unit tests cover 100 % of the code, measured as regions with `cargo llvm-cov` on stable Rust: every `if` and
  `match` arm is a region, not only every line.
- The gate fails when a file the coverage report lists is below 100 %, and prints its uncovered lines. There are no
  exceptions outside the [Limits](#limits): a region no test can reach goes, through a type or a smaller design.

## Limits
- Branch (condition-level) coverage isn't measured: it needs a nightly toolchain.
- The driver-module firmware's binaries `fw` and `fw-target-test` and its host binary `fw-host-cli` are outside the
  coverage guarantee; see [driver-module firmware](../../hardware/fw/README.md#limits).
- The ISA vectors' runner (`vectors-runner`) runs only on the board, and `vectors-oracle`'s probe-rs adapter and
  command line need the board: they count for no coverage (`coverage-exempt-files`); `vectors-oracle selftest` checks
  them on the board before each record. They also run
  [the board's programs](../../tests/vectors/README.md#the-programs), before each of whose records
  `vectors-oracle programs selftest` checks them. See [driver-module firmware](../../hardware/fw/README.md#limits).
- Firmware tests that compare the output of test firmware with QEMU's golden outputs aren't built; the vector
  generator compares single instructions (ISA tests) only.
- Not built: assembly tests in the style of QEMU, transcribed Renode robot tests, the firmware tests that need an RTT reader
  and a defmt decoder, and Tarmac and JSONL traces.
- The Python tools have no mutation testing.
- The system calls of the watchdog's path that ends a binary over a limit
  (`crates/sim-test-support/src/watchdog/abort.rs`: the signal, the handler's entry, and the aborts) are outside the
  coverage guarantee: a process that ends by `abort()` writes no coverage profile, so the gate leaves the file out
  (`coverage-exempt-files`). The message they write is pure functions, which unit tests cover, and the re-run test
  checks the path. The first test over a limit ends its binary, so a run shows that test only. Outside Linux the
  watchdog doesn't run, and its binary says so once.
- The handler reads the name of a thread std spawned, whose handle std made, without allocating. A thread std didn't
  create, or one that has dropped its thread-locals, has no such handle: reading its name can allocate inside the signal
  handler, so its message can fail, and the watchdog's own message with the thread's `comm` follows after 1 s.
- The Arm Fixed Virtual Platform (FVP) is neither an oracle nor a source: not of expected outcomes, not of a check of
  the vectors, not of notes on its behavior. Its Cortex-M models need an Arm user-based license, free only in the
  Community edition of Arm's microcontroller tool suite. Their end user license agreement (Arm Software Development
  Tools, version 12.5) limits a free license to internal use and bars distributing software or reports developed
  with the tools (clause 3.2(b)); the Community edition bars any use in connection with products or services for
  others; and the tools' performance and quality data is confidential (3.1(e), 7.1). This is the project's reading
  of the terms, not legal advice; Arm declines to interpret them.

## Decisions
- The authors transcribe exception logic from the manual's pseudocode, with its function names. Why: it's
  reviewable line by line against the specification.
- The STM32U575 is the only oracle of the ISA vectors. Why: silicon is the ground truth the emulators only
  approximate (the hw-oracle milestone).
- The Arm FVP stays out, also as a check or a source of notes. Why: its license bars distributing what anyone
  develops with it.
- Coverage counts regions, not branches. Why: branch coverage needs a nightly toolchain.
- Only unit tests count for coverage. Why: a compile test checks the compiler's verdict, and a benchmark runs in the
  release profile.
- A check of many cases is a unit test per case or combination, under the unit tests' limits; random cases run only in
  `./x fuzz`. Why: the gate runs the same cases every time, so a red gate is the change's, and names its case.
- A watchdog thread in each test binary limits the unit tests, under any runner. `./x check` runs plain
  `cargo test`, the gate nextest. Why: a binary's tests in one process show the state they share, at about half
  nextest's CPU; under coverage they would share the counters, and nextest's process per test keeps each test's CPU
  its own.
- The local gate runs the checks a change can reach, and the gate in CI runs every check. Why: the full gate once per
  milestone on a clean machine, and cheap gates per feature.
- Scoping by whole check groups with skip lists, no crate graph. Why: a change to a root crate reaches most of its
  crates through the dev-dependencies, which run nearly all the unit tests, so crate-level scoping saves little
  (`specs/planned/ci/scoping-measurement.md` at `53b89502d`).
- A push to `main` fills the caches and runs no gate. Why: the branch rules merge only an up-to-date pull request
  whose gate passed, by rebase, so the merged tree is the one already checked; without the caches, every pull
  request's first run would be cold.
- The speed check runs in CI, inside the one gate job. Why: under valgrind, glibc and Rust's feature detection see
  valgrind's synthetic CPU, so the counts are the same on every host with the required CPU flags
  (`specs/planned/ci/speed-in-ci.md` at `53b89502d`).
- CI caches no target directory. Why: the checkout's file times rebuild every path crate anyway, and a restored
  coverage build brings stale instrumented binaries into coverage (`FAILED_APPROACHES.md`).
- Hosted `ubuntu-24.04` only, actions referenced by their tag. Why: free for a public repository and clean on each
  run; tags, the human's choice.
- Mutation testing is review input, not a gate. Why: whether a surviving mutant is equivalent needs judgment.
- cargo-gamma runs the mutation run, in one build for every mutant. Why: cargo-mutants rebuilds for each mutant, so
  the architecture and the engine in scope cost about 1.5 h a milestone (`FAILED_APPROACHES.md`).
- The mutation run is once per milestone, on the milestone's diff, with no selection of mutants before it and no
  split of it into parts. Why: a milestone's run covers each changed line once, a run per feature costs a run each, and with one
  build, choosing mutants beforehand saves little (`specs/planned/mutants/spikes/gamma.md` at `53b89502d`).
- cargo-gamma keeps its own job count, one more than the cores. Why: the run is fastest so, and the human accepts a busy
  machine for its duration.
- A test may build and run a pinned, well-known source on the host to obtain an oracle value (CoreMark's `crcfinal`
  from a host build of its pinned commit).
