# Failed approaches
Entries start with area tags in square brackets (the workspace agent passes the entries whose tags match an item (`./x failed --tags`)). Vocabulary: [jit-hot-path] [jit] [core] [isa] [machine] [periph] [tests] [docs] [gate] [bench] [env] [process] [spec].

(none yet)

## Phase 0 spec pilot (USART)
- [spec] Citation verification alone is not enough: two wrong claims (A-043 "TXE stays 1", B-017 STOP decode)
  passed the verifiers; only the disagreement between the two independent planners exposed them.
- [spec] Planners wrote exact timing instants the RM does not give ⇒ need one approved timing convention.
- [spec] Planners split requirements at very different granularity (A 91, B 123) ⇒ extractors need a rule.
- [process] [env] Agent sandbox: no shell-variable paths, no `cd` into other checkouts; use literal absolute paths.
- [env] [spec] pdftotext via `./x env` on a copy under /cache/scratch; page footers "NNNN/3651" give reliable pages;
  rotated register-map tables don't convert — take reset values from per-register sections.
- [spec] stm32-data usart_v4 is shared across families; not authoritative for U5 field presence.

## Phase A agent hygiene
- [process] [env] Benchmark agent left `tail -f` on its log running after hand-back ⇒ agent stuck as "waiting on background
  work"; orphaned after its worktree was removed.
- [process] [env] L1 agent's exploratory QEMU gdb probe looped forever on `recv()` == b"" after QEMU died (no EOF handling,
  no timeout) ⇒ 99 % CPU for 51 min (also distorted the noisy benchmark baseline).
- [process] [env] Rule: handle EOF/timeouts on oracle/probe sockets; kill child processes and containers on exit; stop all
  background monitors before handing back.

## Loader tested only against generated ELF fixtures (A-loader-semihost attempt 1, 2026-10-18)
[tests] Synthetic fixtures passed; real linker output (Cube, Zephyr) has filesz-0 PT_LOAD segments sharing a flash
p_paddr, so 6 corpus images failed with Overlap. Test parsers/loaders against real corpus artifacts, not only
hand-made inputs.

## Branch claimed rebased but wasn't (A-signal-path, 2026-10-18)
[process] Implementer reported "rebased on spec" but the branch was 9 commits behind main; review hit a conflict. Before
handing back, check `git merge-base --is-ancestor main HEAD` (or the current spec head) and say which head you used.

## Disputed pseudocode step (A-core-m attempt 1, 2026-10-18)
[core] [spec] [process] Correction: the review finding was wrong — the step is guarded by `HasArchVersion(Armv8p1)` in DDI0553, so it
does not apply to the Armv8.0-M M33; the distilled core ref had dropped the guard. Lessons: (1) transcription items diff each
function's step list in crates/sim-cortex-m/spec/ref against the code; (2) reviewers check disputed findings against the primary source
(incl. architecture-version guards), not only against the distilled ref; (3) pdftotext runs only in the env image — mount the
source cache read-only.

## Handle-to-module binding without owner binding (A-jit-debt attempt 2, 2026-10-18)
[jit] Unique generations tied code handles to a module, but `Runtime::code()` exposed `&mut CodeModule`, so modules could
be swapped between runtimes (mem::swap) and code with baked host pointers ran against freed memory. In the unsafe
crate, audit every `&mut`/owned accessor: soundness arguments must hold under mem::swap/replace.
- [process] A clean `git rebase` can still produce a duplicate TOML key in Cargo.toml when both sides add the same
  workspace dependency at different lines (A-jit-debt re-review): grep for duplicate keys after rebasing.
- [periph] A cached `view` must not depend on a plain register: plain registers change by direct JIT store without a
  state-change notification (A-regs-arrays attempt 1, MPU_RBAR view over plain MPU_RNR).
- [periph] [process] Do not add a second generator for an artifact an existing generator already produces (register_block! next to
  svd2regs, A-regs-arrays attempt 1): extend/share the existing one or escalate.
- [gate] [tests] llvm-cov's file summary counts the best single instantiation per generic function: moving a test reaching an
  error path into another crate-internal type parameter drops coverage although every line runs; random
  proptest seeds then make the coverage ratchet flaky (A-jit-trust). Keep coverage-bearing proptests on fixed
  seeds, random exploration in separate tests.
- [bench] Under host load, criterion wall clock is noise; use cachegrind instruction counts with fixed iterations for A/B.
- [env] [bench] Build-time measurements in the dev container are confounded by sccache and concurrent worktree edits: measure on
  a frozen `git archive` copy with `RUSTC_WRAPPER=` empty (A-small-debt).
- [jit] Merging an unsafe crate into a larger crate as a module widens every `pub(crate)` field/constructor of runtime
  types from "the unsafe crate" to "the whole crate" (A-jit-trust attempt 1: forgeable CodeHandle::entry).
  Narrow to `pub(super)`/private so SAFETY arguments don't depend on safe code elsewhere.
- [periph] [tests] Cached value providers must satisfy "value holds until the next state change or `until`"; a test model that
  demonstrates caching by serving a stale value is invalid (found by the debug view-cache check, A-regs-arrays 2).
- [periph] A derive sees only the struct and an attribute only its impl: bridge them (derive emits a `macro_rules!`
  carrying the struct, `#[handlers]` invokes it with the method signatures) (A-model-fields 2).
- [process] [docs] Don't drop a spec'd feature by rewriting the decided paragraph; escalate instead. When removing an API concept,
  grep docs for every form of it (A-model-fields attempts 1-2 were both rejected for stale docs).
- [gate] [tests] Const fns evaluated only inside `const` items count as uncovered in llvm-cov: give new framework const fns a
  runtime call in a test (A-model-fields 3).
- [env] [gate] `cargo build -p sim-regs-macro` alone fails (syn clone-impls only via feature unification): build with
  `--workspace`. `?` on impossible paths creates uncovered regions; restructure (A-clock).
- [periph] [tests] When rewriting a model's state for a new time base, remove fields the new design makes constant: gates and
  coverage don't catch a field that is always 0 (A-clock 1, SysTick::synced).

## A-machine-1 attempt 1 (2026-10-19)
- [tests] [machine] Run-splitting tests with coarse slices and only `now`/IRQ-count comparison hid accumulating `run_for` overshoot
  (1 µs slices drifted 26 µs over 300 µs). Split-run tests must use fine slices and compare full state; run ends
  must be absolute times.
- [tests] [docs] A test named after behavior that contradicts the design ("interrupt taken while the clock is off") locked in
  the bug; check test names against the design doc when authoring.
- [jit] [machine] Timer catch-up inside a JIT slow path without guest-memory access made bus-master results depend on where blocks
  end (block-layout-dependent behavior).
- [gate] [tests] llvm-cov counts the best single copy of a function per generic instantiation and per test binary: generic
  builder code must not branch; one function must not be covered half by unit and half by integration tests.

## A-core-scs-split attempt 1 (2026-10-19, blocked before code)
- [core] [machine] Before splitting a tightly coupled hardware unit into peripherals connected by signals delivered at instant
  ends, list every multi-step synchronous sequence of the pseudocode (exception return → deactivate →
  tail-chain check → take; fault escalation; derived late arrival) and check each against the signal table.
  The NVIC/SCB exception state cannot be a separate block when the core needs its updated state several times
  within one `on_exit`.

## A-core-scs-split attempt 2 (2026-10-19, rejected: DebugMonitor stepping)
- [core] Debug-event checks the pseudocode evaluates between instruction execution and HandleExceptionTransitions
  (TopLevel: monitorSteppingAllowed, haltSteppingAllowed) cannot be computed after `handle_exception_transitions`
  in `on_exit`; capture the pre-transition priority and the "exception taken" flag explicitly.
- [core] [tests] Every MON_STEP / C_STEP test needs a round trip: step, enter the handler, return, check exactly one instruction ran.
- [gate] [tests] Region coverage scores generics per instantiation and counts implicit else regions: prefer one exhaustive match.

## A-model-v3 attempt 1 (2026-10-20, rejected: test weakened)
- [tests] When rewriting tests around a changed API (`ClockLine::update` → `arm`), move each assertion to where its
  behavior now lives instead of deleting it with the helper; 100 % region coverage does not catch a lost
  saturation check when the fallback is an eager `unwrap_or` argument.
- [tests] [gate] A generic `Instance<M>` method with a branch needs both branches covered by one test model (llvm-cov counts the
  best instantiation).
- [periph] [machine] Restoring inputs and running their reactions needs a "reacted once per handler" rule, or a reset reaction that
  replaces the model loops forever.

## A-core-ppb attempt 1 (2026-10-20, rejected: test dropped)
- [tests] [core] When block tests are folded into a merged model, register values that live only in descriptor data (ID, MVFR,
  constant registers, write masks) need explicit assertions to carry over; coverage does not notice when they are
  dropped.
- [gate] [tests] A const-dependent branch in a generic trait default is scored per test binary: cover it with a model in the
  same crate's unit tests.
- [gate] Check argument counts (≤5 lint) when deciding a signature.

## A-u585-periph-S4 reconciliation (2026-10-20, lessons)
- [spec] [tests] Storage, reset values and access rules are always `v1: in` (P5): a `stub` test of implemented storage would pass.
- [spec] Planners missed set-only ("rs") bits and access-size restrictions: a per-field access-type diff (RM vs SVD)
  belongs with the extractors.
- [spec] [periph] The U5 SVD is a family superset: check the RM's per-device reset values for every ENR/CFGR register.
- [spec] [tests] Spec review rejected attempt 1: when the reconciler declares bits reserved (port I pins 8..15), every "per port"
  loop in other tests must respect the masks; when an open item is resolved, search every test for the affected
  output; tests of `in` requirements must not depend on stub behavior staying absent.

## A-u585-periph-S4 tests step attempt 1 (2026-10-20, rejected: silent narrowing)
- [tests] A test writer must diff every clause of the plan line against the Rust test; subsets, sampling and slack advances
  change the intent even when names and values match. What the harness cannot express goes to DEFERRED.md.
- [docs] [gate] Do not describe gate mechanisms that do not exist (P5 expected-fail).


## 2026-10-20 — merge gate blocked by a full disk (A-machine-1a-β review)
- [env] [process] Every agent worktree kept its own `target/` (5–11 GB each); ~40 of them filled /var/home (0.7 GB free). The gate then failed with linker ENOSPC and "database or disk is full" from podman, which looks like a code failure.
- [env] [process] Rule: after an item is merged or abandoned, the orchestrator deletes `target/` in its agent worktrees; reviewers check `df -h ~` before the gate.

## 2026-10-20 — A-machine-1a-β attempt 1 rejected (perf, commit-phase order)
- [jit-hot-path] A rare-path check (`rt.budget()` on the breakpoint / translate-error arms) inside the inlined `Jit::dispatch` changed register allocation in `drive`: +7 host instructions per dispatch (+4.6 %), although the check never runs on the hot path. Put rare-path checks in a separate `#[cold]` `#[inline(never)]` function; measure `drive` self-cost per dispatch with callgrind.
- [machine] The commit phase went slot by slot with lazily re-read `touched`/`changes()`, so a higher slot's reaction to a lower slot's commit landed in the same phase: results depended on builder registration order. A commit phase must take one snapshot of all pending changes, commit them all, then deliver.
- [gate] [docs] The old merge gate had no perf stage; reviewers ran the perf ratchet by hand. (Superseded: gate statement 5 compares every tree with the committed baseline.)
- [jit-hot-path] [bench] (1a-β attempt 2) `drive` register allocation is chaotic: equivalent placements of one rare-path check gave 115–132 instr/dispatch. Measure each variant (callgrind `--dump-instr=yes`); compare criterion runs by marginal cost per call from two profile times, not raw inclusive Ir (translation and call counts skew it). In a snapshot commit deliver the committed value, not the current one.
- [tests] [process] (S4 tests attempt 3) When a policy turns a class of tests plan-only, grep every removed test ID across the tests tree (DEFERRED.md, comments), not just the obvious section; count removed tests by diffing function names against plan tags, never quote a number.
- [process] Sibling sub-agents share the orchestrator's scratchpad: give every log an item-specific name (e.g. `scratchpad/<item>/gate.log`), and trust `target/gate-logs/timings.json` over a shared log file.
- [jit] [machine] (1a-γ) The JIT indexes `CoreModel::LAYOUT` by the front-end's RegIds; the core's layout numbered fields differently, so generated code wrote ITSTATE/flags into unrelated fields and only a run split between `IT` and its conditional instruction exposed it. A layout must be built from the front-end ids and contract-tested against them.
- [bench] Validate the whole benchmark result (CoreMark crcfinal), not only seed CRCs: a wrong result produced a benchmark number.
- [machine] Bisect run-slice boundaries (k slices vs one long run) to find slice-split bugs, then compare cycle by cycle.
- [jit] [tests] A layout contract between a front end's register ids and a core's state layout needs a test in a crate that sees both sides; JIT tests using the front end's own test cpu cannot catch a mismatch. Bugs visible only across run slices need a test that splits the run at every cycle.
- [periph] [tests] A latency in a model's own clock cycles needs a clock input the L3 tests drive; decide producer-side feedback clocks in the interface step. When protected tests cover only the write side of an access-size rule, plans must cover reads too or exclude them explicitly. A skeleton with generated code must pass the coverage rule at the interface step (or the generator must exercise everything it emits).
- [gate] A noise rule that suppresses a hit must log what it suppressed; allow-lists the gate reads must come from the base ref, not HEAD, so a branch cannot widen them for itself.
- [spec] A signed-off character-level interface can make RM bit-timing rules impossible to honor (RTO "equal gap", NE); check every RM timing rule against the interface's delivery points when adopting an external interface. "Effect at the next kernel cycle" applied to flag clears breaks polling firmware with a slow kernel clock: decide once, across peripherals, which effects are tied to the access itself.
- [process] A branch `spec/<x>` cannot exist next to a branch named `spec`; use another prefix (e.g. `reconcile/`).
- [gate] The coverage ratchet counts `||`/`if` branches fixed by `cfg!(debug_assertions)` as uncovered regions in the profile the tests run; use non-short-circuit `|` instead of two-armed branches.
- [env] `perf stat` is not permitted in `./x env`; use callgrind for host instruction counts. The worktree-isolation hook refuses compound shell commands with git; prefer the Edit tool over `sed -i` with line numbers (those edits silently failed).
- [jit] [tests] Behavior that depends on `cfg!(debug_assertions)` cannot be tested for the release branch by a debug-only test run: pass the profile in as a parameter. With Cranelift's verifier off, malformed IR panics instead of returning Err; tests relying on rejection must enable the verifier explicitly.
- [spec] When applying a decided convention, quote its literal text; a peripheral-specific reading is a deviation, and every test depending on it carries the tag.
- [process] [spec] Before putting an interface's types into an item's scope, check what they contain transitively (pin.md `Drive` includes specs/planned/interfaces/analog.md `Waveform`): "types only" can still be a large surface.
- [gate] clippy `excessive_nesting` on nested test loops: flatten combinations with `flat_map`.
- [spec] [periph] Interface-crate decode rules must be checked against the consuming peripheral spec's RM-cited exceptions (½ stop bit: no sampling at all), not only derived from line geometry.
- [gate] A killed run of the old merge gate left target/perf/base-src behind, and its next perf stage failed with FileExistsError. (Superseded: gate statement 5 measures only the tree under test, so it builds no base.)
- [jit] Cranelift x64 `return_call_indirect` panics at emission unless `preserve_frame_pointers` is set. The Thumb front end ends whole blocks inside IT blocks when the block cap cuts them: such a block leaves a non-default entry state, which `Translation::leaves_default` states (since A-jit-chain-cap-cuts); entry-state contracts read that flag instead of exempting cap-cut blocks.
- [jit] [tests] Box machines larger than a few KiB before moving them to small-stack threads; measure fuzz reach (random toy programs barely chain without branch-back padding).
- [jit] [tests] An ISA-specific rule tested only on the toy ISA leaves the real ISA unguarded: mutate the rule and check that a real-ISA test fails. Fuzz tests of an optimization need a reach assertion, or "on == off" passes trivially.
- [tests] `crates/sim-periph-stm32/tests/**` is protected per file: use a per-peripheral `tests/<periph>/DEFERRED.md`. Fixture time must only move forward (assert it). Recompute RXNE instants per format (N includes parity).
- [tests] [spec] When a fixture helper's time argument can mean the abort instant or the delivery time point, the plan line must say which (specs/planned/interfaces/uart.md rule 3 delivers `end` at the next bit middle). Interface specs must use real port kinds (`bool` is not a PortKind).
- [machine] Policy state borrowed on the window path must live next to `Shared`, not inside `sh.map` (`Shared::run` holds `&mut sh`). [gate] Write optional pairs as `let (Some(a), Some(b)) = .. else { return None }` so build-guaranteed cases don't become unreachable regions.
- [gate] [process] The old protected-files list `[orchestrator] paths = ["**"]` plus `--orchestrator-branch` disabled the add-only check for item commits rebased onto `spec` as well; the exemption must cover only commits on the orchestrator branch. Until fixed, reviewers diff protected paths by hand against `spec`. [docs] When a ruling changes a decided interface, update the decided section's code block, not only an appended note.
- [gate] [tests] Closures in tests that are never called (unused warning sinks) are uncovered regions and fail the 100 % rule for new files: share one closure per test and make sure it is reached.
- [gate] An exemption keyed on "commits reachable from ref X" must judge the non-exempt commits by what they change (per-commit name-status), not by a net diff against an unrelated base: reverts to base content and edits of X-added files slip through. Unknown refs in gate flags must fail up front with a clear message.
- [gate] [tests] llvm-cov takes the best single instantiation per function: in-crate unit tests do not add to L3 coverage of the same function; run `cargo llvm-cov clean --workspace` between runs; `cargo fmt -p` also reformats protected test files.
- [tests] [spec] Fixture "ready" instants depend on the format (idle frame F = 1 + N + stop bits); RDR includes the parity bit in the MSB when PCE = 1.
- [process] [docs] When the orchestrator commits decided wording into a doc section an implementer is editing at the same time, the item branch conflicts: hand the decided text to the implementer instead of committing it in parallel.
- [gate] Per-commit add-only checks must exempt files the branch itself added: the baseline for "modified" is the content at the item's start point, not each commit's parent. Validate a new gate rule against real past item histories (review/* branches), not only synthetic cases.
- [gate] A per-commit add-only rule needs a start-point baseline (merge-base with the orchestrator ref); judge real histories with both the then-current and today's protected globs. Run attack scripts from a detached HEAD.
- [jit] [isa] The dead-SetReg pass must keep writes up to the instruction boundary after a slow op (an exit request ends the block there); the bug appeared only once the JIT ran `optimize`. Cranelift's pinned register gives no Ir gain (moves, loses r15). Once the JIT folds constants, random programs no longer reach every lowering arm: test ops on run-time operands. Stop-tail copies of multi-access instructions must take the slow path for accesses inside the tail.
- [machine] [gate] Classify net delivery kinds in non-generic code (one trait method per kind); run handlers through a non-generic `run(&mut dyn FnMut) -> bool` so the "slot is out" refusal is one covered path; keep immutable topology (map, policies) separate from `&mut Shared` so nested accesses can hold both.
- [machine] [tests] When a refusal rule has several triggers (target window refuses vs. target slot already out), each trigger needs its own test, especially on the core path.
- [jit] [tests] IR-level differential tests are not enough for stop/dead-write rules: mutate the rule and confirm a firmware-level (Thumb) test fails. When a default changes what a counter counts (BlockStats), grep every test asserting on it.
- [machine] [tests] Adding instructions to the shared test interrupt handler shifts interrupt timing (broke the zero-allocation warm-up); give probe-specific handlers their own vector table. Parallel items adding firmware test programs collide on program ids — rebase and renumber before review.
- [gate] [bench] sccache makes "clean build" timings meaningless: set `RUSTC_WRAPPER=` and a fresh `CARGO_TARGET_DIR` when measuring build time.
- [process] A reviewer checked out its review branch in the main checkout instead of a temporary worktree; the orchestrator's `git merge --ff-only` then ran against that branch (failed safely). Fast-forward main with `git update-ref refs/heads/main NEW OLD` and remind reviewers to use their own worktree.
- [periph] A flag-gate bit that is not UE-protected (RTOEN) is cleanest as "arm only while the flag can be set; re-arm on every change of a gating bit at max(due, t_w + 1 kc)" — no events while gated, no `elapsed` state.
- [gate] "Same profile name" is not "same settings": `--release` reads each tree's own Cargo.toml — force identical settings with `CARGO_PROFILE_*` on both sides. The perf base cache goes stale because `git archive` sets mtimes to the commit time (older base commits look fresh to Cargo); a perf result after main moved can be invalid.
- [gate] Cargo fingerprints compare mtimes; `git archive | tar -x` stamps files with the commit time — unpack with `tar --touch` and copy overlays without keeping mtimes. [env] The scratchpad is not mounted in `./x env`: put helper scripts under `target/`.
- [jit-hot-path] Flagging the last page of a region slow puts every firmware's stack top on the slow path (S1 +167 %): region-end flags need a cold edge check. With store-only flags in a single page entry, fast loads must mask the entry. [process] Items dispatched from `spec` can lose their start commit when the orchestrator rebases `spec` onto main; implementers rebase onto the current `spec` before gating.
- [spec] The RM text dump is at ~/.cache/sim-dev/cache/rm0456.txt (PDF page = printed page); its register-map tables are garbled — use the SVD for layout and reset values.
- [jit] [tests] "A real-ISA test fails per safety rule" must be checked per rule, not per item (memfast: 2 of 4 rules had only IR-level coverage). A baked constant-address load stays sound only because WATCH changes flush the whole cache — per-page watch invalidation would need to cover crossing loads from the previous page.
- [env] `./x env` does not inherit the caller's environment: set variables inside (`./x env env VAR=x <cmd>`), or a measurement silently runs the default twice.
- [bench] The S2 checksum `acc += s; acc ^= s` is 0 for any constant status: output validation must be value-sensitive (check at board level with a probe firmware, and fix the workload checksum). [machine] Assert the exact `unconnected()` list with each stub justified, not "empty".
- [process] [gate] (A-jit-optlevel-none review, 2026-10-21) `spec` was not based on main; rebasing a spec-based item onto main rewrote 12 orchestrator commits, so the protected stage flagged them (no longer reachable from `spec`). The reviewer re-ran the gate with `--orchestrator-ref <rebased tip>` after a `git cherry` check and merged — content was fine, but a reviewer must not pick its own exemption. Keep `spec` rebased onto main after every main change; a red protected stage is BLOCKED.
- [gate] `shutil.rmtree(..., ignore_errors=True)` before `mkdir` hides a failed delete and surfaces later as FileExistsError; delete with a chmod retry and fail loudly. A plain leftover directory never explained the base-src error — if it recurs, check for a container still running after `./x` was killed.
- [jit] [tests] L1 vectors run only through the IR evaluator, not the JIT: before A-jit-flags no Thumb-level test failed when V or signed saturation was dropped in the lowering (CoreMark/S2/USART never observe V). A flag-lowering rule needs a firmware test reading flags with MRS on SRAM operands. [tooling] Mutation runs rewrite crates/sim-jit/tests/proptest-regressions/diff.txt — restore it after each mutation.
- [bench] A per-timer event-count tolerance that works for QEMU (±1) fails on Renode (0.4–0.6 % drift): derive bounds from the firmware's own check, not from one simulator. To validate a value-sensitive checksum on competitors, probe the actual register value with a tiny firmware first.
- [bench] [process] A validation threshold added "for later" (ours-only, not exercised) is still a tolerance rule that needs human approval; do not add one without it. Reviewers: write logs into the session scratchpad, not ~/.cache/sim-dev/logs.
- [machine] [gate] When a signature loses a capability (register handlers lost `bus`), look for paths that become dead or reachable only through a corner case (restored-input reactions in `settle_inputs` → `GuestMem for BusCx`) before the coverage gate. [tests] [tooling] trybuild regeneration: `./x env env TRYBUILD=overwrite cargo test ...`.
- [periph] [tests] An SVD with flat per-channel registers (GPDMA C0CR..C15CR, no `dim`) yields no register arrays for per-array hooks: check the SVD structure before relying on array hooks. Storage-only plan tests pass on a generated register block: plan a behavioral anchor. `MemBus` records only served accesses: observe failed accesses through flags.
- [tests] When a plan's exact register value is wrong, assert the value the spec rules give and report the plan defect; never fall back to a mask.
- [periph] [tests] Same-instant order of a model's own timers is not fixed by the framework: a lazy `advance(now)` must process everything due at or before `now` itself (loop), so timer order does not matter. Coverage: every branch of a model function must be covered inside ONE test binary (best instantiation); find gaps with `cargo llvm-cov nextest -p <crate> --json`.
- [periph] (A-u585-tim attempt 1, rejected) To make one register stand in for another (DMAR-style windows), reuse the existing MMIO read/write path; a hand-written hook dispatch table duplicates generated code and drifts. A window read of an unmapped offset must warn like a direct read.
- [periph] A register that aliases another (DMAR-style window) is served by calling `RegisterMapped::mmio_write`/`mmio_read` on `self` from the alias's after_write/after_read, value from a pure `mmio_peek` view — no dispatch table, no bus port needed.
- [gate] [process] (GPDMA impl) With `--base feature/<item> --orchestrator-branch`, protected files the test writer added on the feature branch count as "added by the item" and lose add-only protection (an implementer appended to gpdma.overrides.toml unflagged). The add-only start point must be the gate base. [periph] Flat SVD channel registers: use svd2regs `[[fold]]` entries. A `ClockTimer` cannot be queried: keep an own armed flag.
- [process] An implementation branch rebased onto a newer `spec` cannot fast-forward a feature branch cut from an older one: rebuild the feature line on main by cherry-picking (test-writer + implementation commits, no ops commits) and verify identical crates. [machine] [tests] A protected fixture building a struct literal blocks adding a field: protected tests should use `..Default`/const base values.
- [gate] [bench] The old merge gate's perf stage ran only JIT microbenchmarks and missed the MMIO path, so MMIO/machine items needed the S2-const callgrind A/B by hand (A-machdesc-2: implementer measured +0.98 %, reviewer −0.07 %). (Superseded by A-gate-tooling 8830b66: the workload `machine/s2_const_mmio`, now in gate statement 5.)
- [gate] [process] A revert commit does not clear a protected-path violation: the gate judges each commit, so changes to protected files must be kept out of the branch history entirely (rewrite the branch).
- [machine] [tests] FPB breakpoints are checked only at block entries (a mid-block breakpoint is never hit; one at the first block of a run is skipped): for deterministic halt points in split-run tests use BKPT + a debugger PC write. Per-cycle split runs retranslate everything (≈100 ms per split in debug): keep per-cycle parts short, parallelize. `MSR APSR_g` is the only Thumb path reading N/Z back through the MSR helper.
- [bench] [machine] The S3 timer workloads (100 kHz IRQ) saturate a 4 MHz core (ISR ≈ 36 of 40 cycles): the main loop's exit check runs late and the exact IRQ count overshoots. Check the cycle budget (period vs ISR + check) per platform clock before blaming wiring or adding tolerances.

- [tooling] [process] (2026-10-21, A-handler-requests) A wait loop `until ! pgrep -f "x/verify.sh"; do sleep 20; done`
  never ends: `pgrep -f` matches the loop's own command line, which contains the pattern. Two such loops spun for
  ~50 min. Wait on a marker file written by the script, or use a bracket pattern (`pgrep -f '[x]/verify.sh'`).
- [tests] [engine] (2026-10-25, A-flaky-hybrid-invalidated) Tests of the hybrid background compiler that assume a
  queued job stays uncompiled are racy: a fast worker finishes it during the next interpreted block. Gate the worker
  per job (`set_compile_fn` blocking on a channel) and release it explicitly where the test waits for a result;
  gating only "later" jobs still races. Heavy oversubscription hides this race (worker starved); reproduce with a
  few spinners so a fast worker runs beside a preempted main thread.
- [perf] [engine] (2026-10-25, A-code-expansion, specs/archive/reviews/2026-10-25-code-expansion.md at 922dd838 §2-§4) Measured and dropped
  (human): Cranelift `opt_level` speed (S1 cycles -0.4 % = noise, code +2.9 %, translation +36 %); `regalloc_algorithm =
  single_pass` (translation -21 %, generated code 2.5x the cycles); block cap 64/128 (S1 +9 %/+20 % from dearer
  translations, S4 -4 % at 64; blocks are short because of branches, not the cap); `unwind_info` false (no effect,
  cranelift-jit registers none); `preserve_frame_pointers` false (impossible: `CallConv::Tail` chaining needs it). Compile
  cost comes from the CLIF volume we emit (A-clif-size), not from these settings.
- [perf] [engine] (2026-10-26, A-jit-prefix-interp review) A third variant next to a `NonZeroU32` payload in a hot-path
  key enum (`Length::{Whole, Prefix(NonZeroU32), Step}`) loses the niche: 4 -> 8 bytes, the cache `Key` grows and the
  per-block lookup costs ~+2 host Ir (unchained dispatch +1.15 %, interpreted +0.88 %). Check `size_of` of hot keys when
  adding variants; encode extra cases inside the payload range instead.
- [tooling] (A-warm-target review, 2026-10-26) Copying a cargo target/ between checkouts while keeping timestamps (`cp -a`, reflink) is unsound for path/workspace crates: cargo decides freshness by mtime, so a worktree whose sources are older than the copied target reuses foreign artifacts ("Finished 0.00s", old code runs). Seed only mtime-independent artifacts (registry/git deps) or make sources newer. A seed swap by rmtree+rename is not atomic.
- [tooling] (A-profile-tool review, 2026-10-26) A tool that globs its output directory must clear the files it is about to produce; otherwise a reused `--tag` silently mixes runs (callgrind per-thread `<out>-NN` files from an earlier hybrid run won over a new jit run). Take tool arguments from the gate's constants, not literals.
- [tooling] (A-warm-target attempt 2, 2026-10-26) cargo 1.99 tracks registry crates with CheckDepInfo, not Precalculated; "registry = mtime-free" holds only after decoding dep-info. Build-script state can name the absolute target path (unicorn CMakeCache, cranelift-assembler-x64 generated-files.rs): seeding without them loses most of the gain. A seed check outside the lock races with the swap.
- [jit-hot-path] (A-chain-lowering, 2026-10-26) A per-enter store of the unlinked-stub address into the frame cost +2.27 % on dispatch/unchained_flash: keep such addresses in constant slots of the entry table, not per-enter. Cranelift 0.136 emits add rsp,N + mov rsp,rbp in every framed epilogue; no setting removes it.
- [tooling] (A-warm-target attempt 3, 2026-10-27) Creating `<wt>/target/...` (e.g. a log dir) before the first `./x` call silently disables seeding (cold run): measure only in worktrees without target/. `/usr/bin/time` around `./x` measures only the podman client; read the container cgroup's cpu.stat usage_usec for CPU time.
- [jit-hot-path] (A-mem-lowering, 2026-10-27) Two of the ~3 register copies per guest memory access come from Cranelift x64: `shr imm` is destructive (a 3-operand shrx needs BMI2 and a register amount: costs a load per access, not general) and `uextend` is elided only after iadd/isub/imul/band/bor/bxor/ishl/ushr/uload32, not after a register-file `load.i32`. Shifting the i32 address + ireduce saved 0.56 % code but cost +4.7 k Ir compile per iteration (S1 +0.2 %): dropped.
- [time] (A-tick-times, 2026-10-27) A cache keyed by an epoch compare cost ~60 Ir per call, as much as the 128-bit time_of it replaced; eager invalidation at the single place the line changes (Timing::set_line) is the cheap form. Every clock-line change must go through Timing::set_line.
- [jit-hot-path] (A-flag-lowering, 2026-10-27) S1's perf metric is ~75 % translation: a lowering change adding IR or cold-path code must beat its own translation cost. N and Z in one slot needs a 64-bit word (N=Z=1 is reachable via MSR/exception return/debugger); the zero-extending `mov r32,r32` per write cancels the saved store (generated code -0.87 %, S1 +0.02 %; evidence impl/a-flag-lowering-nz64 c68d3c5). Deferring in-block overwritten writes into cold-path pre-stores: generated code -0.85 % but code bytes +1.9 % and S1 +1.06 % (translation); only 5.4 % of flag writes qualify (evidence impl/a-flag-lowering-defer).
- [jit-hot-path] (A-adapter-int-only, 2026-10-27) Scanning every CLIF value per block for float/vector types cost +0.6 % S1/S4 (translation); an IR flag set before the first call costs +0.05 %. Storing process-wide adapter addresses on every `enter` cost +3.4 % unchained dispatch: set them once in Frame::default. A `cfg!` const branch in non-test code is an uncovered region (coverage ratchet): use a `#[cfg]` block.
- [gate] (A-core-boundary step 1, 2026-10-27) Coverage-ratchet false positive: rerunning coverage without recompiling users of `#[derive(Composite)]` reports crates/sim-machine-macro/src/lib.rs at 88.24 % ("new file"); touch crates/sim-machine/src/description.rs and tests/machine/description.rs first. [flaky] Under load ~20, sim-engine `hybrid::tests::installed_blocks_at_breakpoints_are_not_linked` once timed out ("no compile result within 10 s").
- [jit-hot-path] (A-ir-by-construction, 2026-10-27) Routing every Builder append through one generic `Rules::op` (for_each_use/def closures + matches) saved only 12 k Ir per block; a typed check per op kind saved 21.5 k: keep the generic dispatch for replay only. [gate] A stale /target/llvm-cov-target (warm seed or earlier run) can show phantom zero-count regions: `rm -rf target/llvm-cov-target` before the coverage stage (`cargo llvm-cov clean` refuses without CACHEDIR.TAG).

## A stale CPU-clock cache hangs the machine instead of failing (A-clock-machine-tests review, 2026-10-27)
Mutating `Timing::set_line` so it never invalidates the CPU clock cache made the hclk_switch tests hang for more
than 10 min rather than fail an assertion. A hang under mutation counts as killed, but it is slow to see: run
mutation checks under nextest (terminate-after) or `timeout`, not plain `cargo test`.

## Coverage traps and exact-sizing (A-translate-alloc, 2026-10-27)
- Stale executables in target/llvm-cov-target/debug/{deps,examples} (e.g. after a manual `cargo llvm-cov -p ..`)
  are merged into the next gate run; generic functions then show false uncovered regions. Do not run manual
  llvm-cov in a worktree you gate in; purge stale executables first. A missing CACHEDIR.TAG there keeps stale
  profraw (A-core-boundary). An unchanged tree skips proc-macro runs (sim-machine-macro drops): touch a source file.
- `assert!(matches!(..))` and `assert!(c, "{}", x)` leave uncovered panic-arm regions; use assert_eq on values.
- Exact-sizing optimized ops by a new Vec + move cost +3.6 % Ir; shrink_to_fit ~680 Ir/block: keep the slack.

## Coverage that only proptests reach flips between runs (2026-10-27)
plan.rs `Planner::note` (Const arm, resize-else) was reached only by entropy-seeded sim-engine proptests: 1 of 3
coverage runs missed it and the ratchet went red on an unrelated branch. Every region needs a deterministic unit
test (A-gate-cuts makes this structural: only unit tests count for coverage).

## Gate-profile Ir deltas of ~1 % from inlining shifts (A-mmio-fuse step 1a review, 2026-10-28)
S3-timer +1.2 % in the gate profile (no LTO) came from LLVM no longer inlining `update_lines` closures and
`collect` in timer code the change did not touch; the release profile showed -0.9 %. Diff per-function self Ir
base vs head and check `./x profile --prof release` before blaming the changed path.

## Cycle budget in a host register across chained blocks (A-frame-in-registers, 2026-10-29)
Passing only the budget as a third tail-call argument (sub + brif in the prologue, stored before every call and
return) cut the chain micro workloads by ~15 % Ir but made real firmware worse: s1_coremark +10.2 %, s4_startup
+10.1 % gate Ir, S3/S4 main-thread cycles +3-8 %, no S1/S2 cycle gain. Stores before every slow call and the
heavier entry/return outweigh the saved frame load. Patch and numbers: specs/archive/reviews/2026-10-28-frame-in-registers.md at 922dd838.

## Closed by the joint JIT design (human 2026-10-29, specs/architecture/execution.md "Decisions")
- Candidate 9 across chained blocks (guest registers/flags as tail-call arguments): the Tail convention has 6 integer
  argument registers, and one extra argument plus stores at exits and slow calls already cost +10 % gate Ir
  (A-frame-in-registers, specs/archive/reviews/2026-10-28-frame-in-registers.md at 922dd838).
- Lazy flags carried across chained blocks, and QEMU-style lazy flag operands: same reason; flags stay SSA only inside
  regions (joint design step 4).
- Register promotion inside regions (rev 1 step 4): at best -3 % of S1 generated code; the block-local version
  measured negative.

## Equivalence rigs with an infinite deadline (A-mmio-fuse step 4 review, 2026-10-30)
Rigs that run with `begin_run(Instant::MAX, ..)` cannot test a rule that compares against the run's deadline (a
mutated `wake < deadline` survived 229 tests). Every deadline-dependent rule needs a rig with a finite deadline.

## Orchestrator commits that mix ops/ and protected spec files (2026-10-30)
A spec correction committed together with its journal line cannot be cherry-picked onto an implementation branch
(ops/journal.jsonl conflicts, implementers may not edit ops/). Commit protected spec/test changes alone; journal in a
separate ops commit.

## A clock net-change rule applied to the machine lines only (A-clock-net-commit attempt 1 review, 2026-10-31)
A `ClockLine` rule has two users: the machine's clock lines (System) and each instance's own-clock lines for its
`#[output]` clocks (`Instance::commit` → `set_own_clocks`, TimerQueue). Moving only the machine line to "net change at
the quiet point" left the producer's own line taking every commit phase, so an A→B→A bounce kept the consumers' epoch
but restarted the producer's own clock timers: two cycle grids for one clock. Change both users together and test a
bouncing source that has a clock timer on its own output clock against a receiver's grid.

## Moving an effect from "at commit" to "at the quiet point" (A-clock-net-commit attempt 2 review, 2026-10-31)
Deferring a committed clock change to the instant's quiet point opens a window where it is committed (the signal is
marked delivered) but not yet applied. The round-limit exit of `settle` cleared `pending_clocks`, so the machine line
kept the old clock while the producer's own line took the new one at the next quiet point: the split this item
prevents. Every early exit from the instant loop must keep or apply what is pending; test commit → oscillation → next
instant.

## A-tailless-stop attempt 1 (2026-10-28): spills in cold blocks are not free
T2 (stop at a non-inert site spills the carried values and resumes in the interpreter) gained S1 -4.6 %, S4 -3.4 %
against the -5 % go criterion; the step-0 ablation that set the criterion had no spill stores. In Cranelift a value used
in a cold block costs compile time (about 23 k Ir per spilled value, mostly regalloc; S1: 564 sites, 3.0 values each,
40 M Ir = 8 % of the run). Measure spill stores in any T2-style ablation. A second `decode` call site took it out of
the dispatch loop (+25 Ir per dispatch). Detail: specs/archive/reviews/2026-10-28-tailless-stop-implementer.md at 922dd838.

## A-profiling-mode 1b attempt 1 (2026-10-28): rejected spec-mismatch
build-id passed as "" ("sim-loader has none", but sim-loader already uses `object`, which reads the ELF build-id note)
and the firmware mapping taken from the function symbols instead of the loaded segments (profiling.md §2 E, §7). Check
"X has none" excuses against the crate's existing deps. A golden that copies a design example's input must match the
example's output numbers (truncated 47.7 vs the design's rounded 47.8).

## A-machdesc-5 attempt 1 (2026-10-29): blocked, deviation recorded instead of escalated
The branch made per-range `AddressSpace::access_policy` and `Part::bus_clock` public description API, which the signed-off
machine-description.md rev 2 supersedes (`.via(&bridge)` per placement, no `.bus_clock`), and wrote the deviation into
the signed-off doc as "as built". The orchestrator's brief had asked for exactly that note. A deviation from a
signed-off design is an escalation, never an "as built" line; briefs must say so. Also: public constructors that
take `impl Component` instead of `impl Assembly` but document "Panics: Never".

## Lessons 2026-10-30
- A-adapter-direct-call (NO-GO): calling the slow-path trampolines in the host default convention from tail-convention
  blocks costs 5 callee-saved saves per block plus hot-path spills (s5_matmult_int +20 %), even when the slow path is never
  taken; a clobbering call in a cold block still taxes the hot path. Cranelift 0.136 has no preserve_most. Rows without
  slow calls (s1_coremark, s5_*) are the sensitive check.
- A-machine-1b S2: gdbstub's Target must own the system between events (state machine typed by T); it cannot hold a
  per-event `&mut dyn DebugAccess`. gdbstub depends on `managed` (0BSD only).
- fpb-mid-block: a count kept outside the core and compared with a core count must survive every core reinit (Warm and
  Cold); the same holds for generation counters.
- A-perf-steady-rows: after an API refactor merges, a textually clean rebase can still break new code; compile before
  review.
- Coverage: the gate counts generic functions per instantiation (call generics in unit tests through one helper) and
  every `?` error path and const-only helper (fake targets that fail access N in turn).
- A-tailless-stop attempt 2: a per-site scan with BTreeMaps at Resume sites cost 25.7 M Ir in S4; track incrementally.
  An explicit resume test before decode costs +4..+6 Ir per dispatch; measure the dispatch rows as well as S1/S4.

## A-tailless-stop attempt 2 and e1 check (2026-10-28): the dispatch rows move with `Step`'s layout
- fc4e663 (Resume in decode's non-reason branch) cost the dispatch rows +2.4 % (unchained) / +2.2 % (interpreted):
  `Step<u32>` was niche-encoded in `Exit`'s tag, so `drive` decoded the niche after a stack round trip and stored
  `Step` as WORD+DWORD but reloaded it as one QWORD (a likely store-forwarding stall, inferred from the asm).
- e1 (`Step::Resume`, resumed in `drive` before the match) won -3.6/-2.2 % on the dispatch rows, but only because the
  extra variant removed that niche in the bench's `Step<u32>`. On the machine's `Step<Fault>` (still niche-encoded) it
  cost S1 :main +1.3 % (larger payload copied through the stack), and its `Resume` arm after the resume is never taken
  (uncovered region). Taken instead: fc4e663 + `#[repr(u8)]` on `Step` (explicit tag, one jump table; dispatch
  -3.55/-2.62 %). Detail: specs/archive/reviews/2026-10-28-tailless-e1-check.md at 922dd838.
- Codegen perturbations that compile to identical code (swapping match arms, an unused helper) test nothing; check the
  asm diff first. A "register allocation luck" theory needs a perturbation that changes allocation but not layout.
- S4.compile stayed at -4.83 % in every dispatch variant (rule <= -5 %, accepted by the human 2026-10-28): the
  dispatch structure does not move the translation cost. What moved it was not spilling the stopping slow op's own
  result (its slow path leaves it in the frame): S4.compile -6.25 %, S1 compile-first -7.73 % (finalize step).
- A fixed spill area of `MAX_VALUES` u64 slots (512 KiB), zeroed per `Runtime::new`, cost 0.5 M Ir per runtime
  (callgrind counts `rep stosb` per byte): s4_startup:main +3.6 %, which the compile-first rows do not show.
  Size such buffers to what installed code needs.
- A test that compares the code size of two translations of one block breaks on the block identity: x64
  materializes the identity 0 with `xor`, so the block at identity 0 is a few bytes shorter, which the padding
  hides until the code shrinks. Compare translations at identities 1 and 2.
- A gate reuse key must hold every input a stage reads, including what it reads from the base ref (A-gate-reuse
  attempt 1: tests-coverage was keyed without the base, but its props/compile filters come from the base's
  `.config/nextest.toml`, so the same tree under another base reused a result computed with the wrong filter). Refs
  that move without the tree changing (the orchestrator ref) must stay out of the key.
- Never remove an implementer's worktree while its branch is in review or queued for `./x merge`: the merge queue
  looks the branch up in its checkout and crashed when it vanished (A-gate-reuse, 2026-10-29). Remove it only after
  the item merged or the reviewer has its own checkout.
- The coverage ratchet counts the best single instantiation of a generic function: an error arm that only some
  instantiations reach drops the region below 100 % when another instantiation becomes the best one. Put such an
  arm in a non-generic helper with its own unit test (A-no-debug-checks part 1, `word::only_resume`). `./x
  cov-uncovered` took the max over all instantiations and hid it (fix queued in A-gate-stage-select step 2).
- A path-based stage skip list needs a grep of every module the tests import for repo-file reads, not only the test
  files (A-gate-stage-select step 1: test_failed.py reads FAILED_APPROACHES.md through failed.py, so a change to it
  alone would have skipped gate-unittests).
- A callgrind delta in an untouched function is not yet "layout": compare per-function self Ir of base and head before
  naming a cause. In M2b-3b part 2b the whole S3 delta was an inlining loss of `WarningLog::extend`.
- One config file can hold parts the gate reads from different refs: `.config/nextest.toml`'s props/unit filter comes
  from the base, its `slow-timeout` from HEAD. Changing both in one merge fails that merge's own gate (moved tests
  still count as unit tests under the new limit). Land the filter first, the limit in a later merge, and test with
  base = main, not base = your own branch (A-gate-stage-select step 2, 2026-10-29).
- Growing `Op` or `Step` (e.g. `SmallVec<[Val;4]>` helper args, one `Box<[Step]>` with pc inline: 16 B vs 12 B)
  shows up in the memory ratchet on `code_bytes` through interpreter programs even when generated code is identical
  (A-translate-alloc-2 attempt 1: s4_startup +4.78 %, s3_timdma +3.24 %).
- Agenda keys as a bare `(Instant, u64)` with an UNSCHEDULED sentinel (16 B instead of the Option's 24 B) regress Ir
  on every row (+0.6 % s2, +1.7 % s3_timer, +4.4 % s3_timdma): the Option's compare and filter_map code is cheaper
  (A-layout-review phase C #9, 2026-10-29). Do not retry.
- Merging parallel arrays of different widths into one struct pads it (`pc: u32` + `rest: u64` -> 16 B instead of
  12 B per instruction); the memory ratchet counts it in `code_bytes` (A-translate-alloc-2 attempt 1). Check
  `size_of` before merging such arrays.
- cargo's `-C metadata` hash includes the dependencies' metadata: a change to a crate's Cargo.toml (features, deps,
  version) renames the instrumented artifacts of every reverse dependent, and llvm-cov counts the old copies too
  (false coverage drop). Clean the changed crates and their transitive reverse dependents (A-gate-stage-select 2e).

## A-core-scs-followups 1 attempt 1 (2026-10-30): S_RETIRE_ST position too coarse
- A retired-instruction position made of (run total, "inside the run") cannot tell two DHCSR reads in the same
  run apart: the second read sees no change, and a run boundary between the reads changes the answer (slicing
  dependence). The position must change at every instant an instruction can retire inside a run, e.g. run total
  plus the cycles elapsed up to the access instant (`cx.at()`), and must not depend on where runs are split.
- A flag set in the deferred `on_event` is slicing-dependent at a snapshot; count eagerly at run end instead.
- Close the run record on the error path too (`run_ended` skipped on an error left `run_start` set).

## A-gate-small-debt 2 (2026-10-30): a net-diff filter on the protected history
- The orchestrator's brief asked sweeps to judge protected files by the net diff; that breaks "a revert does not
  clear a failure" (the old gate rules) and weakens a protection without a human decision. Human 2026-10-30
  sweeps-strict: keep strict. A branch that touched a protected file squashes or drops that commit.
- Gate briefs that relax a check need a human decision first (high-risk class), even for a nuisance.

## A-lazy-timers L1 rebase round 4 (2026-10-30): a second caller changes inlining
- An erased trait method instantiates its generic path for every model; S1's `restore_state` gave
  `Signals::collect` a second caller and LLVM inlined the GPDMA output walk into it (s3_timdma +2.37 %). A separate
  one-pass restore visitor restored the old code shape exactly. When a perf row moves after adding a caller, look at
  inlining of the shared function first.

## A-core-scs-followups 2 attempt 1 (2026-10-30): an exit kind is not an architectural fact
- The executor treated every `IndirectBranch` exit as "instruction not completed" (exception return pending). The
  engine raises it for every 0xFFxxxxxx target in any mode; only in Handler mode does the core pend an exception
  return. A Thread-mode branch to 0xFFxxxxxx completes and retires. The engine's exit target is a candidate; the
  core decides. Ask the core what happened, not the exit kind.
- A missing test with "the toy ISA cannot express it" is not an exit: test it at the Thumb or machine level.

## A-machine-small-debt (2026-10-30): an implementer commit carried ops/ edits
- The implementer's single commit also changed ops/journal.jsonl and ops/state.json from a stale state, reverting
  two orchestrator commits. ops/ is orchestrator-only: before committing, check `git diff origin/main --stat -- ops`
  is empty; never `git add -A` over files the item does not own.
- A shortcut flag that can be set by hand (`RegDesc.plain`) next to the data it summarizes (the write modes) must
  be derived from that data, or guarded by a test over every table; a guard over one model is not enough.

## A-machine-1b S6b attempt 1 (2026-10-30): a lazy Step converted at read time with the current clock
- `pin_drive` stored the write instant and computed the lag end (`ticks_at(changed_at)+1`) at read time with the
  clock as it is then. With the port clock off after the write the frozen count never reaches the lag cycle (old
  drive for the whole off time); after a frequency change `ticks_at` saturates to the new epoch's start and the old
  drive comes back for one cycle. Keep the write cheap but capture what the read needs at the write: the clock's
  time base (epoch) of that instant, and convert with it at read time.

## A-machine-2 S2 part 2 (2026-10-30): a lazy freshness flag that misses paths
- Derived exception priorities were left out of the snapshot and recomputed behind a `fresh` flag on "every
  access"; debugger DCRSR writes (set_masks), the priority accessors and JIT helpers (cps, msr_mask) before the first
  event skipped it. A lazy recompute needs a guard on every path; prefer recomputing at decode time, which leaves
  nothing stale and costs nothing on the run path.

## A-core-scs-followups step 3 (2026-10-30): L1 exclusive vectors with a varied monitor size or address
- A random monitor size (word LDREX, then STREXB/STREXH) made QEMU and Unicorn fail the STREX (status 1), because
  both track the exact address and size; the M33 reservation granule is the whole address space and passes. Such a
  vector encodes the oracles' behavior, not the core's. L1 vectors keep the store's own address and size; the
  granule behavior waits for a hardware capture.

## A-region-flags (2026-11-02): condition flags as SSA values inside loop regions
- Keeping N, Z, C, V in SSA across region members removed only the flag stores: every slow-path cold exit (each
  load/store) and every budget exit still writes the dirty flags back, so their computation stays live and is
  carried around the loop as block parameters. Result: S1 +0.17 %, matmult +2.41 % (expected -4..-6 %). The ceiling
  (no write-back at all, not correct) was S1 -7.8 %, matmult -15.1 %. Measure that ceiling before estimating a
  dead-flag gain; a real gain needs flags computed lazily at the exits that read them (branch
  archive/impl/a-region-flags, report in ops/journal.jsonl 2026-11-02).

- **A-ws-accept-checks attempt 1 (rejected 2026-11-03):** the spec turned a signed paragraph into tool conditions
  but left out two of its clauses ("the review names what remains", "a rebase of a side branch"), so the tool
  accepted an escalation that still had open FIXUPs and a "rebase" that was plain new commits; "a decision journaled
  after it" matched an unrelated decision. Lesson: when a rule is signed as text, the spec lists every clause as a
  condition, and the real-data test checks the real records against every clause, not only against the tool's
  conditions (review: scratchpad report A-ws-accept-checks-1-review.md).

## A-lockstep-clock (2026-11-02): a dispatch-counted lockstep clock
- A change that removes dispatches (A-jit-chain-cap-cuts: S1 dispatches -90 %) slowed the dispatch-counted lockstep
  worker in guest time: the perf stage showed S1 +5.5 % while free-running S1 was -4.9 %. The clock is guest cycles
  now, but a lockstep figure still depends on install timing: check s1 with --lockstep 64 and --regions off before
  blaming the code.

## A-reactive-state phase 1 (2026-11-09): per-cell tracking of every model on the access path
- [periph] [machine] [bench] Cells with ids for every model field and every register field, read sets as lists,
  reader lists per cell, and a session with a write log and a drain around every model operation made the pattern rows
  3-35x slower than the baseline (P1 12.2 M -> 432 M Ir/iter, s2_const 29.7 M -> 872 M); the tracking was 62-93 % of
  each run. Kept for reference on branch `study/reactive-state-phase1` (e9c0fb33); the measurements are in the
  session report phase1-measures.md and phase1-measures-2.md.
- [periph] [machine] [bench] Three spikes on `study/reactive-state-mask-spike-3` (af9ef4a4): bit masks instead of read
  sets and reader lists, then sessions off the access path (the cell id carries its slot) and register cells per word.
  The rows came down to +90 to +200 % over the baseline and stopped there: the cost left is the structure of the access
  path (three operations per access, each taking its slot's dirty row), register reads that read the time (red on
  every read, recomputed in a frame), and model-side work the cells brought in. Lesson: measure a tracking mechanism
  on the pattern rows before planning it; the data structure was not the limit, the structure of the access path
  was (spikes 4 and 5 changed it and became phase 1's mechanism, `DP1-tracking-layout`).
- [periph] [bench] The watch filter at the take (phase 1 part 2, commits 2df64e08..d04a7360): a write with no watch
  test, every write listing its word, and the take filtering the listed words through the owner's watch. Every
  operation that wrote any cell then ran a take (P4: 34 k takes per iteration at about 120 Ir, 4.1 M Ir), where spike
  5 skipped it with one load because an unwatched write left the row clean. Against spike 5: P2 +10 %, P3 +11 %, P4
  +26 %, s2_const +13 %, s3_dma +8 %, s3_timer +14 %, in each cell encoding (24, 16, 12 bytes: within 1.5 % of each
  other). A mark per operation and a non-generic take gained 1 to 5 %. A thread-local mirror of the watch tested at
  the write (ac8ef1c8) brought the rows to +2 to +8 % (P4 +2.3 %).
- [periph] [bench] Inlining the recorder's take body (`take_in`, phase 1 part 2): LLVM inlined it into the
  `LocalKey::with` closure, not into the caller, and s2_const got 165 k Ir/iter slower; a take loop over
  `list.get(start..n)` cost 4 Ir more per take than `take(n).skip(mark)`. One thread-local access for install and
  enter gains nothing: the generated code already computes the thread-local address once per operation.
- [periph] A drain that ANDs every memo's mask at each closed session is worse than reader lists on wide models with
  many memos (s3_timer 8.9 M against 6.5 M Ir/iter).
- [periph] Deferring memo marking to the collect behind a lazily checked pending mask saves little (the collect runs
  once per access) and adds an AND to every check of a memo (s3_timdma +20 %).
- [tests] llvm-cov's per-file region figure counts the best single instantiation of a generic function, not the union:
  a branch in a function generic over a closure needs one instantiation that takes every arm.
- [machine] The core's accesses run before the hardware actions of their instant (phase 1 part 3). Changing only the
  run's budget and the run loop's step 4 (events strictly before the CPU position) breaks split runs. A run up to
  `end` must also execute at `end` when an event is due then, so that the events up to `end` still run (a0ecfee67).

## A-reactive-state time spike (2026-11-10): a clock mux over unanchored helper forms
- [periph] [time] A `match` mux whose arms are helper methods that build a clock form from scratch (`hsi16()`,
  `pll1_r()` without `#[continuous]`), with only the mux result anchored. On a switch HSI16 to PLL and back, the
  helper's form is rebuilt at the switch-back instant and its grid restarts from the mux's continuation, so the next
  HSI16 edge lands at 262 500 ps instead of the oscillator's own edge at 250 000 ps; the hardware oscillator kept
  running while it was not selected. Spike on `study/reactive-state-time-spike` (crate `time-spike`, `spike-time.md`).
  Fix: a mux selects only anchored clocks (a `#[continuous]` method or a clock input), so each oscillator keeps its
  own edges while another is selected (`DP2-spike-answers`).

## A-reactive-state phase 2 part 5 (2026-11-11): a route walk reading a model cell without its table
- [machine] [tracking] A route walk behind a bus-clock gate read the delivered `Input<Clock>` cell of the slot without
  wrapping the read in `track::record_for(Table::Slot(row))`. The recorder then filed it as a machine cell, so a gate-off
  write to RCC never flipped the route entries behind it. Fix: every model-cell read inside a route walk names its
  slot's table with `track::record_for` (commit ef0a05a9).

## A-reactive-state phase 2 (2026-11-11): trybuild compile tests in parallel nextest processes
- [harness] trybuild 1.0.122 builds all compile tests of a crate in one project (`target/tests/trybuild/<crate>/`) and
  guards it across processes only by a lock file it treats as stale after 1.5 s; nextest runs each test in its own
  process. A load stall of the holder let a waiting test take the project over and rewrite it, so a case that must fail
  compiled another test's file ("expected to fail, but succeeded"; 4 of 6 runs with a 2.5 s SIGSTOP staller). Fix: a
  nextest test group with max-threads 1 for `binary(compile)` (0 of 10 runs failed).

## A-reactive-state phase 2 part 7c (2026-11-11): an instant's open that decides entries only at its own instant loses entries due before the slot's first later operation (the core's run overrun)
- [periph] [machine] The open of an instant compared a trigger's timeline only between `at - 1 ps` and `at`, so it lost
  the entries due before the slot's first later operation: a JIT run of the core overran its deadline, its `run_ended`
  hook opened the instant past the due SysTick entry, the entry's change at its due instant `d < at` was re-keyed past
  `at`, and its action (a SysTick pend) never ran. A run hook that booked only its own writes also left the owner's key
  at the old head, so the machine fired the slot with nothing due and the instant looped to Oscillation. Fix: the open
  follows the trigger's reported changes from its due instant up to `at` and decides the first real change at its own
  instant, and a run hook also books when the queue's head moved (commit b8191537).

## A-reactive-state phase 2 speed work (2026-11-11): measured and reverted
- [periph] [perf] A green answer that resets a memo's red streak only from its second green answer in one epoch: s2
  unchanged, p1 +1.6 %; s2's status-register memo records do not come from consecutive epochs.
- [periph] [perf] Building the served set on every pure read, and an out-of-line `bits_in` in the red-range check: p2
  +15 %, p4 +8 %. The served set is built only where model code is evaluated.
- [periph] [perf] `#[inline]` on the generated `#[continuous]` accessors, settling memos before the run-hook tests, and
  skipping a latch source's next set when a kept set comes first: no gain, or a gain on one row paid by the others.
- [periph] [perf] A run hook as a quiet operation with no open: the open moves to the core's next operation (s3_timer
  +4 k Ir/iter). A fast path in `mark_word` for a write that covers every read bit: +14 k. `#[inline]` on
  `Anchor::edge_after`: p4 +0.3 to +0.5 M.
- [tooling] An agent's wait loop on `pgrep -f <pattern>` matches its own command line and never ends; eight such loops
  ran for hours after their agents had reported. Wait by PID (agent files).

## A-reactive-state phase 1b re-spike on the phase-2 tree (2026-11-11): register views
- [periph] [engine] Views of green read-hook memos on the route's keyed entry: every cell change relearned the route
  (s2 28 -> 1 027 learns, +60 %); views get their own entry. A view for every green memo: the per-cell registration
  costs more than a read polled a few times between changes saves (p3); a view only after 16 green answers. Scanning
  all 256 entries for expired views: 1.5 M Ir/iter on p3. Study branch `study/reactive-state-1b-spike-p2`,
  `spike-1b-p2.md` in the session scratchpad.

## A-reactive-state phase 1b spikes (2026-11-11): register image
- [machine] [jit-hot-path] A per-block slot table into a span-ordered image (word `i` at `slots[i]`, a load per
  access): P4 +20.2 %, S2 +12.9 %, P2 +9.7 %. Every slot is a constant of the block type instead (spike 1, a25b80b5).
- [machine] Trying a view after every routed read: P1 +49.5 %. A doubling wait per image entry instead (spike 1).
- [jit-hot-path] Testing the image again in the slow path after generated code tested the kind byte: P4
  `image_store` 1.2 to 1.4 M Ir/iter. `IMAGE_DECIDED` in the slow call's info word instead (spike 1).
- [machine] Kinds per image instead of per mapping: an alias behind a refusing front would be served directly (spike
  1, a design hole, not measured). Kind bytes per mapping instead.
- [periph] A fixed 20 KiB image per block, built per element, on a board built per iteration: S4 +22.9 % (re-spike).
  `P` pages per block from a `const` zero page instead.
- [machine] [periph] Store kinds rechecked by an epoch after every collect, pure read, and walk, over every slot
  (re-spike): a loop over models per operation. A store kind cleared when the watch gains its word instead,
  at the close of the instance's operation (the register image's store kinds).
- [jit-hot-path] Page groups as a `Vec<Vec<usize>>` indexed from the page entry: every slow-path image test paid an
  indirection and a loop, P1 +19 %. The entry names the first image and a chain the others (counter spike,
  3073d68e).
- [jit-hot-path] Walking a shared page's chain out of line (`#[cold]`): P1 5.06 M against 4.98 M Ir/iter (counter
  spike).
- [jit-hot-path] The formula inside `image_load`: LLVM outlined the whole image test from the trampoline, P1 +15 %.
  The formula has its own out-of-line function (counter spike, 842498fa).

## A-reactive-state phase 1b parts (2026-11-12): speed, measured and reverted
- [machine] [perf] `#[inline(never)]` on `Grants::pending`: s3_dma worse, because `meet` stays out of line.
- [machine] [perf] An out-of-line `register_walk` or page registration, a deferred hand-over flag, and `Flips` built
  once per walk: each made s3_dma slower.
- [machine] [perf] Copying the route out of the route cache before the `dyn` call: P4 +0.04 M Ir/iter; computing
  `core` after the call: P4 +0.14 M.
- [jit-hot-path] [perf] `try_view` out of line: about 43 Ir per routed read; an inlined view test instead grew the
  trampoline, P2 about +0.9 M Ir/iter.
- [jit-hot-path] [perf] Returning the formula case to the caller, or matching an enum in `image_load`: about 12 Ir
  per serve.
- [jit-hot-path] [perf] A closure capturing the cycle in the trampoline (a seam for the formula's cycle): P1 +3.6 %.
- [tests] An allocation test on a tight loop needs about 5 ms of warm-up before its measured steady state.

## A-reactive-state phase 3 spike and plan (2026-11-13): measured and dropped
- [machine] [bench] Batching the instants due before the CPU position into one run-loop exit (spike 3, 1d5271d4f,
  reverted): +0.4 to +1.1 %. The cost is the instants' own work, and the plan takes them without generated code.
- [periph] [bench] Field cells as 32 bit cells per register word (spike 3, 640073a83): the same memo recordings as
  word cells on P1 to P4 and S3, and +1 to +2.6 % (multi-bit masks, 32 times the rows visited whole at a
  reinitialization). The hot recordings come from read hooks that read the whole word.
- [machine] A slot-level cycle check over event nets rejects the legal UART loopback (`usart_traffic`).
- [periph] [bench] Dropping a lane-celled block bit by bit: +170 k Ir on `s4_startup`. Record one replacement per
  word instead.
- [machine] [bench] Polled interrupt lines read by a scan of every configured line at each `on_event` (spike 3,
  db1c6f514): about 8 k Ir per call, +41 % on `s3_timer`. Note the changed lines at the store and read only those.
- [periph] [spec] Sampling an input in the framework that the model's spec already synchronizes (GPDMA-072's
  `next(t)`, 8471f3e1d): the line arrives one cycle late and 12 protected GPDMA tests fail. Such inputs are polled.
- [machine] [bench] The NVIC lines as framework-sampled inputs on the processor clock (90aacb589): +23 % on the
  interrupt rows, the single pass's cost again. Polled lines recover it (`DP3-irq-polled`).
- [periph] [bench] Waking a noted input's model for every change in an entry of its own (spike 3 follow-up 6, step
  1's first form): +32.7 % on `s3_timdma`. Drain the noted reactions in the due entry's fire, and skip the wake
  when an entry of the model comes no later.
- [periph] [bench] Sampling the requester's acknowledge in the framework (follow-up 6, step 2, 80cb94698): +22 % to
  +40 % on `s3_timdma`, and the protected TIM-061-dma-ack-lower fails, because the request falls in the
  acknowledge's instant. Acknowledges are polled and noted (`DV3-ack-noted`).

## A-reactive-state phase 3 parts (2026-11-13 to 2026-11-16): dead ends
- [periph] [bench] Field cells (part 3.3): per-register lanes of 32 cells spread a read set over 16 times more dirty
  words, and a dense layout per block alone didn't win the cost back. The part kept a dense layout with a 16-byte
  word cell at about +4 % on `p4_gpio_bitbang` (`DP3-field-cells-speed`).
- [machine] [bench] The `dyn` host family for part build (study branch `study/rs-3-dynhost`): +1.67 % on p2, and
  after one narrowing still +0.53 % on p3 and +0.57 % to +0.71 % on the s3 rows. Parts build through a typed
  registration instead (`DP3-part-build`).
- [periph] A trigger memo that reads no cells is evaluated at every commit. If the commit reports a move each time,
  the owner's settle loop re-commits exponentially (part 3.6).
- [periph] [bench] A register write whose field methods see the register from before the write (H6): restoring the
  old fields after each field method cost +12.6 % with two methods and +28.6 % with four (FA2, F9). The built form
  defers through the tracking hook: the register's own `RegMut` drops merge into one pending word, stored once at
  the end of `write_at`.
- [periph] A `#[path]` attribute on a child of an inline module in a non-mod-rs file resolves under
  `src/<file>/<inline>/`, not next to the file (part 3.10a).
- [tests] A whole-bus tap as the `Harness` access log makes every deferred writer exact, so the batched path is
  never tested. The log is a routed test `Memory` that records each access (`h.accesses(range)`).
- [tests] A hand-written `ModelDef` in product code leaves no-op regions no test reaches (gate statement 4). The
  trait's time and reaction members have default no-op bodies in sim-periph, covered by its unit tests.
- [tests] llvm-cov's best single instantiation (see the phase 1 entry) also hides a branch on a type parameter, such
  as an `Option` that is constant per type (parts 3.2, 3.6, 3.9a). Move the logic into non-generic helpers, or use
  a visitor with one method per arm.
- [periph] [gate] Stripping request types from unmodeled registers doesn't cut the build cost of the Default Stubs:
  62 generated `#[model]` modules take sim-periph-stm32's clean debug build from 7 s to about 28 s, and the cost is
  per module (STUB, W17; the human accepted it).
- [periph] [tests] End work through a `#[model]` stream wired to its own unwatched `Sampled<Stream>` input adds a
  sampling 1 ps later, so the work leaves its instant. A model warning is end work with no later instant (T1a).
- [tests] Per-slice `Machine::snapshot` comparisons cost about 10 ms per snapshot in a debug build, too slow for a
  unit-class test. Differential snapshot tests run in the props class (B2a, `lazy_tests`).
- [bench] A wall-clock A/B on a host where other agents run callgrind gives no usable comparison (FGPIO). Compare
  callgrind instruction counts (`./x profile`), and keep wall-clock A/Bs for a quiet host.
- [machine] [bench] Lone pins as consumers of their drive (sub-plan D round 5): every GPIO drive output is consumed
  and each consumed timeline step gets its own instant, about 14 k Ir per write, `p4_gpio_bitbang` 497 M against
  32 M Ir/iter. A lazy lone pin resolves at a read, a tap, the start, and a reset (`DP3-lazy-lone-pin`). Its exact
  last level needs a public `Timeline` "previous" step or an evaluation at every drive change (about 130 M Ir/iter
  on p4), so a floating lone pin reads the level of its last resolution (FLAZY).

## hardware-capture-fw (2026-11-13 to 2026-11-16)
- [tests] [gate] (hardware-capture-fw, 2026-11-13) nextest filters such as `binary(props)` or `binary(/^props$/)`
  fail with "no binary names matched" in a workspace that has no such binary yet: add a profile only together with its
  test binary (hardware/fw/.config/nextest.toml).
- [tests] [env] (hardware-capture-fw, 2026-11-13) Liveness flakes in tools/hw/test_hw.py were not unreaped zombies:
  the container's `--init` reaps orphans. The cause was a 5 s poll deadline under load (tests run at nice 19 and idle
  I/O). Wait for the process instead (child subreaper plus blocking `waitpid`, or a status file the parent writes) and
  assert how it ended; never a longer deadline.
- [env] [gate] (hardware-capture-fw, 2026-11-14) A second cortex-m-rt binary in hardware/fw without a device PAC does not
  link when the gate builds it in one cargo call with `fw`: feature unification turns on cortex-m-rt's `device`
  feature (from embassy-rp) for both, which needs `device.x` and `__INTERRUPTS`. Give the image its chip's PAC with
  `rt` (fw-target-test: `stm32u5` with `stm32u575`).
- [tests] (hardware-capture-fw, 2026-11-14) `probe-rs debug --connect-under-reset` cannot show the halt at the reset
  vector: its debug server halts the core to set its vector catches and resumes it, and it continues a core halted
  other than at a breakpoint, so the session starts with "Core is running". Read the PC through the core's debug
  registers (DCRSR and DCRDR) from the session that attaches under reset instead; the hardware test's step 8 does it
  with probe-rs's `read_core_reg` (hardware/fw/host/fw-host/src/hardware_test/swd.rs `under_reset`).
- [tests] (hardware-capture-fw, 2026-11-14) In the CMSIS-DAP firmware `fw-dap`, which the bridge later replaced,
  an LED error that a `DAP_Connect` ended never showed after a failed OpenOCD 0.12 `init`: OpenOCD sent a
  `DAP_Connect` before each of its line-reset retries (about 400 in one failed `init` against an unpowered target,
  read from the firmware's state), so the last request before its exit was a connect. An LED code for an error that
  the host's next request ends shows nothing; the LED shows no SWD error, and the host reads it over USB
  (hardware/fw/README.md "LED and watchdog").
- [tests] [gate] (hardware-capture-fw, 2026-11-14) A branch inside a function generic over a closure, called from
  several sites with a closure each, failed gate statement 4 (hardware/fw/probe/fw-core/src/usb_identity/json.rs, 204 of 205
  regions) while the line view showed both arms run: each call site is an instantiation of its own, each took one arm,
  and llvm-cov's file summary takes per function the instantiation with the most covered regions, not their union.
  Keep the branch out of the generic part (pass the closure's result, not the closure), or drive each instantiation
  through every arm.
- [tests] (hardware-capture-fw, 2026-11-14) In tools/hw/test_hw.py's subreaper tests, a fake tool written as a shell
  script left orphans: when the test kills the shell, a helper it forked (`mv`, `sleep`) becomes this test's unreaped
  child and breaks the "nothing left" check. Write the fake as one process without children, or as one that never
  waits for its child, so the kill under test is the only thing that ends it.
