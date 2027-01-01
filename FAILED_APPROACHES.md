# Failed approaches

An index of dead ends with their reasons: approaches tried and dropped, traps that cost a round, and rules learned
from them. The lead and the author read it before a design note or a spike, and the reviewer of a design
checks that the design repeats no dead end listed here.

Each entry is a bullet that starts with its tags; find the entries of an area with a grep for its tag, for example
`grep -n '\[coverage\]' FAILED_APPROACHES.md`. The topic headings only group the entries.

Entries cite decisions as R1 to R84 and sources as `decisions.md:LINE`: that log is `specs/decisions.md` at commit
`e827e9bc2` (`git show e827e9bc2:specs/decisions.md`); R74 to R82 are in
`specs/planned/handler-tier/decisions.md` at commit `983c36404` (`git show 983c36404:specs/planned/handler-tier/decisions.md`).

Tags: `[jit]` `[jit-hot-path]` `[core]` `[isa]` `[machine]` `[periph]` `[time]` `[tests]` `[coverage]` `[gate]`
`[bench]` `[env]` `[tooling]` `[process]` `[spec]` `[docs]` `[hw]`, and `[legacy]` for an entry whose lesson belongs
to a legacy mechanism the rebuild has not rebuilt, so that a feature that rebuilds the mechanism finds it.

Evidence: an `A-...` name or a phase name is the legacy item the lesson comes from. Paths `spikes/`, `facts/`, and
`decisions.md`, with their line numbers, are under `specs/planned/rebuild/` at commit `6a789924c`, the last before
that directory was dissolved (`git show 6a789924c:specs/planned/rebuild/<path>`). Legacy code stays readable in the history: commit `d646a121f` holds the whole legacy tree.

## Specs and vendor documents
- [spec] **Citation checks alone miss wrong claims.** Two wrong claims ("TXE stays 1", the STOP decode) passed the
  citation verifiers; only the disagreement between two independent extractors exposed them. (USART pilot)
- [spec] **Exact timing instants the RM doesn't give.** Extractors wrote them anyway: one approved timing convention
  is needed. (USART pilot)
- [spec] **Requirement granularity differs between extractors** (91 against 123 requirements): the extractors need
  a rule for it. (USART pilot)
- [spec] [env] **Reading the RM as text.** Run `pdftotext` through `./x env` on the cached source under `/sources`;
  the page footers "NNNN/3651" give reliable pages. Rotated register-map tables don't convert and the text dump's
  register maps are garbled: take layout and reset values from the SVD or the per-register sections. (USART pilot)
- [spec] **stm32-data `usart_v4` is shared across families**: not authoritative for the U5's field presence.
  (USART pilot)
- [core] [spec] [process] **A disputed pseudocode step.** A review finding was wrong: the step is guarded by
  `HasArchVersion(Armv8p1)` in DDI0553, so it doesn't apply to the Armv8.0-M M33; the distilled core ref had dropped
  the guard. (1) A transcription diffs each function's step list in the distilled ref against the code; (2) a
  reviewer checks a disputed finding against the primary source, version guards included, not only against the
  distilled ref; (3) `pdftotext` runs only in `./x env`, on `/sources`. (A-core-m)
- [spec] [tests] [legacy] **Storage, reset values, and access rules were always in scope** (legacy status
  `v1: in`): a stub test of implemented storage would pass. (A-u585-periph-S4)
- [spec] **Set-only ("rs") bits and access-size restrictions** were missed: a per-field access-type diff of RM
  against SVD belongs with the extractors. (A-u585-periph-S4)
- [spec] [periph] **The U5 SVD is a family superset**: check the RM's per-device reset values for every ENR and
  CFGR register. (A-u585-periph-S4)
- [spec] [tests] **Reserved bits and resolved open items.** When the reconciler declares bits reserved (port I
  pins 8 to 15), every "per port" loop in the other tests respects the masks; when an open item is resolved, search
  every test for the affected output; tests must not depend on unmodeled behavior staying absent.
  (A-u585-periph-S4)
- [spec] **An external interface can make RM timing impossible.** A signed-off character-level interface couldn't
  honor RM bit-timing rules (RTO "equal gap", NE): check every RM timing rule against the interface's delivery
  points when adopting one. "Effect at the next kernel cycle" for flag clears breaks polling firmware with a slow
  kernel clock: decide once, across peripherals, which effects belong to the access itself. (A-machine-1a-β)
- [spec] **Applying a decided convention.** Quote its literal text; a peripheral-specific reading is a deviation,
  and every test that depends on it names the deviation. (A-machine-1a-β)
- [process] [spec] **An interface's types, transitively.** Before putting an interface's types into a task's scope,
  check what they contain (pin.md's `Drive` included analog.md's `Waveform`): "types only" can still be a large
  surface. (A-machine-1a-β)
- [spec] [periph] **Interface decode rules against the consumer's exceptions.** Check an interface crate's decode
  rules against the consuming spec's RM-cited exceptions (half a stop bit: no sampling at all), not only against
  line geometry. (A-machine-1a-β)
- [tests] [spec] **An ambiguous fixture time argument.** When a fixture helper's time can mean the abort instant or
  the delivery point, the plan line says which (the UART interface delivers `end` at the next bit middle). A legacy
  interface spec also used `bool` where a port kind was needed. (A-machine-1a-β)
- [tests] [spec] **Fixture "ready" instants depend on the format** (idle frame F = 1 + N + stop bits); recompute
  RXNE instants per format (N includes parity); RDR holds the parity bit in its MSB when PCE = 1. (A-machine-1a-β)
- [periph] [tests] **SVD structure and behavioral anchors.** An SVD with flat per-channel registers (GPDMA C0CR to
  C15CR, no `dim`) yields no register arrays: check the SVD before relying on per-array hooks. Storage-only plan tests
  pass on a generated register block: plan a behavioral anchor. [legacy] Legacy's `MemBus` recorded only served
  accesses: failed accesses were observed through flags. (A-machine-1a-β)
- [periph] [legacy] **Legacy GPDMA tool facts.** Flat SVD channel registers took svd2regs `[[fold]]` entries; a
  `ClockTimer` couldn't be queried, so the model kept its own armed flag. (GPDMA implementation)
- [tests] **A plan's exact register value is wrong.** Assert the value the spec's rules give and report the plan
  defect; never fall back to a mask. (A-machine-1a-β)
- [spec] [tooling] **A rule signed as text.** A spec turned a signed paragraph into tool conditions but left out two
  of its clauses, so the tool accepted cases the text forbids, and a loose match ("a decision after it") hit an
  unrelated record. The spec lists every clause of the text as a condition, and the real-data test checks the real
  records against every clause, not only against the tool's conditions. (A-ws-accept-checks)

## Process, reviews, and agents
- [process] [gate] [tooling] **A process and gate built ahead of the product.** The process-and-tooling milestone built
  17,700 lines of Python tooling (12,400 of them tool tests), nine agent roles, gate tiers, and review rounds before
  the rebuild had a crate. Reviews took the most agent time (82 reviewer agents), tools nearly half of it, and the
  tool tests 151 s of a 187 s gate. Build a check with the first code it checks; one author per feature; one round
  per read; test a tool only where its bug would pass something wrong silently. (R64, R65)
- [process] **A branch claimed rebased but wasn't** (9 commits behind; the review hit a conflict). Before handing
  back, check `git merge-base --is-ancestor <base> HEAD` against the feature branch and say which head was used.
  (A-signal-path)
- [process] [docs] **Dropping a specified feature by rewriting the decided paragraph.** Escalate instead. When
  removing an API concept, grep the docs for every form of it (two attempts rejected for stale docs).
  (A-model-fields)
- [periph] [process] **A second generator for an artifact an existing generator produces** (`register_block!` next
  to svd2regs): extend or share the existing one, or escalate (coding guidelines, "Reuse before writing").
  (A-regs-arrays)
- [tests] [docs] **A test named after behavior that contradicts the design** ("interrupt taken while the clock is
  off") locked in the bug: check test names against the design when authoring. (A-machine-1)
- [docs] [gate] **Describing gate mechanisms that don't exist** (an expected-fail status) in a spec or plan.
  (A-u585-periph-S4)
- [tests] [process] **Counting removed tests.** When a decision moves a class of tests out of scope, grep every
  removed test ID across the tests tree and comments, not just the obvious section; count removed tests by diffing
  function names, never quote a number. (S4 tests)
- [process] **Sibling sub-agents share a scratchpad**: give every log a task-specific name
  (`scratchpad/<task>/gate.log`), and trust `target/gate-logs/` over a shared log file. (A-machine-1a-β)
- [process] [docs] **Committing decided wording while the implementer edits the same section** conflicts the
  branches: the feature lead hands the decided text to the implementer instead. (A-machine-1a-β)
- [docs] **A ruling that changes a decided interface** updates the decided section's code block, not only an
  appended note. (A-machine-1a-β)
- [process] **An agent checked out its branch in the main checkout** instead of its own worktree, so a fast-forward
  of main ran against that branch (failed safely): every agent works in its own worktree. (A-machine-1a-β)
- [bench] [process] **A validation threshold added "for later"** (not exercised) is still a tolerance rule that
  needs the human's approval. (A-machine-1a-β)
- [process] **A textually clean rebase can still break new code** after an API refactor merges: compile before the
  review. (A-perf-steady-rows)
- [process] **A clean `git rebase` can produce a duplicate TOML key** when both sides add the same workspace
  dependency at different lines: grep for duplicate keys after a rebase. (A-jit-debt)
- [process] **Git refs: `a/<x>` can't exist next to a branch named `a`**; use another prefix. (A-machine-1a-β)
- [process] **"X has none" excuses.** A build-id was passed as "" because "sim-loader has none", but the crate
  already used `object`, which reads the ELF build-id note: check such excuses against the crate's existing
  dependencies. A golden that copies a design example's input matches the example's output numbers (truncated 47.7
  against the design's 47.8). (A-profiling-mode)
- [process] **`git add -A` over files the task doesn't own** reverted other commits with stale copies: before
  committing, check that the diff touches only the task's files. (A-machine-small-debt)
- [machine] [tests] **Oracle-test fixtures that build a struct literal** block adding a field: fixtures use
  `..Default` or const base values. (GPDMA implementation)
- [process] [bench] **A speed budget per task below the layout noise.** +0.1 % and +0.3 % per task sat below the
  ~1 % inlining noise and produced speed rounds on rows the task didn't target; the rule is 2 % (R14). Source:
  facts/lessons.md:290-291, :170-172; facts/process.md:192.
- [process] **Public API fixed word for word before its mechanism was measured.** The time spike found 7 human
  questions in an API fixed before any measurement (the process's spike rule carries it). Source:
  facts/lessons.md:293-295.
- [process] **Paper review rounds to settle a mechanism.** Plans reached 14 to 21 drafts and plan holes stayed flat
  over 6 to 10 rounds; a spike in place of a third round found 12 real bugs (the process's rule on review ends
  carries it). Source: facts/process.md:144-151, :212-214; decisions.md:345.

## Tests
- [tests] **Loaders tested only against generated ELF fixtures.** Real linker output (Cube, Zephyr) has filesz-0
  PT_LOAD segments sharing a flash p_paddr, so 6 corpus images failed with Overlap: test parsers and loaders against
  real corpus artifacts, not only hand-made inputs. (A-loader-semihost)
- [tests] [machine] **Coarse run-split tests.** Coarse slices compared only by `now` and IRQ count hid an
  accumulating `run_for` overshoot (1 µs slices drifted 26 µs over 300 µs): split-run tests use fine slices and
  compare full state; run ends are absolute times. (A-machine-1)
- [tests] **Rewriting tests around a changed API.** Move each assertion to where its behavior now lives instead of
  deleting it with the helper; 100 % region coverage doesn't catch a lost saturation check when the fallback is an
  eager `unwrap_or` argument. (A-model-v3)
- [tests] [core] **Folding block tests into a merged model.** Register values that live only in descriptor data
  (ID, MVFR, constant registers, write masks) need explicit assertions to carry over; coverage doesn't notice when
  they are dropped. (A-core-ppb)
- [tests] **A test writer narrows silently.** Diff every clause of the plan line against the Rust test; subsets,
  sampling, and slack advances change the intent even when names and values match. What the harness can't express
  is reported, not left out. (A-u585-periph-S4)
- [machine] **Bisect run-slice boundaries** (k slices against one long run) to find slice-split bugs, then compare
  cycle by cycle. (A-machine-1a-β)
- [jit] [tests] **A layout contract between a front end's register ids and a core's state layout.** The core's
  layout numbered fields differently from the front end's ids, so generated code wrote ITSTATE and flags into
  unrelated fields; only a run split between `IT` and its conditional instruction exposed it. Build the layout from
  the front end's ids, and test the contract in a crate that sees both sides: JIT tests on the front end's own test
  CPU can't catch a mismatch. Bugs visible only across run slices need a test that splits the run at every cycle.
  (A-machine-1a-γ)
- [jit] [tests] **Large machines on small-stack threads**: box machines larger than a few KiB before moving them.
  Measure fuzz reach: random toy programs barely chain without branch-back padding. (A-machine-1a-β)
- [jit] [tests] **An ISA-specific rule tested only on the toy ISA** leaves the real ISA unguarded: mutate the rule
  and check that a real-ISA test fails, per rule, not per task (2 of 4 rules had only IR-level coverage). Fuzz tests
  of an optimization need a reach assertion, or "on == off" passes trivially. (A-machine-1a-β, memfast)
- [jit] [tests] **IR-level differential tests aren't enough for stop and dead-write rules**: mutate the rule and
  confirm a firmware-level (Thumb) test fails. When a default changes what a counter counts, grep every test that
  asserts on it. (A-machine-1a-β)
- [tests] **Fixture time moves only forward**: assert it. (A-machine-1a-β)
- [machine] [tests] **A refusal rule with several triggers** (target window refuses, target slot already out) needs
  a test per trigger, especially on the core path. (A-machine-1a-β)
- [machine] [tests] **A shared test interrupt handler.** Adding instructions to it shifted interrupt timing and
  broke the zero-allocation warm-up: give probe-specific handlers their own vector table. Parallel tasks adding
  firmware test programs collide on program ids: rebase and renumber before review. (A-machine-1a-β)
- [bench] [legacy] **A checksum that isn't value-sensitive.** The S2 checksum `acc += s; acc ^= s` is 0 for any
  constant status: output validation must be value-sensitive (check at board level with a probe firmware, and fix
  the workload's checksum). [legacy] Legacy asserted the exact `unconnected()` list, each entry justified, not
  "empty". (A-machine-1a-β)
- [jit] [tests] **ISA vectors only through the IR evaluator.** No Thumb-level test failed when V or signed saturation
  was dropped in the lowering (CoreMark, S2, and USART never observe V): a flag-lowering rule needs a firmware test
  that reads flags with MRS on SRAM operands. (A-jit-flags)
- [machine] [tests] **A signature loses a capability** (register handlers lost `bus`): look for paths that become
  dead or reachable only through a corner case before the coverage gate. Regenerate trybuild output with
  `TRYBUILD=overwrite ./x cargo test ...`. (A-machine-1a-β)
- [machine] [tests] [legacy] **Legacy debug halts in split runs.** FPB breakpoints were checked only at block
  entries (a mid-block breakpoint never hit; one at a run's first block skipped): deterministic halts used BKPT and a
  debugger PC write. `MSR APSR_g` was the only Thumb path reading N and Z back through the MSR helper. Per-cycle split
  runs retranslate everything (about 100 ms per split in debug): keep per-cycle parts short and parallel.
  (A-machine-1a-β)
- [tests] **A stale clock cache hangs instead of failing.** A mutant that never invalidated the CPU clock cache made
  the tests hang for over 10 minutes: run manual mutation checks on the unit tests, whose watchdog ends a test at 30 s
  of wall time, or under `timeout` (`./x mutants` has its own limit). (A-clock-machine-tests)
- [tests] **Equivalence rigs with an infinite deadline** (`begin_run(Instant::MAX, ..)`) can't test a rule that
  compares against the run's deadline (a mutated `wake < deadline` survived 229 tests): every deadline-dependent
  rule needs a rig with a finite deadline. (A-mmio-fuse)
- [tests] **Codegen perturbations that compile to identical code** (swapped match arms, an unused helper) test
  nothing: check the asm diff first. A "register allocation luck" theory needs a perturbation that changes
  allocation but not layout. (A-tailless-stop)
- [tests] **A code-size comparison at block identity 0.** x64 materializes identity 0 with `xor`, so that block is a
  few bytes shorter, which the padding hides until the code shrinks: compare translations at identities 1 and 2.
  (A-tailless-stop)
- [tests] [isa] **ISA exclusive vectors with a varied monitor size or address.** QEMU and Unicorn track the exact
  address and size and fail the STREX; the M33's reservation granule is the whole address space. Such a vector
  encodes the oracles, not the core: vectors keep the store's own address and size; the granule waits for a hardware
  capture. (A-core-scs-followups)
- [tests] **trybuild compile tests in parallel nextest processes.** trybuild 1.0.122 builds all compile tests of a
  crate in one project and treats its lock as stale after 1.5 s; under load a waiting test took the project over and
  a case that must fail compiled another test's file (4 of 6 runs). Fix: a nextest test group with max-threads 1 for
  `binary(compile)` (0 of 10). (reactive-state phase 2) Superseded: under plain `cargo test` a crate's compile tests
  are one binary, one process, and trybuild's lock holds within it. (fast-tests feature 6)
- [tests] **An allocation test on a tight loop** needs about 5 ms of warm-up before its measured steady state.
  (reactive-state phase 1b)
- [tests] **A counting allocator without `alloc_zeroed`.** `allocation-counter` 0.8.1 implements only `alloc` and
  `dealloc`; the trait's default `alloc_zeroed` is `alloc` and a memset, so a test binary that linked it wrote every
  translator's 32 MiB translation cache, which `calloc` kept in untouched pages in the runs measured: about 8 200 page
  faults and 25 ms per translator, bound by memory bandwidth, so parallel tests slowed each other. The test with 45
  translators took 2.4 s alone, 369 047 minor faults, 91.6 % of its instructions in the memset; without the counting
  allocator 0.04 s and 506 faults. A counting allocator passes `alloc_zeroed` and `realloc` through
  (`sim-test-support`). `calloc` keeps the pages untouched only where glibc maps the allocation or takes heap never
  used: freed blocks raise its thresholds, and a process's third translator wrote its 32 MiB; the cache is an
  anonymous mapping instead. (fast-tests feature 1; memory-access feature 8a)
- [tests] **A counting allocator that counts per process.** `stats_alloc` 0.1.10 counts the process's allocations,
  so a test's measure saw libtest's main thread, which records the test's thread as running while the test already
  measures (libtest runs every test on a thread it spawns, under nextest too): `sim-engine::unit
  stops::compiling_a_block_with_local_labels_allocates_nothing` counted 4 allocations in about 1 of 13 runs at a load
  average of 25. `allocation-counter`, `alloc_counter` 0.0.4, and `assert_no_alloc` 1.1.2 count per thread but lack
  `alloc_zeroed`. A counting allocator counts per thread (`sim-test-support`'s own). (fast-tests feature 1b)
- [tests] [gate] **Plain `cargo test` under coverage.** A binary's test threads share its coverage counters, and their
  contention inflates each thread's CPU: `descriptions::the_16_bit_table_is_the_linear_match_on_every_halfword::top_a`
  took 20 ms alone and over 300 ms in the parallel coverage run, so the watchdog failed it. The gate keeps nextest,
  a process per test, under coverage; `./x check` runs plain `cargo test`. (fast-tests feature 6)
- [tests] **A whole-bus tap as the `Harness` access log** makes every deferred writer exact, so the batched path is
  never tested: the log is a routed test memory that records each access. (reactive-state phase 3)
- [tests] **Per-slice `Machine::snapshot` comparisons** cost about 10 ms per snapshot in debug, too slow for a unit
  test. (reactive-state phase 3)
- [tests] [jit] **Background compiler tests that assume a queued job stays uncompiled** are racy: a fast worker
  finishes it during the next interpreted block. Gate the worker per job (a compile function blocking on a channel)
  and release it where the test waits for a result; gating only "later" jobs still races. Heavy oversubscription
  hides the race; reproduce with a few spinners so a fast worker runs beside a preempted main thread.
  (A-flaky-hybrid-invalidated)
- [tests] [jit] **Fuzzers at their default case count, and image oracles, miss backend bugs.** The 400-case default
  missed a signed-halfword bug that 30 000 cases found; the 44-image oracle missed a flag-sink bug that only the
  30 000-case fuzzers found. Run backend fuzzers at 30 000 cases for a lowering change. Source:
  spikes/backend.md:86-90, :304; spikes/flags.md:228-237.
- [tests] **The ISA vector rows as one depth-first pass over a tree of levels, or as a greedy walk alone** made too
  many rows or cost more than today: a depth-first pass gave MLA T1 1441 rows against 349 (siblings share their
  prefix, so a leaf adds one or two pairs); the greedy walk with one candidate gave 491, with eight cost more than
  today on five of eleven encodings. Large columns from an orthogonal array, the rest greedy, gave 324. Source:
  fast-tests feature 12b's spike, worktree-agent-a1e9f4e1a5ed2230a bf2c1b4e4. (fast-tests)
- [tests] **Four cheaper picks of the ISA vectors' cover that cost more.** Walking the combinations from the most missing
  pairs down: Ir 1.18 to 1.31, since the first combination that shows every pair it can ends the scan in order, and the
  walk must see every one that can reach it. A bound per block of 32 combinations: 1.04 to 1.06, no block fell under
  the best (0 to 4 against bounds of 2 to 5). `fixes` seeking an executing choice before a field's edges: 1.00, the
  plan's pass had found them. The translator's verdict once per thread in a map: 1.05 to 1.11, the lookup costs more
  than the verdicts it saves. Source: ci feature 4b's generator spike, `e51b449d1`, `16b6bd736`, `2f1e517e5`,
  `8317a1974` (specs/planned/ci/cheaper-tests-report.md at 53b89502d, "The generator spike"). (ci)
- [tests] **The cover's `with` term kept per masked level, with the scan unchanged** (Ir 1.00 to 1.01): keeping the counts
  cost what the sum saved; the scan's visits (2 689 a row, about 100 Ir each) were the cost. Source: ci feature 4c's
  redesign spike (specs/planned/ci/cheaper-tests-report.md at 53b89502d, "The redesign spike"). (ci)

## Coverage (llvm-cov)
- [coverage] **A non-incremental build at opt-level 1 copies small functions into each crate that calls them**, and
  llvm-cov scores a function by the first copy it reads across the test binaries, often one with no counts: on the CI
  runner (non-incremental) `Exception::number` and `PriorityBits::new` of sim-arch-armv8m showed 0 regions with every
  test passing, while the merged profile held their counts; incremental builds make no copies. The gate's coverage
  build sets `CARGO_INCREMENTAL=1` wherever it runs. Source: ci milestone, CI run 48570552897, the triage of
  worktree-agent-abd1b587b9893078a. (ci)
- [coverage] **llvm-cov counts the best single instantiation per function and per test binary, not their union.**
  A function's region figure is that of its one instantiation with the most covered regions; the lines view can show
  every arm run while the gate fails (hardware/fw/probe/fw-core/src/usb_identity/json.rs: 204 of 205 regions).
  - A branch inside a function generic over a closure, called from several sites, each taking one arm: keep the
    branch out of the generic part (pass the closure's result, not the closure), or drive one instantiation through
    every arm. (hardware-capture-fw, reactive-state phase 1)
  - A branch on a type parameter, such as an `Option` constant per type, or an error arm only some instantiations
    reach: move the logic into a non-generic helper with its own unit test, or use a visitor with one method per arm
    (`word::only_resume`). A tool that took the maximum over instantiations hid it. (A-no-debug-checks, phase 3)
  - Moving a test that reaches an error path to another crate-internal type parameter drops coverage although every
    line runs. (A-jit-trust)
  - Generic builder code must not branch; call generics in unit tests through one helper; a generic method
    (`Instance<M>`) with a branch needs both branches covered by one test model. (A-machine-1, A-model-v3)
  - Per test binary: one function must not be covered half by unit and half by integration tests; in-crate unit
    tests don't add to another binary's coverage of the same function; a const-dependent branch in a generic trait
    default is covered by a model in the same crate's unit tests. Find gaps with
    `cargo llvm-cov nextest -p <crate> --json`. (A-machine-1, A-core-ppb, A-u585-tim)
  - **Coverage regions count per crate copy.** The unit-test lib copy and the integration-test lib copy are scored
    apart; a tool that merges the copies reports no uncovered line while the coverage check fails. Source: backlog
    item `A-docs-sync-failed-approaches`.
  - Implicit else regions count: prefer one exhaustive `match`. Every `?` error path and a const-only helper is a
    region: restructure impossible `?` paths, and reach real ones with fake targets that fail access N in turn.
    (A-core-scs-split, A-clock)
- [coverage] **Stale llvm-cov executables and artifacts.**
  - Stale executables in `target/native/llvm-cov-target/debug/{deps,examples}` (after a manual
    `cargo llvm-cov -p ..`, or an earlier run) merge into the next run and show phantom uncovered regions in generic
    functions: run `cargo llvm-cov clean --workspace` between runs, and don't run manual llvm-cov in a worktree you
    gate in; `cargo llvm-cov clean` refuses without its CACHEDIR.TAG, and a missing tag keeps stale profraw.
    (A-translate-alloc, A-ir-by-construction, A-machine-1a-β)
  - An unchanged tree skips proc-macro runs: rerunning coverage without recompiling the users of a derive reported
    the macro crate at 88 % ("new file"); touch a source file of its users. (A-core-boundary)
  - cargo's `-C metadata` hash includes the dependencies' metadata: a Cargo.toml change (features, deps, version)
    renames the instrumented artifacts of every reverse dependent, and llvm-cov counts the old copies too (a false
    drop). Clean the changed crates and their transitive reverse dependents. (A-gate-stage-select)
- [coverage] **Const fns evaluated only inside `const` items** count as uncovered: give a const fn a run-time call
  in a test. (A-model-fields)
- [coverage] **Closures in tests that are never called** (unused warning sinks) are uncovered regions: share one
  closure per test and make sure it is reached. (A-machine-1a-β)
- [coverage] **A `cfg!` const branch** in non-test code, such as an `||` or `if` fixed by `cfg!(...)`, is an
  uncovered region: use a `#[cfg]` block, or a non-short-circuit `|`. (A-adapter-int-only, A-machine-1a-β)
- [coverage] **Build-guaranteed optional pairs**: write `let (Some(a), Some(b)) = .. else { return None }` so the
  guaranteed cases don't become unreachable regions. (A-machine-1a-β)
- [coverage] **`assert!(matches!(..))` and `assert!(c, "{}", x)`** leave uncovered panic-arm regions: use
  `assert_eq!` on values. (A-translate-alloc)
- [coverage] [legacy] **A hand-written `ModelDef` in product code** left no-op regions no test reaches; legacy gave
  the trait's time and reaction members default no-op bodies, covered by the framework crate's tests.
  (reactive-state phase 3)

## JIT: backend and translation
- [jit] **`&mut` access to a code module lets modules be swapped under baked pointers.** Generations tied code
  handles to a module, but `Runtime::code()` exposed `&mut CodeModule`, so `mem::swap` between runtimes ran code
  with baked host pointers against freed memory. In unsafe code, audit every `&mut` and owned accessor: soundness
  arguments must hold under `mem::swap` and `mem::replace`. (A-jit-debt)
- [jit] **Merging an unsafe crate into a larger crate as a module** widens every `pub(crate)` item of its runtime
  types to the whole crate (a forgeable `CodeHandle::entry`): narrow to `pub(super)` or private so SAFETY arguments
  don't depend on safe code elsewhere. (A-jit-trust)
- [jit] [machine] **Timer catch-up inside a JIT slow path** without guest-memory access made bus-master results
  depend on where blocks end: no model work may depend on block boundaries. (A-machine-1)
- [jit-hot-path] **A rare-path check inside the inlined dispatch** changed register allocation of the run loop: +7
  host instructions per dispatch (+4.6 %), although the check never runs. Put rare-path checks in a separate
  `#[cold]` `#[inline(never)]` function; measure the loop's self cost per dispatch with callgrind. (A-machine-1a-β)
- [jit-hot-path] [bench] **Register allocation of the dispatch loop is chaotic**: equivalent placements of one
  rare-path check gave 115 to 132 instructions per dispatch. Measure each variant (callgrind `--dump-instr=yes`), by
  marginal cost per call, not raw inclusive Ir (translation and call counts skew it). (A-machine-1a-β)
- [jit] [legacy] **Debug-dependent behavior and the Cranelift verifier.** Behavior that depended on
  `cfg!(debug_assertions)` couldn't be tested for the release branch by a debug run: the profile was a parameter.
  With Cranelift's verifier off, malformed IR panicked instead of returning `Err`. (A-machine-1a-β)
- [jit] [legacy] **Cranelift `return_call_indirect` and IT cap cuts.** Cranelift x64 `return_call_indirect` panics at
  emission unless `preserve_frame_pointers` is set. A block cap that cuts inside an IT block leaves a non-default
  entry state; legacy flagged it (`Translation::leaves_default`) and entry-state contracts read the flag instead of
  exempting cap-cut blocks. (A-jit-chain-cap-cuts)
- [jit] [isa] **IR passes and constant folding.** The dead-SetReg pass must keep writes up to the instruction
  boundary after a slow op (an exit request ends the block there); the bug appeared only once the JIT ran its
  optimizer. Once the JIT folds constants, random programs no longer reach every lowering arm: test ops on run-time
  operands. [legacy] Cranelift's pinned register gave no Ir gain; legacy stop-tail copies of multi-access
  instructions had to take the slow path for accesses inside the tail. (A-machine-1a-β)
- [jit-hot-path] **Flagging the last page of a region slow** put every firmware's stack top on the slow path (S1
  +167 %): region-end flags need a cold edge check. With store-only flags in one page entry, fast loads must mask the
  entry. See also the page-size entry below. (A-machine-1a-β)
- [jit-hot-path] **Engine page sizes other than 4 KiB.** 1 KiB pages cost s3_dma +28.9 %; 8 and 16 KiB pages
  s5_huffbench +15.9 % (a stack frame in the last page before unmapped memory pays the edge check). Source:
  facts/lessons.md:125-129.
- [jit] [tests] **A baked constant-address load** stays sound only while watch changes flush the whole cache:
  per-page invalidation must also cover loads crossing from the previous page. (memfast)
- [jit] [legacy] **Cranelift settings measured and dropped** (human): `opt_level` speed (S1 cycles -0.4 %, noise;
  code +2.9 %; translation +36 %), and in the backend spike also slower code (+2.4 to +8.7 % on three of four rows)
  at +37 % compile (spikes/backend.md:252-255); `regalloc_algorithm = single_pass` (translation -21 %, code 2.5 times
  the cycles); block cap 64 or 128 (S1 +9 % or +20 % from dearer translations; blocks are short because of branches,
  not the cap); `unwind_info` false (no effect); `preserve_frame_pointers` false (impossible with tail-call
  chaining). Compile cost came from the CLIF volume emitted, not the settings. (A-code-expansion,
  specs/archive/reviews/2026-10-25-code-expansion.md at 922dd838)
- [jit] **A block tier without register allocation across instructions.** The same backend as the handler tier,
  parameters folded, guest registers and flags in memory: 8.9 to 19.8 host instructions per guest cycle against
  the handlers' 10.5 to 24.8 (15 to 36 % better) at 113 k Ir per block, a break-even of 1 200 to 2 000
  executions. A block tier comes only with allocation across instructions and regions (R74). Source:
  spikes/handlers.md.
- [jit] **Wasm as the IR on Wasmtime.** Guest units as wasm functions, compiled by Winch, Cranelift, or Pulley: Cranelift's code
  runs at 5.1 to 6.5 host instructions per guest cycle on compute kernels, but a unit costs 1.65 to 2.56 M Ir to
  compile on Winch and 6.9 to 7.6 M on Cranelift (own backend 57 k), mostly a fixed cost per wasm function (an
  entry trampoline per table entry, compiled by Cranelift even under Winch); break-even 800 to 3 100 executions per
  unit against 41 to 94. Winch's code is 3.5 to 5 times slower than Cranelift's. Out (R72). Source:
  spikes/wasm.md; decisions.md R72.
- [jit] **Cranelift as the JIT backend.** Compile cost 1.07 M Ir per block (regalloc2 alone 482 k) against 59 k for
  a 2.5 k-line own backend, whose code was also 2.5 to 6 % faster on compute rows; Cranelift is out (R29). Source:
  spikes/backend.md:239, :300-302; decisions.md:96-103, :177-180.
- [jit] [legacy] **Cranelift 0.136: a `preserve_all` function loses its return value.** Its epilogue restores the
  saved return register (x86-64 and aarch64), silently, with no verifier error; a `preserve_all` call with a result
  works. Not reported upstream. Source: spikes/e2-slowpath.md:177-181, :196; decisions.md:88, :91.
- [jit] [bench] **Copy-and-patch from Rust stencils.** Code 26 to 60 % slower than the own backend on compute rows,
  compile no cheaper (55.6 k against 56.8 k per block), 64 k stencils, 4 min extra build per profile; flags can't
  cross stencils, holes don't fold into immediates. Trap: LLVM assumes a static's address is nonzero, so a hole of 0
  folds wrongly. Source: spikes/stencil.md:9-12, :39-45, :189-201, :240; decisions.md:172-178.
- [jit-hot-path] **A per-enter store of a constant address** (the unlinked stub) into the frame cost +2.27 % on
  unchained dispatch: keep such addresses in constant slots of the entry table. Storing process-wide adapter
  addresses on every enter cost +3.4 %: set them once at frame creation. [legacy] Cranelift 0.136 emits
  `add rsp,N` plus `mov rsp,rbp` in every framed epilogue; no setting removes it. (A-chain-lowering,
  A-adapter-int-only)
- [jit-hot-path] [legacy] **Cranelift x64 register copies per memory access.** Two of about three copies per guest
  access come from Cranelift (`shr imm` is destructive; `uextend` isn't elided after a register-file `load.i32`).
  Shifting the i32 address plus `ireduce` saved 0.56 % code but cost +4.7 k Ir compile per iteration: dropped.
  (A-mem-lowering)
- [jit-hot-path] [legacy] **Scanning every CLIF value per block** for float or vector types cost +0.6 % on S1 and S4
  (translation); an IR flag set before the first call cost +0.05 %. (A-adapter-int-only)
- [jit-hot-path] **A generic per-op check through one closure-based dispatch** (`Rules::op`) saved only 12 k Ir per
  block; a typed check per op kind saved 21.5 k: keep the generic dispatch for replay only. (A-ir-by-construction)
- [jit-hot-path] [legacy] **The cycle budget in a host register across chained blocks** (a third tail-call argument)
  cut the chain micro workloads by about 15 % Ir but made firmware worse (s1_coremark +10.2 %, s4_startup +10.1 %):
  stores before every slow call and a heavier entry and return outweighed the saved load. With the own backend the
  budget in `r15` cost s1 +0.1 % (spikes/pinned.md:189-202), so this lesson belongs to Cranelift. (A-frame-in-registers,
  specs/archive/reviews/2026-10-28-frame-in-registers.md at 922dd838)
- [jit] [legacy] **Closed by the joint JIT design (Cranelift).** Guest registers or flags as tail-call arguments
  across chained blocks (6 argument registers, +10 % from one extra argument); lazy flags across chained blocks and
  QEMU-style lazy flag operands; register promotion inside regions (at best -3 % of S1 code). The own-backend spike
  finds the closing reasons no longer hold (spikes/pinned.md:205-213); see the pinned-register and flag entries.
- [jit-hot-path] **Pinned guest registers beyond one or two on x86-64.** A pin pays only when the value is computed
  into it (otherwise +1.4 to +2.8 %); with 5 callee-saved registers the gain is flat from N = 1 and falls from
  N = 3; r0 to r3 pins win on matmult (-9.3 %) but lose on crc32 (+1.1 %, +5.6 % with the budget pinned). Source:
  spikes/pinned.md:16-23, :207-217, :260-262.
- [jit] [legacy] **Spills in cold blocks are not free.** Stopping at a site by spilling the carried values gained
  S1 -4.6 % against a -5 % criterion whose ablation had no spill stores: in Cranelift a value used in a cold block
  costs about 23 k Ir of compile (8 % of the run). Measure spill stores in any such ablation. A second `decode` call
  site took it out of the dispatch loop (+25 Ir per dispatch). (A-tailless-stop,
  specs/archive/reviews/2026-10-28-tailless-stop-implementer.md at 922dd838)
- [jit-hot-path] [legacy] **Slow-path trampolines in the host default convention** cost 5 callee-saved saves per
  block plus hot-path spills (s5_matmult_int +20 %) even when never taken; Cranelift 0.136 has no `preserve_most`.
  Rows without slow calls (s1_coremark, s5_*) are the sensitive check. (A-adapter-direct-call)
- [jit] [legacy] **A per-site scan with BTreeMaps at resume sites** cost 25.7 M Ir in S4: track incrementally. An
  explicit resume test before decode cost +4 to +6 Ir per dispatch: measure the dispatch rows as well as S1 and S4.
  (A-tailless-stop)
- [jit] [legacy] **Translation cost under dispatch variants.** S4's compile stayed at -4.83 % in every dispatch
  variant; what moved it was not spilling the stopping slow op's own result (S4 compile -6.25 %). (A-tailless-stop)
- [jit-hot-path] **A fixed spill area zeroed per runtime** (512 KiB) cost 0.5 M Ir per runtime (callgrind counts
  `rep stosb` per byte; s4_startup +3.6 %, invisible on compile-first rows): size such buffers to what installed code
  needs. (A-tailless-stop)
- [jit] [legacy] **A dispatch-counted lockstep clock.** A change that removed dispatches (-90 %) slowed the lockstep
  worker in guest time (S1 +5.5 % while free-running S1 was -4.9 %): a lockstep figure depends on install timing,
  so pin the install timing (a fixed lockstep interval, regions off) before blaming the code. (A-lockstep-clock)
- [jit] **Learning a speculated site flushes the whole code cache.** Each learned site in flash flushed the whole
  cache (13 flushes in two iterations), which looked like a steady-state recompile (F 206 k against 21 k).
  Invalidate only the learning site's unit, or learn a unit's sites in one batch; measure past the learning phase.
  Source: spikes/core.md:285-289; decisions.md:359-361; spikes/mmio.md:219-220.
- [jit] **A guard learned only at misses** never learns words that don't expire: carry sites from the interpreter.
  Source: spikes/mmio.md:221-222.
- [jit-hot-path] **Fewer instructions without fewer cycles: a memory-form budget compare.** `cmp qword [rdi+B], imm;
  jl` doesn't macro-fuse on Zen 4, so native's Ir gain didn't reach the cycles; removing `setcc`/`movzx` pairs cut
  3.5 % of instructions but raised cycles 5 % in one run (unsettled). Check cycles on a quiet host before keeping an
  Ir-only win. Source: spikes/backend.md:386-402; decisions.md:109-111.
- [jit] **Dropping the interpreter tier.** Native compile at the first execution costs +58 to +64 % at start-up;
  compiling on a worker while the execution thread waits equals a main-thread compile at the second execution (no
  gain without compile-ahead); without the interpreter the loop-region former is gone (+15 to +41 % steady) or needs
  counters in compiled code (+4 to +7 %). Source: spikes/startup.md:13-27; decisions.md:565-572.
- [jit] **Static whole-image translation.** Dropped (human): an image holds data, and code runs from RAM and gets
  overwritten; compile-ahead goes through the normal units only. Source: decisions.md:579-581.
- [jit] **Poll fast-forward and loop-pattern detection.** A heuristic (R9); cross-instruction optimizations only for
  patterns proven common, exact on a miss, with their own oracle (R18). Source: decisions.md:41-42, :63-67.
- [jit-hot-path] **A per-access occupancy check for a rare condition** cost 24 Ir per action store (p4 +1.85 %):
  rare conditions go into the route's answer, at zero cost on the hit. Source: facts/lessons.md:162-164.
- [jit] [jit-hot-path] **Blocks going on across direct branches** (the direct translator, rule d3: at most one other copy
  of the target's code, cap 48; measured, not built). B and BL: cycles -0.5 %, no more than the floor of 0.5 %, and the CPU
  time of one-window runs +3.9 %. Conditional branches in the static guess too: cycles -2.3 % for -3.7 % instructions of a
  long run, nettle-sha256 +8.2 %, one-window runs +5.9 %, compiling +49 %, a stop every cycle up to +68 %. Without the
  copy rule the generated code gains 6.0 % but compiles 155 % more. Measured on a base with the flags' failed store
  forwardings (its cycles are about 1.7 times those of byte reads): look again after the memory-access milestone, not before. Source:
  specs/planned/vectors-and-speed/spikes/longer-blocks.md at `983c36404`, longer-blocks-bound.md; the human ended it, 2026-12-01.
- [jit] [bench] **A chain that retargets a jump the host has run** keeps the host's predicted target stale: 10 to 30 M
  decoder redirects (`bp_de_redirect`) and the window up to +23 % on the benchmarks that translate inside it. Ruled out
  as its cause, each keeping the state: the SMC clears, the dual mapping (one `rwx` mapping), the code's layout and
  aliasing, and batching the patches. The site is a NOP until the chain. A gate check of the counter guards nothing:
  whether a kernel triggers the state depends on its layout (the firmware of 7 December did, the next didn't).
  Source: specs/planned/memory-access/spikes/nop-exit.md and specs/planned/memory-access/nop-exit.md at `53b89502d`.
- [jit-hot-path] [bench] **Bytes extended into the assembler by value** (`out.asm.extend(NOP5)`, or dynasm's `.bytes`)
  in `exit_direct` made fat LTO stop inlining dynasmrt's `X64Relocation::write_value` into `VecAssembler::drain`: the
  Rust of every CPU-only benchmark's window +1.1 to +1.9 %, none of it in the changed function. Ruled out: the engine's
  side (the one jump writer, the patch at the site's start) and the label's order before the jump, each built with the
  old emission, `write_value` inlined. By reference (`extend(&NOP5)`) or byte by byte, it stays inlined: Rust -0.2 to
  +0.7 %. An `nm` of the runner for the symbol tells in one build. Source: memory-access feature 19.
- [jit-hot-path] [bench] **A `VecAssembler::finalize` instantiated with each engine** (the stubs' `asm.finalize()` in
  the generic `Engine::stubs`) lost the `!range` of the relocation's size byte under fat LTO once exceptions' run
  interface (b3e5df559) met memory-access's code: IPSCCP then gave `write_value` no argument ranges, its `buf[0]` bounds
  check stayed, its cost rose from 235 to 290 against the threshold 250, and it stayed out of line in every caller,
  `drain` too: Rust +1.5 % beyond the two sides' rises, the generated code equal. Ruled out by the rebase: the NOP's
  emission in `chainable` (byte by byte, or none) and `#[inline(never)]` on `chainable`. The stubs assembled in
  non-generic `stubs::assemble`, through the crate's one `finalize`, which the routines share, keep it inlined. Find
  the cause with LLVM's view, not by bisecting source: `RUSTFLAGS="-Cllvm-args=-pass-remarks=inline
  -Cllvm-args=-pass-remarks-missed=inline"` gives each call site's cost and threshold at the LTO stage (`-Cremark`
  shows only the crates' own stage), and `-Cllvm-args=-print-before=inline -Cllvm-args=-filter-print-funcs=SYMBOL` the
  callee's argument ranges and its callers' loads. Source: the rebase of exceptions onto memory-access.
- [jit-hot-path] [bench] **A small function more in `sim`, whose codegen units it moves.** One function that isn't generic
  (`Ranges::free`), called from the engine alone, changed how rustc splits `sim` into codegen units: dynasmrt's
  `PatchLoc::value` and `Vec::drain` came into the unit of `VecAssembler::drain`, were inlined there before the link, and
  the load of the relocation's size byte lost its `!range`, with the end of the entry above: `write_value` out of line,
  CoreMark's window +0.27 %, `membench-system-packets` +0.32 %, the generated code equal. `#[inline]` on the function
  takes it out of `sim`'s units. To see it in 2 s: `./x cargo rustc --release -p sim -- -Csave-temps`, then `llvm-nm` of
  the toolchain on each `*.rcgu.no-opt.bc`. Likewise a cold function beside its caller's module: the walk before a
  master's transfer cost the eager kernels of `dmabench` up to 1.5 % more in `memory.rs` than in `memory/master.rs`, beside
  the wake-up that calls it, by the caller's registers alone. (dma feature 10)
- [jit-hot-path] [bench] **One codegen unit for the release profile,** so that no split of `sim` decides whether
  `write_value` is inlined (the entry above): with the `#[inline]`s it would replace gone, CoreMark stays at -0.02 %, but
  `dmabench-periph` rises by 13.2 %, `-message-irq` by 7.4 %, `membench-registers-items` by 6.8 %. (dma feature 12)
- [jit-hot-path] **An access's record emptied off the common path alone** (`Bus::changed` in the quick access of a watched
  target): `sigbench`'s kernels +1.2 to +3.0 %, `membench-registers-timebase` +0.8 %; why is open. (dma feature 12)
- [jit-hot-path] **No walk of the agenda's tree where a master's slot is emptied** at its wake-up: each transfer's test for
  a model that is due then descends a tree that still shows the old head, and the eager kernels keep 2 to 3 points less of
  the leaner tree's gain. (dma feature 12)
- [jit-hot-path] [periph] **A callback's rare part out of its frame:** a callback whose rare part is a call gives its common
  part a frame. A view of its own for the rare part costs `membench-registers-items` 11.9 %, and `BenchFifo`'s read
  `#[inline(always)]` 8 points more than without it. (dma feature 12)

## JIT: condition flags
- [jit-hot-path] **N and Z in one slot** need a 64-bit word (N = Z = 1 is reachable through MSR, exception return,
  and the debugger); the zero-extending `mov r32,r32` per write cancels the saved store (code -0.87 %, S1 +0.02 %).
  Deferring in-block overwritten flag writes into cold-path pre-stores: code -0.85 % but code bytes +1.9 % and S1
  +1.06 % (translation); only 5.4 % of flag writes qualify. [legacy] S1's metric was about 75 % translation then, so a
  lowering change that adds IR or cold code had to beat its own translation cost. (A-flag-lowering)
- [jit] **Condition flags as SSA inside loop regions.** Keeping N, Z, C, V in SSA across region members removed only
  the flag stores: every slow-path cold exit and budget exit still wrote the flags back, so their computation stayed
  live around the loop (S1 +0.17 %, matmult +2.41 %, expected -4 to -6 %). Measure the ceiling (no write-back at
  all) before estimating a dead-flag gain; see the cross-unit entry below for the own backend's numbers.
  (A-region-flags, branch `archive/impl/a-region-flags`)
- [jit] **Cross-unit dead-flag hints and sinking flag stores into slow paths.** The ceiling of dead live-out flag
  stores is -8.7 % on CoreMark, but a sound hint reaches 0 to 40 % of them (exits before the overwrite need the
  flags); sinking in-unit stores into cold slow paths gains -0.2 to -1.1 %. Conditions from operands (-2.1 to
  -6.1 %) are where the gain is. Source: spikes/flags.md:13-26, :263-268.
- [jit-hot-path] **Packed NZCV and a QEMU-style lazy operand record on x86-64.** Packed saves 0 to 1 instructions
  per full write and loses 4 to 5 per NZ or NZC write (crc32 about +9 %); the operand record stores as many words as
  today and can't hold a partial update. Packed is an arm64 question. Source: spikes/flags.md:28-31, :195-211;
  decisions.md:252-254.
- [jit] [jit-hot-path] **N, Z, C, V packed in one word by `lahf` and `seto`** in the direct translator adds host
  instructions in every realistic case: +6.8 % of the bench window over all 20 benchmarks (+5.0 % with the bit holding
  NOT C), best case +2.0 % (+0.2 %). Most stores follow a `cmp`, where C is inverted and needs a `cmc`; a logic
  setter leaves C and V in their words, so the packed store must merge; a single-flag store (`Carry::Stored`) grows
  from 1 instruction to 3; `lahf` and `seto` clobber rax, live at 2.5 M of 8.2 M all-four stores, and `lahf` needs a
  mask for AF, PF, and its fixed bit. Even every all-four store one instruction shorter would gain at most 0.34 %
  (2.34 % with NOT C). Source: specs/planned/vectors-and-speed/spikes/state-fields-bound.md at `983c36404` (study branch
  `study/state-fields-bound`, 93e3bc465); the human dropped it, 2026-11-30.
- [jit] **A lookup table per place for the translator's flag tracker.** Looking each flag's place up in a table, in place
  of matching its enum, raised the compile instructions of the 20 benchmarks 1.2 % on the prototype. Handle the four places as the bytes of one `u32`
  (crates/sim-arch-armv8m/src/translate/flags/places.rs). Source: specs/planned/lean-compiler/flag-places.md at `983c36404`.

## Hot data layout
- [jit-hot-path] **A third variant next to a `NonZeroU32` payload loses the niche.** In a hot key enum
  (`Length::{Whole, Prefix(NonZeroU32), Step}`) it grew 4 to 8 bytes, the cache key grew, and each block lookup cost
  about +2 Ir (dispatch +1.15 %). Check `size_of` of hot keys when adding variants; encode extra cases inside the
  payload range. (A-jit-prefix-interp)
  - A niche-encoded `Step<u32>` in `Exit`'s tag made the loop decode the niche after a stack round trip, storing
    `Step` as WORD plus DWORD and reloading it as one QWORD (a likely store-forwarding stall; dispatch +2.4 %).
    An extra variant only won where it removed that niche, and cost S1 +1.3 % where the niche stayed. Taken
    instead: `#[repr(u8)]` on `Step` (explicit tag, one jump table; dispatch -3.55 %). (A-tailless-stop,
    specs/archive/reviews/2026-10-28-tailless-e1-check.md at 922dd838)
- [jit-hot-path] **Agenda keys as a bare `(Instant, u64)` with a sentinel** (16 B instead of the `Option`'s 24 B)
  regressed Ir on every row (+0.6 % s2, +4.4 % s3_timdma): the `Option`'s compare and `filter_map` code is cheaper.
  Do not retry. (A-layout-review) That was a queue of pairs; a tree of minima gains by one: its nodes as bare
  picoseconds, a walk that ends where a node keeps its value, 3.3 to 11.7 % of `dmabench`'s eager kernels (dma feature 12).
- [jit-hot-path] **Merging parallel arrays of different widths pads** (`pc: u32` plus `rest: u64` is 16 B, not 12 B
  per instruction); growing `Op` or `Step` (16 B against 12 B) also grows interpreter programs even when generated
  code is identical (s4_startup +4.78 %). Check `size_of` before merging such arrays or growing an op.
  (A-translate-alloc-2)
- [jit-hot-path] **Exact-sizing optimized ops** by a new `Vec` and a move cost +3.6 % Ir; `shrink_to_fit` about
  680 Ir per block: keep the slack. (A-translate-alloc)

## Measuring speed
- [bench] **Wall clock on a loaded host.** Under host load, criterion wall clock is noise; a wall-clock A/B on a host
  where other agents run callgrind gives no usable comparison, and SMT contention alone made a 7 % gap
  (spikes/backend.md:379-385). Compare callgrind instruction counts with fixed iterations, and keep wall-clock A/Bs
  for a quiet host. (A-jit-trust, FGPIO)
- [env] [bench] **Build-time measurement.** A compiler cache and concurrent edits make "clean build" timings
  meaningless: measure on a frozen copy, in a fresh `CARGO_TARGET_DIR`, with no wrapper (`RUSTC_WRAPPER=` empty).
  (A-small-debt)
- [bench] **A row moved in code the change didn't touch.** S3-timer +1.2 % came from LLVM no longer inlining closures
  and `collect` in untouched timer code (the release profile showed -0.9 %); a whole S3 delta was an inlining loss of
  one `extend`; a second caller of a shared function (`Signals::collect`) made LLVM inline a GPDMA walk into it
  (s3_timdma +2.37 %), and a separate one-pass visitor restored the code shape. A delta in an untouched function is
  not yet "layout": diff per-function self Ir of base and head, look at the inlining of shared functions first, and
  compare the release profile before blaming the changed path. (A-mmio-fuse, M2b-3b, A-lazy-timers)
- [bench] **Validate the whole benchmark result** (CoreMark's crcfinal), not only seed CRCs: a wrong result produced
  a benchmark number. (A-machine-1a-β)
- [bench] **A per-timer event-count tolerance from one simulator.** ±1 worked for QEMU and failed on Renode (0.4 to
  0.6 % drift): derive bounds from the firmware's own check. To validate a value-sensitive checksum on competitors,
  probe the actual register value with a tiny firmware first. (A-machine-1a-β)
- [bench] [machine] **A timer workload that saturates the core.** The S3 workloads (100 kHz IRQ) saturate a 4 MHz
  core (ISR about 36 of 40 cycles), so the exit check runs late and the exact IRQ count overshoots: check the cycle
  budget (period against ISR plus check) per platform clock before blaming wiring or adding tolerances.
  (A-machine-1a-β)
- [bench] [env] **"Same profile name" is not "same settings".** `--release` reads each tree's own Cargo.toml: force
  identical settings with `CARGO_PROFILE_*` on both sides of a wall-clock A/B. A base built from `git archive` has
  file mtimes at the commit time, which cargo's mtime fingerprints read as fresh: unpack with `tar --touch` and copy
  overlays without keeping mtimes. (A-machine-1a-β)
- [bench] **Cycles estimated from counted instructions and failed store forwardings** (0.259 and 11 cycles, fitted on
  one CPU). Once the code had no forwarding failures, the count was 0 on every benchmark and the estimate a constant
  times the generated instructions, blind to Rust; the wall time predicted from it was 18.1 points off in the mean, since
  work at equal instructions doesn't show. Count instructions, measure time, and scale only a measured time, marked as
  approximate. (bench-prediction)

## Machine: run loop, instants, and run splits
- [machine] **A commit phase that goes slot by slot** with lazily re-read changes let a higher slot's reaction to a
  lower slot's commit land in the same phase: results depended on registration order. A commit phase takes one
  snapshot of all pending changes, commits them all, then delivers, and delivers the committed value, not the
  current one. (A-machine-1a-β)
- [machine] **Non-generic seams for refusals and nested access.** Classify delivery kinds in non-generic code (one
  trait method per kind); run handlers through one non-generic `run(&mut dyn FnMut) -> bool` so the "slot is out"
  refusal is one covered path; keep immutable topology apart from the mutable shared state so nested accesses can
  hold both. [legacy] Policy state borrowed on legacy's window path lived next to `Shared`, not inside its map.
  (A-machine-1a-β)
- [machine] **A rule with two users changes in both.** A clock net-change rule moved for the machine's clock lines
  left each producer's own clock line taking every commit, so an A-B-A bounce restarted the producer's timers: two
  cycle grids for one clock. Test a bouncing source with a timer on its own output clock against a receiver's grid.
  (A-clock-net-commit)
- [machine] **A deferred effect must survive every early exit.** Deferring a committed clock change to the
  instant's quiet point left a window where it was committed but not applied, and the loop's round-limit exit
  dropped it. Every early exit keeps or applies what is pending; test commit, oscillation, next instant.
  (A-clock-net-commit)
- [machine] **A count kept outside the core** and compared with a core count must survive every core reinit, warm
  and cold; so must generation counters. (fpb-mid-block)
- [machine] [core] **A retired-instruction position too coarse for split runs.** (run total, "inside the run")
  couldn't tell two DHCSR reads in one run apart, and a run boundary between them changed the answer. The position
  changes at every instant an instruction can retire (run total plus the cycles up to the access) and never depends
  on where runs split; a flag set in a deferred handler is split-dependent at a snapshot, so count eagerly at run
  end; close the run record on the error path too. (A-core-scs-followups)
- [machine] **Catch-up from the due instant.** An instant's open that compared a trigger's timeline only at its own
  instant lost entries due before the slot's first later operation (a JIT run overran its deadline and a SysTick
  pend never ran); a run hook that booked only its own writes left the owner's key at the old head and the instant
  looped to oscillation. Process every change from its due instant up to the open, and book when the queue's head
  moved. (reactive-state phase 2)
- [machine] [legacy] **The core's accesses before the instant's hardware actions.** Changing only the run's budget
  and the step that runs events strictly before the CPU position broke split runs: a run up to `end` must also
  execute at `end` when an event is due then. (reactive-state phase 1)
- [machine] [legacy] **Restored inputs and their reactions** needed a "reacted once per handler" rule, or a reset
  reaction that replaces the model loops forever. (A-model-v3)
- [machine] **A static cycle check over event nets** at slot level rejects the legal UART loopback: such a check
  must accept a loopback. (reactive-state phase 3)
- [machine] [bench] [legacy] **Batching the instants due before the CPU position into one run-loop exit**: +0.4 to
  +1.1 %; the cost is the instants' own work. (reactive-state phase 3)
- [machine] [bench] [legacy] **Polled interrupt lines read by a scan** of every configured line per event: about
  8 k Ir per call, +41 % on s3_timer. Note the changed lines at the store and read only those.
  (reactive-state phase 3)
- [machine] [bench] [legacy] **The NVIC lines as framework-sampled inputs** on the processor clock: +23 % on the
  interrupt rows; polled lines recover it. (reactive-state phase 3)
- [periph] [bench] [legacy] **Waking a noted input's model for every change** in an entry of its own: +32.7 % on
  s3_timdma. Drain the noted reactions in the due entry's fire, and skip the wake when an entry of the model comes
  no later. (reactive-state phase 3) The rebuild measured it again on toy chips of the kernels' shapes: a slot-only
  update costs more per change than the reaction, +390, +473, and +665 host instructions on K4, K5, and K6; reactions
  stay (`specs/planned/connections/agenda-report.md` at `caefe55d3`, connections feature 5).
- [machine] [bench] [legacy] **A `dyn` host family for part build**: +1.67 % on p2, and after one narrowing still
  +0.5 to +0.7 % on p3 and the s3 rows; parts build through a typed registration. (reactive-state phase 3)
- [periph] [tests] [legacy] **End work through a `#[model]` stream wired to its own input** adds a sampling 1 ps
  later, so the work leaves its instant; a model warning is end work with no later instant. (reactive-state phase 3)
- [machine] [bench] [legacy] **Lone pins as consumers of their drive.** Each consumed timeline step got its own
  instant, about 14 k Ir per write (p4_gpio_bitbang 497 M against 32 M Ir per iteration). A lazy lone pin resolves
  at a read, a tap, the start, and a reset; its exact last level would need a "previous" step or an evaluation at
  every drive change (about 130 M Ir per iteration), so a floating lone pin reads the level of its last resolution.
  (reactive-state phase 3)
- [machine] [bench] **Interest decided by a scan per deadline; producers that schedule only while the line is low.**
  A scan of every device per deadline cost +2.9 k Ir per interrupt, more than the events it saved; conditioning a
  producer's next change on its current level cost a run exit per clear. Decide by one load and test of the enable,
  from an agenda. Source: spikes/mmio.md:178-185.
- [machine] **A transfer step made visible at its own instant.** A deadline at the step's instant s made the run
  loop spin (a hang); an access at s runs before the steps of s, so a step is visible from s + 1. Source:
  spikes/dma.md:158-159.
- [machine] **Splitting one single-core machine across threads** doesn't pay (thin evidence): offload translation
  and host I/O instead. Source: decisions.md:596-597; R15 at :51-53.
- [machine] [bench] **Logging every slow access for replay**: 3.7 to 7.3 % on the MMIO rows. Source:
  facts/lessons.md:165.
- [machine] [bench] **A posted store that copies the state.** 6.5 k Ir in one form, 59 k in a later one (`memcpy`
  and a full walk at landing); posts must stay off the paths no workload takes. Source: facts/lessons.md:166-168.
- [machine] **Pulled reactions (debts).** Eager reactions with the deadline lowered in place recovered 82 % of the
  pulled design's gain (s3_timer -14.7 %), so pulled reactions aren't needed. Source: facts/lessons.md:229-230.

## Time and clocks
- [periph] [time] **Fields a new time base makes constant**: remove them when rewriting a model's state; gates and
  coverage don't catch a field that is always 0 (SysTick's `synced`). (A-clock)
- [time] **A cache keyed by an epoch compare** cost about 60 Ir per call, as much as the 128-bit conversion it
  replaced: eager invalidation at the single place the line changes is the cheap form, and every clock-line change
  goes through that place. (A-tick-times)
- [time] **A lazy value converted at read time with the current clock.** A pin drive stored the write instant and
  computed the lag end at read time with the clock as it was then: with the clock off after the write the old drive
  held for the whole off time, and after a frequency change it came back for one cycle. Keep the write cheap but
  capture what the read needs at the write: the clock's time base at that instant. (A-machine-1b)
- [core] **A lazy freshness flag that misses paths.** Derived exception priorities recomputed behind a `fresh` flag
  were skipped by debugger writes, priority accessors, and JIT helpers before the first event. A lazy recompute
  needs a guard on every path; prefer recomputing at decode time, which leaves nothing stale and costs nothing on
  the run path. (A-machine-2)
- [periph] [time] **A clock mux over unanchored helper forms.** A mux whose arms build a clock form from scratch,
  with only the mux result anchored, restarted HSI16's grid on a switch back from PLL (an edge at 262 500 ps instead
  of the oscillator's 250 000 ps); the hardware oscillator keeps running while not selected. A mux selects only
  anchored clocks (a clock input or an anchored method). (reactive-state time spike)
- [periph] [time] **Same-instant order of a model's own timers** is not fixed by the framework: a lazy
  `advance(now)` processes everything due at or before `now` itself, in a loop, so the order doesn't matter.
  (A-machine-1a-β)
- [time] [bench] **A u128 division per clock conversion**: 6 per slot, `__udivti3` 90 Ir, about 80 Ir per
  interrupt; convert once per change of the clock. Source: facts/lessons.md:62-64.
- [time] [bench] [jit-hot-path] **An access's instant the optimizer can't drop.** The bus computes the instant of
  every access (`access_at`, memory.rs) and relies on the optimizer to drop it where no target reads it. The exact
  clock's 128-bit path out of line and able to panic kept it in every access: every plain store computed an instant,
  membench-registers' window +41 %, membench-code's +19 to +45 %. Panic-free, but with the engine's instant helpers
  out of reach of the crate that instantiates the access helpers (no `#[inline]`; small leaf functions inline across
  crates by themselves, and the clock's arithmetic made them larger), an opaque call stayed in each leaf of the bus's
  tree until LTO, and the leaves no longer folded: +2.5 % at 160 MHz. Keep the instant's arithmetic inline and free
  of panics and opaque calls. (connections feature 3)
- [periph] [time] **Timeline forms for discrete state.** `Step`, `Flag`, `Latch`, `Delayed`, and a
  register-composition builder went (R43): discrete changes are fields with triggers; only a running count and what
  derives from it is a timeline. Source: decisions.md:395-401.

## Core and exceptions
- [core] [machine] **Splitting the core's exception state into peripherals.** Before splitting a tightly coupled unit
  into peripherals connected by signals delivered at instant ends, list every multi-step synchronous sequence of the
  pseudocode (exception return, deactivate, tail-chain check, take; fault escalation; late arrival) and check each
  against the signal table. The NVIC and SCB exception state can't be a separate block when the core needs it
  several times within one step (the core and its NVIC stay one model, R38 Q5). (A-core-scs-split)
- [core] **Debug-event checks before the exception transitions.** Checks the pseudocode evaluates between
  instruction execution and `HandleExceptionTransitions` (monitorSteppingAllowed, haltSteppingAllowed) can't be
  computed after the transitions: capture the pre-transition priority and the "exception taken" flag explicitly.
  (A-core-scs-split)
- [core] [tests] **Every MON_STEP and C_STEP test needs a round trip**: step, enter the handler, return, check
  exactly one instruction ran. (A-core-scs-split)
- [core] [jit] **An exit kind is not an architectural fact.** Every `IndirectBranch` exit was treated as "exception
  return pending", but the engine raises it for every 0xFFxxxxxx target in any mode; a Thread-mode branch there
  completes and retires. The engine's exit target is a candidate; the core decides. A missing test because "the toy
  ISA can't express it" is not an exit: test it at the Thumb or machine level. (A-core-scs-followups)
- [core] [legacy] **gdbstub's `Target` owns the system** between events (a state machine typed by T); it can't hold
  a per-event `&mut dyn DebugAccess`. gdbstub depends on `managed` (0BSD only). Revisit with the debugger.
  (A-machine-1b)
- [periph] [core] **Interest keyed on "line disabled" loses pulses.** Skipping an output whose only consumer is a
  disabled interrupt line drops a pulse that rises and falls while disabled; a disabled Arm interrupt still pends on
  it. Interest may be off only while the interrupt is pending and inactive, or the producer answers "rose since t".
  Source: spikes/core.md:279-283; decisions.md:362-364, :379-380; spikes/mmio.md:70-71, :183-187.
- [core] [bench] **In-run exception stops: an ungated hook and a partial compiled entry.** The hook's call, not gated
  before building the bus context, cost +0.43 k per interrupt with the switch off; WFI alone loses 0.1 k; a compiled
  entry covering only the no-fault path is a second mechanism. Source: spikes/irq.md:24-28, :36-38, :280-281.
- [core] [bench] **A separate progress call per exception sequence**: p3 +8.7 %, s3_timer +11 %; running the
  sequence in the call that forms it cost -0.7 %. Source: facts/lessons.md:188-190.

## Peripheral models and served values
- [periph] [legacy] **A cached view over a plain register.** Plain registers changed by a direct JIT store without
  a notification, so a cached view over one went stale (MPU_RBAR over MPU_RNR). (A-regs-arrays)
- [periph] [tests] [legacy] **Cached value providers** must hold until the next state change or their expiry; a test
  model that demonstrated caching by serving a stale value was invalid. (A-regs-arrays)
- [periph] **A derive sees only the struct and an attribute only its impl**: bridge them (the derive emits a
  `macro_rules!` carrying the struct, the impl attribute invokes it with the method signatures). (A-model-fields)
- [periph] [tests] **A latency in a model's own clock cycles** needs a clock input the model tests drive; decide
  producer-side feedback clocks in the design. When the oracle tests cover only the write side of an access-size
  rule, the plan covers reads too or excludes them. A skeleton with generated code passes the coverage rule, or the
  generator exercises everything it emits. (A-machine-1a-β)
- [periph] [legacy] **A flag-gate bit that isn't UE-protected** (RTOEN) was cleanest as "arm only while the flag can
  be set; re-arm on every change of a gating bit at max(due, t_w + 1 kc)": no events while gated, no `elapsed`
  state. (A-machine-1a-β)
- [periph] **One register standing in for another** (DMAR-style windows) reuses the existing MMIO read and write
  path on the model itself (legacy: `mmio_write`/`mmio_read` on `self` from the alias's hooks, the value from a pure
  peek); a hand-written dispatch table duplicates generated code and drifts. A window read of an unmapped offset
  warns like a direct read. (A-u585-tim)
- [periph] **A shortcut flag set by hand next to the data it summarizes** (`RegDesc.plain` next to the write modes)
  is derived from that data, or guarded by a test over every table; a guard over one model is not enough.
  (A-machine-small-debt)
- [periph] [spec] **Framework synchronizers.** Sampling an input in the framework that the model's spec already
  synchronizes made the line arrive one cycle late (12 GPDMA oracle tests failed); sampling a requester's
  acknowledge cost +22 to +40 % on s3_timdma and failed TIM's DMA-acknowledge test, because the request falls in
  the acknowledge's instant. The framework adds no synchronizers: such inputs are polled. (reactive-state phase 3)
- [periph] [bench] [legacy] **Field cells as 32-bit cells per register word**: the same memo recordings as word
  cells and +1 to +2.6 % (multi-bit masks, 32 times the rows visited at a reinitialization), since the hot recordings
  come from read hooks that read the whole word; in the parts, lanes of 32 cells spread a read set over 16 times more
  dirty words, and a dense layout per block didn't win it back (kept at about +4 % on p4_gpio_bitbang).
  (reactive-state phase 3)
- [periph] [bench] [legacy] **Dropping a lane-celled block bit by bit**: +170 k Ir on s4_startup; record one
  replacement per word. (reactive-state phase 3)
- [periph] **A trigger memo that reads no cells** is evaluated at every commit; if the commit reports a move each
  time, the owner's settle loop re-commits exponentially: "changed" is decided by value. (reactive-state phase 3)
- [periph] [bench] [legacy] **A register write whose field methods see the register from before the write**:
  restoring the old fields after each method cost +12.6 % with two methods and +28.6 % with four; the built form
  merged the register's own field writes into one pending word, stored once at the end of the write.
  (reactive-state phase 3)
- [periph] [gate] [legacy] **Stripping request types from unmodeled registers** didn't cut the build cost of the
  default stubs: 62 generated `#[model]` modules took a clean debug build from 7 s to about 28 s, and the cost is per
  module (a data point for the rebuild's macro). (reactive-state phase 3)
- [periph] [machine] **A cap at the handlers' last write masks is unsound.** Capping a served value by the last write
  masks of the handlers misses a handler whose writes depend on its data (the core spike's cap case 21 fails under
  it). Cap by static may-write sets derived from each handler's body. Source: spikes/core.md:17-18, :65-66;
  decisions.md:302, :337-338.
- [jit-hot-path] [periph] **Forcing served words into the run deadline ("idea 2").** Saves 4 Ir per read but costs a
  run exit per acting write that marks the word (net 1.4 Ir per poll), and gives wrong results for a word with a
  state-dependent read effect (COUNTFLAG, WRAP). Source: spikes/mmio.md:130-141; decisions.md:235-236.
- [periph] [bench] **Memoization where each read follows a watched write.** Served values lose at one read per
  change: GPIO follow 762 against 534 Ir per access; break-even about 1.4 reads per change. Source:
  spikes/mmio.md:150-155, :163-166.
- [periph] [bench] **A watched mark that scans the device's words**: 221 Ir per mark against 25 for a direct per-word
  expiry; precompute the field-to-words list (static dependents). Source: spikes/mmio.md:157-162;
  decisions.md:233-234.
- [periph] [bench] **Unregistering an expired served copy at its first notification** cost +200 on the width row;
  never unregistering costs a notification per FIFO pop; mark at the first, unregister at the second. Source:
  spikes/core.md:270-273.
- [periph] [bench] **A view and a delivery per pin**: about 125 Ir per changed pin (E with 16 pins 542); pins as
  register fields delivered from the write mask cost about 85, 50 of it the host attachment. Source:
  spikes/core.md:247-249, :274-277.
- [periph] [bench] **A FIFO's arrivals taken in by each of effect, view, and pop**: three take-ins per pop (D 467 Ir);
  once per operation, with the next arrival kept as an instant, gave 341. Source: spikes/core.md:23, :160,
  :230-232.
- [periph] [bench] **An eager FIFO model (an event per arrival) with its interrupt off.** Lazy, the H ring dropped
  from 9.9 k to 3.7 k and the kernel guard from 356 k to 94 k. Source: spikes/dma.md:174-175.
- [periph] [bench] **A disabled cache that still answers "hit"**: a disabled ICACHE answering "hit" cost s1_coremark
  +16.4 %; what takes no part must cost nothing, even per block. Source: facts/lessons.md:130-131.
- [periph] [bench] **A per-operation loop over a model's width.** GPDMA has 1 526 cells; output arrays visited whole
  made s3_timdma +122 %: loop over what changed. Source: facts/lessons.md:191-193.
- [periph] **A handler context whose only service is a `now()` token.** `Ctx`/`Now` (R37) had no service left once
  the instant lived in the operation record; handlers are plain `&mut self` (R39). Source: decisions.md:269-272,
  :315-316.
- [periph] **An open set of served-value forms.** R22 (forms addable anywhere) was superseded by R40.1: forms are
  closed in the framework; a behavior they can't compose becomes a new framework form with its brute-force oracle.
  Source: decisions.md:320-321, :602-603.

## Peripheral models: DMA
- [periph] **Model-wide expiry of a DMA's words.** A `CTRL` write expired every channel's served words (+450 to
  +810 Ir per write); per-channel next changes expire only their own. The write cost then grows with the active
  channels (refresh and dry run loop over them). Source: spikes/dma.md:21-23, :120-137, :190.
- [periph] [jit] **One mechanism for DMA page visibility.** Page flags win where the CPU rarely touches the
  transfer's pages (H periph 2.0 k against 6.5 k per beat), the agenda per step where it touches them often (a CIRC
  ring on the stack page 286 k against 566 k); break-even about 14 CPU accesses per step interval. Host page
  protection is out (R4). Source: spikes/dma.md:12-16, :61, :186-189.
- [periph] **An unbounded dry run of a transfer schedule.** An infinite linked list or a CIRC ring cost a 4 096-step
  dry run per prediction; bound it by closed forms. Source: spikes/dma.md:168-173.
- [periph] [bench] **A DMA's next slot as a planned event.** GPDMA planned its next slot before the requester lowered
  its request: a third instant per request (s3_timdma +15 to +36 %); derive the slot from the request lines. Source:
  facts/lessons.md:185-187.
- [bench] [time] **Renode's virtual time as the clock of an access** (`cpu.SyncTime()`, then `ElapsedVirtualTime`) lags at
  0.01 to 0.1 % of the accesses, by up to a quantum of 10 000 instructions: `tlib_execute` hides the instructions of its
  earlier legs until it returns. The instant is `ExecutedInstructions` plus the time slept
  (specs/planned/dma/dmabench-device.md at 70e57ea9b, "Renode's virtual time lags"). (dma feature 3d)
- [bench] [time] **An event every 10 instructions while a line is high,** against Renode's sleep with a pending
  interrupt, cost 160 times the wall time while a line stayed high. One event at each `WFI` and `WFE` closes the same gap
  (specs/architecture/bench-competitors.md, "The hosts"). (dma feature 3d)

## Tracking and memoization
- [periph] [machine] [bench] **Per-cell tracking of every model on the access path.** Cells with ids for every field,
  read sets as lists, reader lists per cell, and a session with a write log and a drain around every operation made
  the pattern rows 3 to 35 times slower (P1 12.2 M to 432 M Ir per iteration); tracking was 62 to 93 % of each run.
  Measure a tracking mechanism on the hot rows before planning it. [legacy] Branch `study/reactive-state-phase1`
  (e9c0fb33). (reactive-state phase 1)
- [periph] [machine] [bench] **The data structure wasn't the limit, the access path was.** Bit masks instead of read
  sets and reader lists, sessions off the access path, and register cells per word brought the rows to +90 to
  +200 % and stopped there: the cost left was three operations per access, each taking its slot's dirty row,
  register reads that read the time, and model-side work the cells brought in. Count the operations per access
  first. [legacy] Branch `study/reactive-state-mask-spike-3` (af9ef4a4). (reactive-state phase 1)
- [periph] [bench] [legacy] **A watch filter at the take**: every operation that wrote a cell ran a take (P4 34 k
  takes per iteration at about 120 Ir), where testing the watch at the write with one load left an unwatched write's
  row clean; against that, P2 +10 % to P4 +26 %, in every cell encoding. A thread-local mirror of the watch tested at
  the write brought the rows to +2 to +8 %. Decide "does anyone care" at the write with one load.
  (reactive-state phase 1)
- [periph] [bench] [legacy] **Inlining the recorder's take body**: LLVM inlined it into the `LocalKey::with` closure,
  not the caller (s2_const +165 k Ir per iteration); a take loop over `list.get(start..n)` cost 4 Ir more per take
  than `take(n).skip(mark)`; one thread-local access for install and enter gained nothing. (reactive-state phase 1)
- [periph] [bench] [legacy] **A drain that ANDs every memo's mask** at each closed session is worse than reader
  lists on wide models with many memos (s3_timer 8.9 M against 6.5 M Ir per iteration). (reactive-state phase 1)
- [periph] [bench] [legacy] **Deferring memo marking** to the collect behind a lazily checked pending mask saves
  little and adds an AND to every memo check (s3_timdma +20 %). (reactive-state phase 1)
- [machine] [periph] [legacy] **A route walk reading a model cell without its table.** A route walk behind a
  bus-clock gate read a slot's input cell without naming the slot's table, so the recorder filed it as a machine cell
  and a gate-off write never flipped the routes behind it: every model-cell read inside a route walk names its
  slot's table. (reactive-state phase 2)
- [periph] [bench] [legacy] **Memo and recorder tuning, measured and reverted**: resetting a memo's red streak only
  from its second green answer (p1 +1.6 %); building the served set on every pure read and an out-of-line `bits_in`
  (p2 +15 %, p4 +8 %); `#[inline]` on generated anchored accessors, settling memos before the run-hook tests,
  skipping a latch source's next set (no gain, or a gain paid by other rows); a run hook as a quiet operation (the
  open moved, s3_timer +4 k); a fast path in `mark_word` (+14 k); `#[inline]` on `Anchor::edge_after` (p4 +0.3 to
  +0.5 M). (reactive-state phase 2)
- [periph] [jit] [legacy] **Register views on the route's keyed entry**: every cell change relearned the route (s2
  28 to 1 027 learns, +60 %), so views get their own entry; a view for every green memo costs more in registration
  than a read polled a few times saves (a view only after 16 green answers); scanning all 256 entries for expired
  views cost 1.5 M Ir per iteration on p3. (reactive-state phase 1b)
- [machine] [jit-hot-path] [legacy] **Register image spikes.** The fast path is a few instructions; every
  indirection shows as 10 to 20 % (facts/lessons.md:110-124):
  - a per-block slot table into a span-ordered image (a load per access): P4 +20.2 %; each slot became a constant of
    the block type;
  - trying a view after every routed read: P1 +49.5 %; a doubling wait per image entry instead;
  - testing the image again in the slow path after generated code tested the kind byte: 1.2 to 1.4 M Ir per
    iteration; the decision rides in the slow call's info word;
  - kinds per image instead of per mapping: an alias behind a refusing front would be served directly (a design
    hole); kind bytes per mapping;
  - a fixed 20 KiB image per block, built per element, on a board built per iteration: S4 +22.9 %; pages from a
    `const` zero page;
  - store kinds rechecked by an epoch after every operation over every slot (a loop over models per operation); a
    store kind cleared when the watch gains its word;
  - page groups as a `Vec<Vec<usize>>` indexed from the page entry: P1 +19 %; the entry names the first image and a
    chain the others; walking a shared page's chain out of line: P1 5.06 M against 4.98 M;
  - the formula inside `image_load`: LLVM outlined the whole image test from the trampoline, P1 +15 %; the formula
    got its own out-of-line function. (reactive-state phase 1b)
- [machine] [jit-hot-path] [legacy] **Routed-path speed, measured and reverted**: `#[inline(never)]` on
  `Grants::pending`, an out-of-line `register_walk` or page registration, a deferred hand-over flag, and `Flips`
  built once per walk (each made s3_dma slower); copying the route out of the cache before the `dyn` call (P4
  +0.04 M) or computing `core` after it (+0.14 M); `try_view` out of line (about 43 Ir per routed read) or inlined
  (P2 +0.9 M); returning the formula case to the caller or matching an enum in `image_load` (about 12 Ir per serve);
  a closure capturing the cycle in the trampoline (P1 +3.6 %). (reactive-state phase 1b)
- [periph] [bench] **A general incremental-computation library (salsa) on the access path.** salsa 0.28.5 cost 10 to
  25 times the hand-written mechanism, holds locks on the hot path, keeps state outside the model, and has no expiry.
  Source: facts/lessons.md:99-101.
- [periph] **Declared write sets, and declared read sets per view.** Writers are hubs (one USART CR1 write changes
  20 of 34 cells), so writer-side declared sets fail; static declared read sets cost a narrowed context per view in
  the model API and were replaced by reads recorded while a view runs (R35). Source: facts/lessons.md:83-85;
  decisions.md:255-263.
- [periph] [bench] **A read cache before the time model.** Memoization without expiry doesn't pay for the hot reads,
  which depend on time: the register image before the time layer was P1 +13.7 %, P4 +8.1 %, no row faster; every
  memo went "direct". Source: facts/lessons.md:86-88, :115-117.
- [periph] **Heuristics that switch memoization on and off.** Credits, red streaks, and direct-memo causes were
  added to win back speed lost by a finer mechanism and removed later: a symptom of tracking at the wrong
  granularity. Source: facts/lessons.md:89-93, :260-263.
- [periph] [bench] **A dependency tree with cutoff inside a model.** The cheapest cutoff skipped nothing in any row's
  steady state and cost 12 to 13 Ir per action; flat marks are enough. Source: facts/lessons.md:97-98.

## Gate and tools
- [tooling] **sccache in CI** saved 30 s to 45 s of a 7 min 47 s cached run (gate 434 s to 391 s; `compile` and
  `bench` faster, coverage untouched): sccache refuses incremental builds, and the coverage build must be incremental
  (see "Coverage"), so the wrapper would need a second rule, and its 687 cache entries (482 MB) sat beside the 1 GB of
  tools and crates. Source: ci milestone, runs 48585219833 and 48586749171; the earlier native spike,
  specs/planned/process-tooling/spike-native-cache.md at `983c36404`. (ci)
- [tooling] **`Swatinem/rust-cache` in CI** restored its 437 MiB of compiled dependencies (`compile` rebuilt 17 crates of
  82) but showed no gain over the runners' spread: the gate took 487 s on an Intel Xeon Platinum 8370C against 434 s
  without it on a Xeon 6975P-C, and 405 s still empty on an AMD EPYC 9V45; five runner CPUs moved the gate by about
  20 %, more than the dependencies cost. Source: ci milestone, runs 48598617411 and 48600416469. (ci)
- [gate] **Suppressions and allow-lists.** A noise rule that suppresses a hit logs what it suppressed. Allow-lists
  read from the base ref made a first or moved list count as empty; the gate reads them from the working tree and
  the review sees their change in the diff (R57). (A-machine-1a-β)
- [gate] **Validate a new gate rule against real past histories**, not only synthetic cases. (A-machine-1a-β)
- [gate] [tooling] **`shutil.rmtree(..., ignore_errors=True)` before `mkdir`** hides a failed delete, which surfaces
  later as FileExistsError: delete with a chmod retry and fail loudly. (A-machine-1a-β)
- [gate] [legacy] **A gate result cache's key** must hold every input a stage reads, including what it reads from a
  base ref; refs that move without the tree changing stay out of the key. (A-gate-reuse)
- [gate] **A path-based skip list** needs a grep of every module the tests import for repository-file reads, not only
  the test files: a tool test that read a data file through a helper module would have been skipped when only that
  file changed. (A-gate-stage-select)
- [gate] **clippy `excessive_nesting` on nested test loops**: flatten the combinations with `flat_map`.
  (A-machine-1a-β)
- [gate] [tests] **`cargo fmt` rewrites oracle test files** in its package, which the oracle check then flags.
  (A-machine-1a-β)
- [tooling] **A `pgrep -f` wait loop matches its own command line**, which contains the pattern, and never ends (two
  loops spun for about 50 minutes; eight agents' loops ran for hours after their agents reported). Wait by PID, on a
  marker file the script writes, or with a bracket pattern (`pgrep -f '[x]/verify.sh'`). (A-handler-requests,
  reactive-state phase 2)
- [tooling] **Copying a cargo `target/` between checkouts while keeping timestamps** (`cp -a`, reflink) is unsound
  for path crates: cargo decides freshness by mtime, so a worktree whose sources are older reuses foreign artifacts
  ("Finished 0.00s", old code runs). A swap by rmtree and rename is not atomic. (A-warm-target)
- [tooling] **A tool that globs its output directory** must clear the files it is about to produce, or a reused tag
  mixes runs (callgrind per-thread files from an earlier run won over a new one). Take tool arguments from the
  gate's constants, not literals. (A-profile-tool)
- [tooling] [env] **cargo tracks registry crates with CheckDepInfo**, not Precalculated: "registry is mtime-free"
  holds only after decoding dep-info. Build-script state can name the absolute target path (unicorn's CMakeCache,
  generated-files.rs), which also explains compiler-cache misses (spike-native-cache.md:56-60). (A-warm-target)
- [tooling] **Editing by line number** with `sed -i` silently failed: use an exact-text edit. Host profiling with
  `perf` runs through `./x perf`; callgrind gives instruction counts. (A-machine-1a-β)
- [tooling] **Python's tarfile `data` filter on the QEMU source** rejects an absolute symlink in the archive: unpack
  with the `tar` filter. Source: decisions.md:632-633.
- [tooling] [tests] **cargo-mutants' rebuild per mutant.** A mutant of `sim` or of the ISA rebuilds most of the graph,
  since the dev-dependencies cross: `sim`'s caught mutants took 1408 s of build against 56 s of test, and the
  exceptions milestone with the ISA, the engine, and the model in scope came to about 1.5 h, against 38 min for its
  2280 mutants in cargo-gamma's one build. (`specs/planned/mutants/spikes/gamma.md` at `53b89502d`)
- [tooling] [tests] **cargo-gamma in the dev profile or under nextest.** In the dev profile the watchdog aborts tests
  the load slows, and cargo-gamma counts every failure as a kill: 13 mutants killed there survive optimized (a
  `Debug` string killed after 66 s, a reversed table after 19 min). Under `--nextest`, a process per test costs 0.2
  to 0.7 s, and its baseline trips the watchdog (`fp_nocp` past 300 ms of CPU). The mutation run uses an optimized
  profile with debug assertions and cargo-gamma's own runner. (`specs/planned/mutants/spikes/gamma.md` at `53b89502d`)

## Builds and the environment
- [env] **`./x env` doesn't inherit the caller's environment**: set variables inside (`./x env env VAR=x <cmd>`), or a
  measurement silently runs the default twice. (A-machine-1a-β)
- [env] **The scratchpad isn't mounted in `./x env`**: put helper scripts for a containerized build under `target/`.
  (A-machine-1a-β)
- [env] [legacy] **`cargo build -p <proc-macro crate>` alone failed**: syn's `clone-impls` came only through feature
  unification; build with `--workspace`. (A-clock)
- [env] **A `#[path]` attribute on a child of an inline module** in a non-mod-rs file resolves under
  `src/<file>/<inline>/`, not next to the file. (reactive-state phase 3)
- [env] **`SCCACHE_BASEDIRS` for Rust (sccache 0.18)** does nothing: the Rust hash key includes the cwd, `CARGO_*`
  variables, and `OUT_DIR` as they are; base dirs apply to C and C++ only. Source:
  specs/planned/process-tooling/spike-native-cache.md:47-53 at `983c36404`; decisions.md:483.
- [env] [bench] **A shared compiler cache across worktrees.** One shared sccache: 69 % hits, about 3 % saved; a fixed
  path per build: 100 % hits, 10 % (dev) and 15 % (gate) saved, because 216 test, bin, bench, and proc-macro units
  link and are never cached; Unicorn's cmake runs without a launcher. Plain native cargo without sccache (R50).
  Source: specs/planned/process-tooling/spike-native-cache.md:21-46 at `983c36404`, :62-65, :100-106; decisions.md:481-488.
- [env] [tooling] **An sccache server started by plain cargo** starts in the agent's own cgroup (no cap, no nice) and
  lives until its idle timeout; a socket under `target/` fails on a fresh tree. Source:
  specs/planned/process-tooling/spike-native-cache.md:74-82 at `983c36404`; decisions.md:475-477.

## Driver-module firmware and hardware tests
- [hw] [tests] [gate] **nextest filters for a binary that doesn't exist yet** (`binary(props)`) fail with "no binary
  names matched": add a profile only together with its test binary (hardware/fw/.config/nextest.toml).
  (hardware-capture-fw) Superseded: a test class is its test target, `test = false`, and nextest needs no filter. (fast-tests feature 6)
- [hw] [tests] [env] **Liveness flakes in tools/hw/test_hw.py** were not unreaped zombies (the container's `--init`
  reaps orphans) but a 5 s poll deadline under load: wait for the process (a child subreaper and a blocking
  `waitpid`, or a status file the parent writes) and assert how it ended; never a longer deadline.
  (hardware-capture-fw)
- [hw] [env] [gate] **A second cortex-m-rt binary without a device PAC** doesn't link when built in one cargo call
  with `fw`: feature unification turns on cortex-m-rt's `device` feature (from embassy-rp), which needs `device.x`
  and `__INTERRUPTS`. Give the image its chip's PAC with `rt` (fw-target-test: `stm32u5` with `stm32u575`).
  (hardware-capture-fw)
- [hw] [tests] **`probe-rs debug --connect-under-reset` can't show the halt at the reset vector**: its debug server
  halts the core to set its vector catches and resumes it. Read the PC through DCRSR and DCRDR from the session that
  attaches under reset (hardware/fw/host/fw-host/src/hardware_test/swd.rs `under_reset`). (hardware-capture-fw)
- [hw] [tests] **An LED code for an error that the host's next request ends shows nothing.** In `fw-dap`, OpenOCD
  sent a `DAP_Connect` before each line-reset retry (about 400 in one failed `init`), so the LED never showed the
  error; the LED shows no SWD error, and the host reads it over USB (hardware/fw/README.md "LED and watchdog").
  (hardware-capture-fw)
- [hw] [coverage] **A branch in a function generic over a closure** failed gate statement 4: see the llvm-cov entry
  in [Coverage](#coverage-llvm-cov). (hardware-capture-fw)
- [hw] [tests] **A fake tool written as a shell script left orphans** in the subreaper tests: when the test kills the
  shell, a helper it forked (`mv`, `sleep`) becomes the test's unreaped child. Write the fake as one process without
  children, or one that never waits for its child, so the kill under test is the only thing that ends it.
  (hardware-capture-fw)
