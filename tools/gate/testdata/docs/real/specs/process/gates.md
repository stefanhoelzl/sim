# Progress, gates and anti-gaming

## Status is computed, not claimed
- `progress.json` (not built yet) lists the work units and their tests. Work units are encoding classes,
  exception scenarios, requirement IDs, and firmware tests.
- The harness computes each status from the latest test run, so agents cannot claim "done".
- `ops/state.json` holds the current state and next steps; `ops/human-list.md` holds the human's queue. `FAILED_APPROACHES.md` records what did
  not work.
- No CI: every gate runs locally on this machine.

## Gate ladder (all local)
1. **Agent (implementer, reviewer):**
   - Runs `init.sh` in its worktree first: build plus boot smoke test.
   - Works on one item only.
   - Runs `./x pre`, `./x gate fast`, plus only the targeted stages the change can break
     (`./x gate merge --only tests-coverage` + `./x cov-uncovered`, `./x profile` rows). Never a full
     `./x gate merge` (human 2026-10-29 gate-runs; record `config.gate_runs`). No SubagentStop hook (not built
     yet).
   - FIXUP re-checks run only the stages the fix touches.
2. **Merge gate, once per item, inside `./x merge`** (see "Merging"); train steps get none until the train's
   final `./x merge` (roles-and-flow "Trains"):
   - Runs all relevant layers.
   - Applies the ratchet: the set of passing tests only grows.
   - Applies the add-only check on protected paths.
   - Applies the perf ratchet (stage `perf`, see Commands below and performance.md).
   - Runs the mechanical sweeps (stage `sweeps`, see Commands below).
   - Fails on removed or weakened tests not listed in a commit body, and on references to deleted identifiers
     (stages `removed-tests`, `stale-refs`, see Commands below).
3. **Full run (`./x full`):**
   - Runs all layers, new L1 seeds, perf and determinism.
   - The orchestrator runs it at the end of each batch and on demand.
   - New divergences or regressions become new work items.

## Protected paths (add-only in the merge gate)
- Expected data, golden outputs, accepted specs and tests, allowlists.
- `ops/`, written only by the orchestrator.
- All skills and role definitions (`.claude/skills/**`, `.claude/agents/**`): add-only in the gate; a change
  needs human approval and a gate exemption (human 2026-10-29).
- Perf targets and thresholds, metric definitions, the revert rule, gate budgets, escape rate.

## Anti-gaming
- The test author is not the implementer. L3 tests come from the spec-pipeline role, and the
  implementer cannot change them.
- Mechanical sweeps look for:
  - stubs (`todo!`, `unimplemented!`, placeholders);
  - test values or test names in `src/`;
  - new ignores or skips.
  - The merge gate's stage `sweeps` (Commands below) runs the mechanical part: protected files changed anywhere in
    the branch history, test names in non-test code, possibly swallowed errors. Stubs, ignores and skips are still
    the reviewer's checklist.
- For each item, the reviewer checks for "green but wrong": special-casing, broad
  tolerances, swallowed errors, stubs.
- External suites are pinned upstream. Skips are allowed only through a reviewed allowlist.
- Tolerance rules, divergence allowlists, test skips and accepted perf regressions (`Perf-accepted:` lines, perf
  stage below) need human approval.
- Flaky tests become work items. Quarantine counts as a skip, so it needs human approval.

## Code-quality gates (from specs/architecture/coding-guidelines.md)
- Fast check and merge gate: rustfmt, clippy -D warnings (incl. determinism disallowed-types/methods),
  architecture/layer check on the crate dependency graph, `forbid(unsafe_code)` outside the `sim-engine` runtime module.
- Merge gate: coverage ratchet (regions, never drops; exceptions only via protected allowlist; measured over the
  unit-test class only, see "Test classes" under Commands), zero-allocation run-loop test.
- Full run: AddressSanitizer for `sim-engine`.
- Fast check: cargo-deny (license allowlist, advisories, duplicate majors); see specs/architecture/dependencies.md.
- Fast check: `cargo-machete` (unused dependencies); `unreachable_pub` and `dead_code` as errors via the workspace
  lints (adopted 2026-10-18, work item A-hygiene).
- Fast check, stage `platform-clippy` (A-platform-gate, human 2026-10-29; no CI, we only run on Linux x86-64): `cargo clippy
  --target <triple> -D warnings --lib --bins` over the product crates (layers.toml minus `harness_only`) for
  x86_64-pc-windows-msvc, x86_64-apple-darwin, aarch64-unknown-linux-gnu, aarch64-apple-darwin and
  aarch64-pc-windows-msvc; it catches missing `cfg` gating and platform-only code that no longer compiles. Only the
  rust-std of those targets is in the pinned env (env/versions.toml); nothing is linked or run. `--all-targets` is not
  used: dev-dependency build scripts (criterion's `alloca`) need a target C toolchain. Real platform gaps go into
  `PLATFORM_KNOWN_GAPS` in tools/gate/gate.py (triple -> crate -> reason naming the A-platform-fixes item), never into a
  silent skip. `deny.toml` `[graph] targets` lists the same five triples plus x86_64-unknown-linux-gnu, so
  `cargo deny` checks licenses and bans for all six. aarch64 Linux tests under qemu-user are not in the gate: the env
  has no qemu-user or aarch64 cross toolchain (decided 2026-10-29).
- Fast check: complexity limits as clippy errors (`cognitive_complexity`, `too_many_lines`, `excessive_nesting`,
  `too_many_arguments`, `type_complexity`; thresholds in clippy.toml, see coding-guidelines.md).

## Commands
- `./init.sh`: build plus smoke test in the container; prints one line `OK init` or `ERROR init: ...`.
  The "boot hello_world" step is a hook (`boot_hello_world` in `tools/gate/gate.py`) until the machine exists.
- `./x gate fast [--base REF]`: fmt, clippy `-D warnings` (incl. the dead-code and complexity lints),
  `platform-clippy` (clippy for the other host triples, above),
  layer check, `cargo deny check licenses bans`, `cargo machete` (unused dependencies), gate unit tests,
  the stages `removed-tests` and `stale-refs` (below; cheap, so in the fast gate too), the stage `docs-api`
  (`cargo doc --no-deps` of the model API crates, `tools/gate/crate-groups.toml` `[groups.model-api]` read at REF,
  with `missing_docs` and `rustdoc::broken_intra_doc_links` denied),
  and the unit tests of the crates touched since REF and their dependents only, with no sample of other crates,
  plus a small sample of the property tests of the same crates (fewer cases, see "Test classes"); with no touched
  crate these stages print `skip <stage> (no crate touched)`. The final gate runs every crate before main. The gate
  uses the merge-base of HEAD with REF; REF defaults to `main`.
- `./x gate merge [--base REF] [--orchestrator-branch [--orchestrator-ref REF]]`: the fast checks, then all unit
  tests under `cargo llvm-cov` (stage `tests-coverage`), the coverage ratchet, all property tests at full case
  count (stage `props`), doc tests, `docs-api`, the add-only check on protected paths, the stage `sweeps`, and the
  perf ratchet.
- Test classes (human 2026-10-27, A-gate-cuts; evidence specs/archive/reviews/2026-10-27-gate-cpu.md: of a seeded merge
  gate's 1985 CPU-s, tests-coverage took 981 and perf 876, and the slowest instrumented tests are proptests,
  evaluator-vs-JIT diffs and edge sweeps):
  - **Unit tests:** small, fast (milliseconds, not seconds), one rule each. Built in the dev profile for the fast
    gate and instrumented (llvm-cov) in stage `tests-coverage`. Only this class counts for the coverage ratchet.
  - **L1 vector replays count as unit tests** (human 2026-10-27, A-gate-cuts step 1 option (a)): each stored vector is
    one instruction with a fixed state and an oracle-agreed exact outcome (tests/vectors/README.md), so the replays
    through the translator and the engines stay in the coverage scope; evidence
    specs/archive/reviews/2026-10-27-gate-cuts-coverage-gap.md (they reach the DSP/SIMD/multiply translate and decode paths).
  - **Property / differential tests:** proptests, evaluator-vs-JIT diffs, fuzz,
    edge sweeps; may be slow. Built in their own Cargo profile `[profile.props]` (`opt-level = 3` with
    `debug-assertions` and `overflow-checks` on, so arithmetic and invariant checks stay active), run uninstrumented
    and not counted for coverage. Stage `props` of the merge gate runs all of them at their full case count; the
    fast gate runs a sample: the property tests of the crates it selects, with a reduced case count (e.g.
    `PROPTEST_CASES=32`; tests with an explicit case count read the same setting): the sample is the reduced case
    count, not a subset of tests. Stage `tests-coverage` first writes CACHEDIR.TAG into target/llvm-cov-target and
    runs `cargo llvm-cov clean --profraw-only`: the profile data of earlier runs is not counted, while the instrumented
    workspace artifacts stay between runs (`--no-clean`: cargo rebuilds what changed), except the crates that depend on a
    workspace proc-macro crate, which are removed first so the macros expand, and are covered, in every run (without that, a warm run lost
    their coverage, A-gate-stage-select); `./x gate baseline` runs `clean --workspace`.
    The instrumented target is fingerprinted with the git tree of the worktree it was built from
    (`target/llvm-cov-target/gate-built-tree`, written after a green run only, with uncommitted files included): before
    a run the crates whose sources differ from that tree are removed too (all of them on a global file, everything
    when the fingerprint is missing or its tree unknown), so a rebase or checkout between two runs never leaves
    instrumented executables of other sources in the report (A-gate-stage-select step 2e, 2026-10-29: jit.rs 100 % ->
    77.73 %). A `tests-coverage` reuse record is stored only for a measurement whose tree is known, so a payload from
    stale artifacts is never reused.
  - Where they live: new property tests go into one test binary per crate, `crates/<crate>/tests/props/` (binary
    `props`, `tests/props/main.rs` plus modules), so they are built only in the props profile. Existing protected
    tests (L1, L3, accepted tests) are not moved (no protected edits): a nextest filterset `props` in
    `.config/nextest.toml` classifies them, together with `binary(props)`; everything outside the filterset is a
    unit test. The gate reads the filterset from REF, like the baseline and allowlist, so a branch cannot move its
    own tests out of the coverage scope. The per-test timeout overrides of the slowest tests move to the props
    profile run.
  - Coverage gap at the switch: before the coverage run is limited to unit tests, the regions that only property
    tests reach today are measured (llvm-cov with and without the props filterset, per file against
    `coverage-baseline.json`); each such region first gets a unit test, so the switch lands with the baseline
    unchanged and no new allowlist entry.
  - **Compile tests** (human 2026-10-29, A-compile-tests): tests that check a compile-time rule by compiling
    something (trybuild UI tests of the proc macros, fixture builds such as the post-monomorphization `map` assert).
    One test binary per crate, `crates/<crate>/tests/compile/` (`compile/main.rs` plus modules); a nextest filter
    `compile` read from REF (like `props`) classifies them, also existing protected ones that stay where they are. Merge gate: own stage `compile`, uninstrumented; fast
    gate: only when a proc-macro crate or a crate with compile tests changed; `./x full`: always. Not counted for
    coverage (what they exercise runs at compile time, which the coverage build sees anyway).
  - Rule for implementers and reviewers: every rule has a test of its class: a runtime rule a unit test, a
    compile-time rule a compile test; property tests are additional, never a substitute. A rule covered only by a
    property test is a missing test (reviewer finding).
- Header (every `./x gate fast|merge|full|baseline` run, decided 2026-10-21, A-gate-tooling): before the first
  check the gate prints what it tests, so a reused gate result can be checked against the branch head:
  `gate <mode>: HEAD <sha> '<subject>'; worktree clean` (or the number of uncommitted or untracked paths, which
  the commit-based stages do not see), and for fast and merge `base: --base <REF as given> = <sha>; merge-base
  with HEAD (used) <sha>` and `flags: --orchestrator-branch yes|no; --orchestrator-ref <ref> = <sha>`. The lines
  are also in `timings.json` (`header`).
- `--only STAGE[,STAGE...]` (fast and merge; human 2026-10-25, A-gate-only): runs only the named stages in their
  normal order (`coverage-ratchet` adds `tests-coverage`); unknown names are an error. For iterating on a failed
  stage only: the header reads `gate <mode> PARTIAL (--only ...)`, the last line `PARTIAL OK` or `FAIL`, and
  `timings.json` carries `"partial": true` and `stages`. A partial run is never a gate result: DONE needs a full
  `./x gate fast`; the merge decision's gate result is the full merge gate inside `./x merge`; FIXUP re-checks may
  run only the touched stages.
- `--fail-fast` (fast and merge, combines with `--only`; A-gate-load, human 2026-10-25): stops after the first
  failed stage; the last line names the stages not run (`not_run` in `timings.json`). For iterating only.
- Reuse (A-gate-reuse, human 2026-10-29): a stage that already ran green for the same tree (`git rev-parse HEAD^{tree}`)
  is not run again and prints `reused <stage> (<tree>)`: the whole fast gate, `tests-coverage`, and (also keyed by the
  base tree) `coverage-ratchet` and `perf`; `tests-coverage` is also keyed by the props and compile filtersets it
  reads from `.config/nextest.toml` at the base; the records are in `~/.cache/sim-gate/reuse` (disposable). The key also
  holds the container image, the commit messages since the base and the orchestrator flags. A dirty worktree never
  reuses and never writes a record; only a stage that ran green writes one (a partial `--only` run only for the
  stages it ran). A record that cannot be written prints one warning line and the result stands. `--no-reuse` (fast and merge) runs every stage and neither reads nor writes records. A fast gate that finds no record prints `no reuse of the fast gate: <cause>`
  (reuse off, worktree not clean with the first path, no record for this tree, or records for this tree that differ in the
  base tree, the identity or the inputs; records carry these parts), so a miss between an implementer's and a reviewer's run names its cause (2026-10-30).
- Stage selection by path (A-gate-stage-select, human 2026-10-29; fast and merge, not `./x full`): from the paths changed
  since the base (committed, uncommitted, untracked; renames count both paths). A path is non-code only if it is a
  `*.md` file, `docs/`, `specs/`, `ops/`, `.claude/`, `sources/`, `.gitignore`, `tools/`, `bench/`, `x`, `init.sh` or
  `crates/*/spec/**/*.md`; every other path (Rust, Cargo, `.config/`, toolchain, `env/`, `corpus/`, `tests/`, unknown
  files) counts as code. Without a code path the stages `clippy`, `platform-clippy`, `tests`, `props-sample`,
  `tests-coverage`, `coverage-ratchet`, `props`, `compile`, `doctests`, `docs-api`, `regs-drift` and `perf` print `skip <stage> (no code change)`; one code path
  anywhere runs all of them. `gate-unittests` and `bench-unittests` run only when a path they read changed
  (`tools/gate/`, `tools/bench/`, `bench/`, `x`, `deny.toml`, the sources manifest, `env/`, `.config/`, Cargo and
  toolchain files, `FAILED_APPROACHES.md`, the layer rules (`tools/layers/layers.toml`), the perf runner examples, the S5 firmware images, this file); else they print `skip <stage> (no gate change)`. Within `gate-unittests`, the real-data class of `./x api-diff` (`RealApiDiffTest`) runs only when `tools/gate/api_diff.py`, `crate_groups.py`, `crate-groups.toml`, `test_api_diff.py` or `docs_testlib.py` changed, else its log has `skip RealApiDiffTest (no api-diff change)`; `./x full` always runs it.
  `fmt`, `layers`, `deny`, `machete`, `removed-tests`, `stale-refs`, `protected` and `sweeps` always run.
- Load (A-gate-load): base perf results are cached in `~/.cache/sim-gate/perf` (mounted at `/gate`), keyed by base
  commit, the runner sources built on base, the perf settings (incl. callgrind args), the container image and the
  valgrind/rustc versions; HEAD is always
  measured, unstable base results are not stored, deleting the directory only costs time. A machine-wide FIFO lock
  (`~/.cache/sim-gate/<stage>.fifo`) lets one gate at a time run `perf` and `tests-coverage`. `./x` runs containers
  with `--init` and a unique name and removes the container when the client gets SIGTERM/SIGINT/SIGHUP. nextest
  fails a unit test after 10 s (`TIMEOUT` with the test name, no warning below; the
  `default` profile of `.config/nextest.toml`, A-gate-stage-select step 2, human 2026-10-29); a test that needs longer
  is a property test (profile `props`, 60 s periods, overrides only for the two slowest jit tests). The Python gate
  tests have the same limit (`tools/gate/unittime.py`).
  A test nextest TERMINATED for its timeout (type `test timeout` in the JUnit report each profile writes, `junit.path`) is
  re-run once, alone (one test thread), in the stages `tests`, `props`, `compile`, `tests-coverage` (instrumented, the same
  profile data directory, so the retry counts toward coverage) and `tests-all` (human 2026-10-30). A pass is named in the result
  line (`retried after timeout: <test> (<first> s, retry <t> s)`) and in `timings.json` (`retried`); a second timeout, or any
  other failure in the run, fails the stage as before. When the timeout made nextest cancel the rest of the run (fail-fast, `Canceling due to test failure` in the log), the other tests did not run and a single-test retry would leave the stage green on partial data (the coverage ratchet failed on 130 untouched files, 2026-10-30): the whole stage then re-runs once instead, and only a fully green re-run is OK, so a stage that is not fully green stores no reuse record.
- Host load (A-host-load, human 2026-10-30): every container except the benchmark runs `nice -n 19 ionice -c3` with
  `--cpu-shares=1024` (equal CPU weight, no hard cap), and the gate sizes its pools by the affinity/cgroup quota (`usable_cpus`). `./x gate
  merge|baseline`, `./x full` hold the host-wide FIFO lock `merge` in `~/.cache/sim-gate` (holder `pid N since T`; arrival order, "Queues and slots" in infrastructure.md), so
  merge-class runs queue, with no timeout of their own, and release it on exit or signal. Polite containers also get `--memory=<RAM - 10 GiB>` (min 4 GiB) divided by the slot count with `--memory-swap` equal (cgroup v2 counts their page cache, so build files cannot swap the desktop out) and `CARGO_BUILD_JOBS=<cores - 3>` unless the caller sets it. Heavy commands (`./x gate`, `full`, `profile`, `./x env cargo ...`) also wait for one of N global slots (default 4, `slots.toml`).
- `./x failed --tags a,b` prints the `FAILED_APPROACHES.md` entries carrying any of the area tags (each under its
  section heading); `./x failed --list` prints the known tags with their entry counts. An entry is a top-level list
  item or a paragraph; its tags are the `[tag]` runs at its start and after a sentence end (`... slices. [gate]
  ...`), so one entry can carry lessons for several areas; a bracketed word inside a sentence is text. Runs on the
  host (`tools/gate/failed.py`, no container).
  - Stage `regs-drift` (merge gate, pre-lock; A-regs-drift-stage, human 2026-10-30): regenerates the register files as
    `./x regs` does (`tools/gate/regsgen.py`) and fails when the working tree then differs from the commit in a generated
    file (`src/regs/*.rs`, `src/u585.rs`, `src/u585_stubs.rs`); the regenerated files stay in the tree for review.
    Skipped without a code path.
  - Stages `removed-tests` and `stale-refs` (decided 2026-10-20, human): REF versus the HEAD commit (uncommitted
    changes are not seen). No branch is exempt, `--orchestrator-branch` included. About 1 s (both trees scanned
    once). Logs: `target/gate-logs/removed-tests.log`, `stale-refs.log` (all findings; the stage line shows the
    first).
    - `removed-tests`: every `#[test]` function (also inside `proptest!`) per file, with its number of `assert!`,
      `assert_eq!`, `assert_ne!` and `prop_assert*!` calls (`debug_assert*!` does not count). A REF test is paired
      with a HEAD test of the same name, in the same file first, then in any file (a move is not a removal). An
      unpaired REF test is removed (a rename removes the old name); a paired one with fewer assertions is weakened.
      Each finding fails with file:line in REF, unless a commit body in REF..HEAD has the line
      `Removed-test: <name> — <reason>` (`-` instead of `—` is accepted; `path::name` counts by its last segment).
      The implementer and the reviewer check the reason.
    - `stale-refs`: the deleted identifiers are the removed test names, their test IDs (`rcc_076` of
      `rcc_076_clock_interrupts`) when no HEAD test carries the ID any more, and the `pub` / `pub(..)` items (fn,
      struct, enum, trait, type, const, static, mod, union) of REF whose name no longer appears in HEAD's Rust code.
      Each mention in HEAD fails with file:line: in `docs/**`, in every `*.md` (e.g. `tests/DEFERRED.md`, crate
      READMEs) and in Rust comments and doc comments. Not searched: `specs/archive/reviews/**` and `ops/**` (historical
      records) and `FAILED_APPROACHES.md` (journal), `crates/sim-periph-stm32/spec/<peripheral>/**`
      and `docs/reference/interfaces/**` (test plans keep plan-only tests on purpose), `.claude/**` (protected skills and
      roles). `specs/architecture/**` and `specs/process/**` are searched.
    - Noise rules of `stale-refs`: not searched are names under 4 characters, all-lowercase single words (`buffer`,
      `rearm`: prose and parameter names), a few std names (`Result`, `Error`, `Option`, ...), and words that occur
      in `crates/*/spec/ref/**` at REF (hardware names such as `SysTick`, `Nvic`; read at REF so a branch cannot widen the
      list; only names without `_`, so a deleted `RCC_BASE` still counts). A name with `_` counts anywhere; any
      other name (`CamelCase`) only where written as code (inline code span, fenced block, code span in a comment).
      A Markdown block (paragraph, list item, each table row) or comment line containing rejected / removed /
      renamed / replaced / superseded / dropped / deleted / formerly / "(was" is a historical record and does not
      count. A remaining false hit is accepted with a commit body line `Stale-ref: <identifier> — <reason>`. Every
      mention not counted (historical record or `Stale-ref:`) is written to `stale-refs.log` as
      `not counted: file:line identifier (reason)`, and the stage line gives their number; the reviewer checks them
      (the historical rule also hides a real stale mention in the same block).
    - Retired paths (A-docs-layout-2, human 2026-10-30): `stale-refs` also fails on any mention of a `RETIRED_PATHS`
      prefix (the old design and interfaces directories under `specs/`, listed in `tools/gate/gate.py`) in a file at HEAD outside `specs/archive`, `ops`,
      `FAILED_APPROACHES.md` and the gate files that name them (one `git grep`).
    - Scanner limits (a Rust-aware scanner, no parser: comments, strings, raw strings and char literals are told
      apart from code). Not seen: tests whose name is a macro parameter (`fn $name` in `macro_rules!`), tests made
      by proc macros, build scripts or code generators (e.g. the tests `sim-svd` emits as text; the checked-in
      generated files are scanned), test attributes other than `#[test]`, and items defined by macros. Assertions
      are counted as written in the test body: calls in helper functions or other macros are not seen, a loop
      counts once. Tests are matched by name, not module path. Not detected: a test disabled with `#[ignore]` or
      `#[cfg(...)]` (it is still counted), and assertions replaced by the same number of trivial ones; the
      reviewer's checklist covers both.
  - Ratchet: region coverage per file, measured by the unit tests only (A-gate-cuts), must not drop versus
    `tools/gate/coverage-baseline.json`. New files need 100 % unless `tools/gate/coverage-allowlist.toml` lists
    them with a reason. `./x gate baseline` measures the same scope.
  - Add-only: globs in `tools/gate/protected.toml`. A protected file may be modified or deleted only by
    human commits: the human's author identity and no agent `Co-Authored-By` trailer.
    - With `--orchestrator-branch` (the reviewed branch is, or is based on, the orchestrator's branch), commits of
      base..HEAD that are reachable from `--orchestrator-ref` (default `orchestrator`) or patch-identical to one of its
      commits count as orchestrator commits and may also change the paths in protected.toml `[orchestrator]`.
      Patch identity is exact (`exact_patch_id` of each commit's own `git diff-tree -p` output, compared against
      the commits of `REF ^HEAD ^base`; an empty item commit thus matches an empty orchestrator commit, which is
      harmless as it changes no file): the commit's diff text byte for byte (paths, modes, content and 3 context
      lines, whitespace included, binary data), minus only the `index` lines (blob SHAs) and the line numbers in hunk headers. Not `git patch-id`/`git cherry`, which
      ignore whitespace, so an item commit differing from an orchestrator commit only in whitespace would pass. An
      orchestrator commit that a rebase of `orchestrator` gave a new SHA (same patch, possibly at other line numbers, e.g.
      an `ops/journal.jsonl` append) stays the orchestrator's, so a stale spec base does not turn the stage red;
      one whose patch changed in the rebase (conflict resolution) is judged as an item commit. Limit: a hunk
      identical to an orchestrator hunk, including its context lines and function header, at another place of
      the same file counts as identical. A merge has no patch identity and is always the item's. An item's own non-human
      commits are judged by what each commit changes (its own name-status; a merge by its combined diff): a
      modify, delete, type change or rename of a protected file fails unless an item commit added that file, even
      if the net diff against the base is empty or an addition (e.g. an item commit reverting an orchestrator
      change, or editing a file the orchestrator added; deleting a base file and re-adding it fails on the
      delete). A merge is also compared with each parent reachable from the orchestrator ref (the combined diff omits
      a file equal to one parent), so a merge that drops the orchestrator side's change to a protected file fails; an item
      commit adding back a protected base file the orchestrator deleted fails whatever its content
      (A-gate-protected-fix-debt, 2026-10-30). A revert does not clear a failure: `sweeps` reports every commit that
      changed a protected file, net diff or not (human 2026-10-30, sweeps-strict). The start point is the gate base (`--base`, e.g. `feature/<item>`): every protected file that
      exists there - such as accepted tests the test writer added on the feature branch - is add-only for the
      item, as is every file an orchestrator or human commit adds; only files an item commit added (and that do
      not exist at the base) it may change, rename and delete. So item branches stay add-only under the flag too
      (decided 2026-10-20, human; roles-and-flow.md "Changes to protected paths"; start point and patch identity
      2026-10-21, A-gate-tooling). A REF that names no commit fails the gate up front; one that shares no commit
      with HEAD fails the add-only check. Without the flag only human commits may change protected files (judged
      on the net diff base..HEAD; the stage `sweeps` also sees changes the net diff hides).
    - Each violation is reported per commit: status, path, short SHA, subject.
  - Stage `sweeps` (merge gate, after `protected`; same flags; about 1 s): mechanical pre-review checks of
    base..HEAD. A finding that fails is listed as `FAIL ...`, a warning as `warn ...` in
    `target/gate-logs/sweeps.log`; the stage line shows the first failure and the number of warnings with the
    first one. The reviewer reads every warning.
    - (a) Protected history (fails): every commit of base..HEAD that modifies, deletes, renames or changes the type
      of a protected file, whether or not the net diff shows it (a change later reverted, an edit of a file the
      feature branch added). An item commit (the classification of the add-only check above; without the flag
      every non-human commit) on a file no item commit added fails; human and orchestrator commits on protected
      files are listed as warnings. A revert does not clear a failure: the change has to leave the history.
    - (b) Test names in non-test code (warns): an added line (`git diff -U0 base HEAD`) of non-test code that
      contains the name of a `#[test]` function of HEAD (names with `_`, at least 4 characters) or its test ID
      (`rcc_076`), in code or in a string literal (comments do not count). Names the non-test code itself declares
      (fn, let, const, struct, ...) are left out. Non-test code: `.rs` files under a `src/` directory, without
      `#[cfg(test)]` / `#[test]` items (attribute to closing brace) and without the files of `#[cfg(test)] mod x;`
      declarations (`x.rs`, `x/**`) and `#![cfg(test)]` files. A warning, because a test name can be a legitimate
      identifier; the reviewer decides.
    - (c) Swallowed errors (warns): added non-test lines with `unwrap_or_default()`, a statement ending in
      `.ok();` (not a `let`, `return` or assignment) or `let _ = <call>` (a function or macro call; `let _ = (a,
      b);` does not count). A warning, because the existing code has legitimate uses (closing a child process,
      best-effort output); the reviewer checks each one against "no swallowed errors" (coding-guidelines.md).
    - Not checked: new `pub` items without a user in a second crate (not cheap: it needs a cross-crate use
      analysis), stubs, `#[ignore]` and skips (reviewer checklist).
  - The gate reads the config, baseline and allowlist from REF, so a branch cannot loosen its own gate.
  - Perf ratchet (stage `perf`, decided 2026-10-20): host instruction counts (callgrind Ir) of the fixed-iteration
    runners in `tools/gate/gate.py` `PERF_RUNNERS`, HEAD versus REF; no stored baseline.
    - Runner `crates/sim-engine/examples/perf_runner.rs`: the JIT workloads of `crates/sim-engine/benches/workloads/`
      (`WORKLOADS`), shared with the criterion bench `jit`; a new workload is one entry there. They run with
      `compile_first()` tiering, and the group `interpreted` with `interpret_only()` (jit-config.md §4, Q3): single
      thread, names and figures unchanged. A REF from before the
      sim-jit -> sim-engine rename (A-engine-rename) builds it from `sim-jit`: each `PERF_RUNNERS` entry lists
      (crate directory, package) pairs, and a tree uses the first whose directory has a `Cargo.toml` (overlaid runner
      sources bring none); transitional, remove the `sim-jit` pair once no base predates the rename.
    - Runner `crates/sim-board-stm32u585/examples/machine_perf_runner.rs` (added 2026-10-21, A-gate-tooling): firmware
      on the U585 bench board, so machine and MMIO items are covered (bus, access policies, peripheral models).
      Workload `machine/s2_const_mmio`: benchmark S2-const (GPIO writes, USART1 status reads, control-register
      read-modify-write; 9 MMIO accesses per loop iteration) built with an endless loop count
      (`crates/sim-board-stm32u585/tests/firmware/s2-const-endless.elf`, `gen.py`); one iteration runs 1 ms of simulated time (48 000 cycles at
      48 MHz) after the warm-up until quiet (start-up, translation, tier-up). Its elements are the MMIO accesses of one slice (counted by
      `--list`; 14 897 on 2026-10-21), so the table's `Ir/elem` is host instructions per MMIO access including the
      loop's own code. Every benchmark scenario has a workload (decided 2026-10-25, human): `s1_coremark` (CPU-only
      board, 0.25 ms slices, elements = guest cycles). Steady state (A-perf-steady-state, human 2026-10-29): every
      slice workload (S1, S2, S3, S5) warms up until the engine is quiet, then measures its slices; S4 is the start-up
      row and unchanged. Quiet (the runner's `Quiet`; counters only, never wall time, so lockstep runs stop at the same
      slice): a window of 64 slices (at least the 40 slices of the longest measurement) holds at most 16 code events
      (translations, plus one per slice whose code-cache size changed: a block installed), no compile job begun by the
      background compiler (`Engine::compile_jobs`, the jobs queued, released or compiled; the worker's real work) and
      no slice that interpreted more than 16 blocks. It does not wait for the virtual worker's backlog to empty: in
      lockstep the worker advances in dispatches of the main thread, a loop that chains makes few of them, and the
      jobs of a trickle block take hundreds of slices to come due (s5_crc32: 16 blocks queued after 4 000 slices); a
      compile-free window is the evidence the worker has nothing to do. Events are not required to be zero: a slice
      ends at a new guest instruction each time and translates a suffix block, so a long loop keeps a trickle; its
      compile jobs are the residual `:worker` figures (coremark 25 k, huffbench 12 k, nbody 11 k Ir/iter, 5-10 % of
      main, deterministic; the other rows under 100). The warm-up fails after 4 000 slices. Slices until quiet
      (measured 2026-10-30): coremark 2015, nbody 748, huffbench 312, matmult 184, dma 180, timer 109, multitimer 103,
      crc32 81, s2_const 79, s2_ptr 78, timdma 66. The runner prints
      `warmup_slices` per run (information, outside the ratchet). This replaces the fixed warm-ups and the `_steady`
      duplicates of A-perf-s1-steady and A-perf-steady-rows (`s1_coremark_steady`, `s5_nbody_steady`,
      `s5_huffbench_steady`, `s3_timer_steady`, `s3_multitimer_steady`): each plain row is now the steady figure. A
      `:worker` figure above its floor on a row means the quiet condition no longer leaves the worker idle. The perf
      cache key carries `PERF_METRIC`, so a base measured under the old definition is not reused),
      `s3_timer`, `s3_multitimer`, `s3_dma`, `s3_timdma` (1 ms slices
      of endless variants, `crates/sim-board-stm32u585/tests/firmware/gen_perf.py`) and `s4_startup` (one whole start-up of the 40-function
      image per iteration). Benchmark S5 (Embench-IoT) contributes four of its 19 kernels, `s5_crc32`, `s5_matmult_int`,
      `s5_huffbench`, `s5_nbody` (A-bench-s5-embench, human 2026-10-28; 0.25 ms slices on the CPU-only board at 160 MHz,
      elements = guest cycles; why these four: benchmarking.md "S5 Embench"). A new workload is one entry in its `WORKLOADS`. Workload names must be unique across runners
      (the stage fails otherwise); a new runner is one `PERF_RUNNERS` entry (example, crates).
    - Config and figures of the machine workloads (A-jit-config step 5, jit-config.md §4, human sign-off): every
      `machine/*` workload runs `production()` tiering (one background worker) with the virtual worker in lockstep,
      L = 1024 dispatches (§3, Q2), so its figures are repeatable; callgrind runs it with `--separate-threads=yes
      --fair-sched=yes` (`gate.valgrind_args`, per workload, part of the base cache key) and reads the per-thread
      files `out-NN`. Two figures per workload: `<workload>:main` (thread 1; the primary figure, 2 % ratchet) and
      `<workload>:worker` (the sum of every thread >= 2: `machine/s4_startup` boots a new board, so a new worker,
      per iteration). The worker figure is gated at 2 % only when its base cost is at least max(50 k Ir/iter, 5 %
      of the main figure); below that floor it is listed (Q5), not gated, not checked for stability (a worker's
      totals vary with its idle time) and not re-measured; it is exempt from the sanity checks of the Repeats
      rule (its cost per iteration can be zero). `machine/s4_startup.compile` runs the same start-up with
      `compile_first()` on the main thread, single-thread: its figure guards the translation cost that the worker
      hides (Q4). `Perf-accepted:` names a figure (`machine/s1_coremark:worker`). The runner's `--config` and
      `--lockstep` options (`./x profile --config`) are not used by the stage.
    - Base: an archive of REF unpacked in `target/perf/base-src` (removed after the build) with HEAD's runner
      sources copied in, so both sides run the same workloads. The source list is the rustc dep-info of HEAD's
      runner builds (repo files outside `target/` and outside `src/` library code: runners, workloads, toy ISA,
      firmware included with `include_bytes!`), so a new `#[path]` or firmware file is picked up without a hand-kept
      list. If a runner does not build against REF, REF's own copy of it is used and the stage line says so
      (`base ran its own <runner> workloads`); if REF has no such runner (it is new on the branch), its workloads
      are measured on HEAD only and listed, not compared (`base has no <runner> ...`). Build into
      `target/perf/base-target` (kept as a build cache for the
      dependencies). The unpacked files get the current time as mtime (`tar --touch`; overlaid files likewise):
      `git archive` stamps them with the commit time, and Cargo's fingerprints compare mtimes, so a base commit
      older than the last base build would look fresh and the stale runner would be measured. Consequence: the
      workspace crates of the base runner are recompiled on every perf stage; dependencies stay cached.
    - Profile (decided 2026-10-21): both runners are built with `--profile gate` (`Cargo.toml`: inherits release,
      no LTO, 16 codegen units), because release uses fat LTO and one codegen unit, which makes every perf-stage
      build much slower. Base and HEAD must be built with identical settings. If REF's `Cargo.toml` has no
      `[profile.gate]` (until the profile is on main), both are built with `--release` plus HEAD's gate settings
      forced through the environment (`CARGO_PROFILE_RELEASE_CODEGEN_UNITS=16 CARGO_PROFILE_RELEASE_LTO=false`, i.e.
      every key of HEAD's `[profile.release]` + `[profile.gate]`), because `--release` alone reads each tree's own
      `[profile.release]` (HEAD: fat LTO; base: Cargo's default), and the same profile name is not the same
      settings (seen: −23.8 % on `unchained_flash` from build settings alone). A key that REF's
      `[profile.release]` sets and the overrides do not cover fails the stage. The stage line then says
      `both sides built with --release and <overrides> (= HEAD's [profile.gate]): base has no [profile.gate]`;
      profile and overrides are in `perf.json` (`profile`, `profile_env`).
    - Method: every workload under callgrind at `--iters` N1 = 10 and N2 = 40; cost per iteration =
      (Ir(N2) − Ir(N1)) / (N2 − N1), so set-up and translation cancel. HEAD cost > base cost × 1.02 fails. All
      runs go in parallel (counts do not depend on load).
    - Repeats (human 2026-10-27, A-gate-cuts; callgrind Ir of the single-thread configs is deterministic and the
      lockstep main and worker figures are repeatable to a few tens of Ir per iteration, measured in
      2026-10-30-lockstep-repeatability.md; the repeat only guards against non-determinism): one callgrind run per
      (figure's workload, N). A second run of that
      workload's two counts follows only when its first cost is outside ±1 % of base or a spread check fails (the
      checks a single run allows, e.g. a non-positive or non-finite cost); with two runs, values that differ by more
      than 0.1 % (an Ir value or the resulting cost) fail the stage as `unstable` with the numbers, and the ratchet
      uses the second pair. The stage line names the workloads that got a second run. A base measured on a perf-cache miss
      keeps two runs (signed off with the A-gate-cuts docs, 9305710), since only stable base results
      are stored and a stored result serves every later gate on that base.
    - Accepted regressions (decided 2026-10-21, human; first use A-jit-optlevel-none): a deliberate, human-approved
      regression is a commit-body line in base..HEAD `Perf-accepted: <workload> <max delta> % — <reason>`
      (`-` instead of `—` and `8.5%` are accepted; workload as in the table, e.g. `dispatch/indirect_flash`). That
      workload may then exceed the 2 % ratchet up to the stated delta (exactly at the bound passes); above it the
      stage fails with `(… > <bound> % accepted)`. Other workloads stay on the 2 % ratchet. A malformed line (no
      number, no `%`, no reason, not at the start of a line, or split over several lines: every part must be on
      the line of `Perf-accepted:`) is ignored; of several lines for one workload the largest bound counts. The
      stage line lists the exceptions used, `accepted (Perf-accepted:): <workload> <delta> (<= <bound> %)`;
      `perf.json` has `accepted` and `exceptions`. The bound should be the measured delta plus a small margin, so a
      later unapproved regression on the same branch still fails.
      - Every `Perf-accepted:` line needs human approval recorded in the orchestrator journal
        (`ops/journal.jsonl`: an entry naming the item and "approved" for the regression). The gate does not check
        this; the reviewer does, and rejects an item that adds a `Perf-accepted:` line without that approval.
    - Memory figures (A-memory-metrics, human decision 2026-10-31; notify ON for `cache_blocks` and `code_bytes`
      above +2 % (A-memory-ratchet, human approval 2026-10-29 mem-threshold (b); changed to notify-and-approve, no
      failure, A-gate-memory-notify, human 2026-10-30 memory-notify: "no hard gate for memory, I just want to be notified
      and approve memory degradations");
      `heap_peak` is recorded and printed only, informational): per workload the size of
      the JIT's code cache the run ends with (`cache_blocks`: blocks registered since the last flush, invalidated
      ones included; `code_bytes`: host bytes of their generated code or interpreter programs; engine
      `Engine::cache_size`, a gauge next to the `Stats` counters). Both runners print
      `cache_blocks\t<n>\tcode_bytes\t<n>\theap_peak_bytes\t<n>` at the end of a run. The stage runs every workload plain
      (not under valgrind) at `--iters 40` (the larger count), `MEMORY_RUNS` = 5
      times per side, all in parallel (memory does not depend on load), and takes the median per figure. HEAD and
      base are measured the same way as Ir (base from the perf cache: `memory` is part of the cache entry; a base
      runner of its own that predates the line has no figures and the table shows `-`).
      - Peak RSS is not recorded (human 2026-10-28, A-platform-fixes): it was noisy (0.5 to 1.6 % run to run, up to
        8 % between builds of one source) and never gated; `cache_blocks` and `code_bytes` are identical in every run
        and +0.00 % between a base and a HEAD of the same source. The RSS noise analysis stays in
        `specs/archive/reviews/2026-10-30-rss-noise.md`.
      - Notification (`MEMORY_MAX_GROWTH` in `gate.py`): HEAD may exceed base by at most 2 % in `cache_blocks` and in
        `code_bytes` (no noise and no build offset; 2 % is the Ir ratchet's figure and leaves room for the rounding
        of a lowering change): these two are the sharp detectors of JIT growth. Growth beyond the bound never fails
        the stage. The stage prints one line per regressed workload and figure under the memory table,
        `MEMORY: <workload> <figure> <base> -> <HEAD> (+x %)`; exactly +2 % is no regression; a workload without base
        figures is listed only. The Ir ratchet and every other check are unchanged.
      - Approval: a commit-body line in base..HEAD `Memory-approved: <workload> <figure> — <reason>` (`-` for `—`; one
        line; a malformed line is ignored) records the human's approval; its row prints as `MEMORY (approved): ...`.
        `./x merge` collects the `MEMORY:` lines of its gate runs and, after a merge with unapproved ones, prints
        them last under `!!! MEMORY NOT APPROVED (n)` and writes them to `<gate cache>/memory/<merged sha>.json`
        (`mergeq.merge`); the merge is not held back. A reused perf stage replays the notices stored in its reuse record. The orchestrator reads the record and asks the human, who
        approves after the fact (a later commit with the `Memory-approved:` line) or has the growth fixed. Like
        `Perf-accepted:`, the line needs the human's approval; the gate does not check it, the reviewer does.
      - `heap_peak` (A-heap-peak, human 2026-10-30 rss-measure (c)): the peak live heap bytes of the run, from a
        counting `#[global_allocator]` (`sim_engine::CountingAlloc`, one relaxed load per allocation while off).
        Deterministic: it counts requested bytes, so it does not depend on glibc's arenas or the runner's path,
        **Informational**, no bound, its column is headed `(info)`; turning it into a ratchet is a
        later gate change for the human. Both runners install the allocator and switch the counting on when
        `SIM_COUNT_HEAP` is set, which only `memory_run` sets: the memory figures come from their own plain runs,
        so the callgrind Ir runs and their cached baselines are unchanged (the allocator itself stays installed
        there, with the counting off). A base runner from before the figure prints a line without it and the table
        shows `-`. The line ends `heap_peak_bytes\t<n>`; a base runner from before the RSS drop
        still prints `peak_rss_kb\t<n>` before it, which the gate skips.
    - Output: a table base / HEAD / delta / HEAD Ir per element (blocks, loads) under the stage line, then the
      memory table (HEAD's figure and its delta to base per workload; the heading names the ratcheted figures and says `heap_peak` is informational); raw counts
      in `target/gate-logs/perf.json`, callgrind files in `target/gate-logs/perf/` (open with `callgrind_annotate`),
      build output in `perf-build.log`. Runtime (measured 2026-10-20): about 5–7 s with a warm
      `target/perf/base-target`; about 13 s with a cold one when sccache already holds the base crates; 1–2 min
      when it does not (the worst case in a fresh review worktree). The base workspace-crate rebuild on every
      run (`tar --touch`, measured 2026-10-21, warm dependencies): 1.6–1.7 s with sccache, 8.3 s without; whole
      stage 9.6–11 s warm; 153 s in a fresh worktree with the fallback overrides (HEAD and base both cold).
      The machine runner (measured 2026-10-21): whole stage 16–25 s with a warm `target/perf/base-target` (about
      +6–14 s: its callgrind runs and the base rebuild of the board crates); 112 s on the first run with a cold one.
    - Not caught: instruction counts do not see cache misses, branch mispredictions or memory-level effects.
      Wall-clock comparisons stay in `./x bench` (interleaved, `--psi-max`, benchmarking.md) and A/B runs from the
      `profile-performance` skill.
- `./x full`: the full run as far as built: the static checks of the fast gate, all tests (the unit tests, then the stage `props`), doc tests, and
  `corpus-load`: every ELF of this checkout's firmware corpus (`corpus/build.py --keys`) loads with `sim-loader`
  (`load-elf`, crate `sim-harness`) and gives the entry point and load image its manifest describes. A corpus not
  built for the current image fails the check (`./x corpus` first); `embench-verify` (A-bench-s5-embench): the 19
  Embench kernels of benchmark S5 run on our CPU-only machine at the benchmark's workload size and pass their own
  `verify_benchmark` (needs the pinned suite in the cache, fetched by `bench/build.py`); `l4-run` (acceptance-boot S8, the
  L4 slot): the corpus images of `tools/gate/l4.py` `CASES` (Zephyr `hello_world` and ztest images, STM32CubeU5 HAL
  examples) run on the full board binary `u585-full --for=<simulated-time budget>` and the console they print must meet
  the `pass_fail` criteria of their corpus manifest entry (a missing corpus fails; the manifest's `timeout_s` bounds
  the wall-clock time). A Cube example prints nothing: its case names a pin rule (the LED port read with `--gpio=h`,
  sampled at growing budgets) and/or a clock it must have reached (`cpu_cycles` over the budget); each run must also end with the core not locked up and not in a fault handler (the `SIM-CORE exception=<IPSR> lockup=<0|1>` line of `--stats`); the examples that
  cannot run yet are in `l4.EXCLUDED` with the reason. A case marked `slow` (`kernel.fpu_sharing.generic.arm`, ~30 s of
  wall time) runs only in `./x full` (`l4.cases(full)`), never in the fast or merge gate. Other corpus images join by
  adding a case. New L1 seeds, perf, determinism,
  and AddressSanitizer are added with their work items.
- `./x gate baseline`: regenerates the coverage baseline. Only the human or the orchestrator uses it.
- Output: one line per check, `OK` or `FAIL` with the first error line. Full logs go to
  `target/gate-logs/<check>.log`. Step durations go to `timings.json`, with history in
  `timings-history.jsonl`. `steps` is run time without lock waiting; `lock_wait` (seconds per flock: `merge`, `perf`,
  `tests-coverage`, `props`) and `lock_wait_total` (also in the last output line) hold the waiting, and `build` the
  seconds until nextest started the tests (null for stages without nextest; 0.25 s resolution; A-gate-timings).
  The fast gate's test selection goes to `selection.json`.
- Gate unit tests: `python3 -m unittest discover -s tools/gate -p 'test_*.py'`.

## Merging: `./x merge BRANCH [GATE-ARGS]` (A-merge-and-slots, human 2026-10-28)
- Meant for `run_in_background`: it blocks until its turn, so the caller does not poll. Two parts (A-gate-stage-select
  step 2, human 2026-10-29): before the queue, `git fetch origin main`, `git rebase origin/main` of BRANCH in its
  worktree (must be checked out and clean) and the stages that read only the item (fmt, clippy, platform-clippy, layers,
  deny, machete, gate-unittests, bench-unittests, removed-tests, stale-refs, regs-drift, sweeps: `mergeq.PRE_LOCK_STAGES`, run as
  `./x gate merge --only <them>`, which takes no merge-gate lock) unless a green record exists. Then a FIFO ticket on the
  `mergeq` queue (`~/.cache/sim-gate`, infrastructure.md "Queues and slots"); under it: fetch and rebase again, the
  stages that need the tree on the current main (tests-coverage, coverage-ratchet, props, compile, doctests, protected,
  perf: `mergeq.LOCKED_STAGES`), then `git push origin <sha>:main`. Soundness: if the second rebase changed the tree
  the pre-lock stages passed on (main moved by more than `ops/`), every stage runs again under the lock; after an
  ops/-only move the pre-lock result stands (range-diff shows the item unchanged). `--only`/`--fail-fast` GATE-ARGS
  run the gate once under the lock as before.
- Green record: a full `./x gate merge` that passes on a clean checkout (no `--only`/`--fail-fast`) writes
  `~/.cache/sim-gate/green/<key>.json`; key = HEAD tree, merge-base with the base, the commit messages in between
  (the gate reads them) and the extra gate arguments. A matching record (same tree, base and messages) skips the
  gate, so a branch whose merge gate already passed (e.g. an earlier `./x merge` whose push failed) merges at once. A
  rebase onto a moved origin/main changes the base, so that branch is gated again. Stage-level reuse for the same
  tree hash: A-gate-reuse (queued).
- Trains: steps land on `feature/<topic>` without this command; one `./x merge feature/<topic>` at the end
  (roles-and-flow "Trains").
- Exactly one line on stdout (the gate output goes to stderr): `merged <sha>` (exit 0; also when the branch is
  already in origin/main), `conflict: <files>` (exit 1; the rebase is aborted, the branch is as it was),
  `gate failed: <stages>` (exit 1), `push failed: <reason>` or `error: <why>` (exit 2). Nothing is pushed unless
  the gate is green for the pushed commit.
- Refused push (A-agent-tooling, human 2026-10-28; origin/main moved during the gate, 4 times on 2026-10-28, mostly
  by `ops/`-only commits): under the same ticket the merge fetches and looks at what moved
  (`git diff --stat <old base> origin/main -- . ':!ops'`). Only `ops/` moved: rebase, `git range-diff` must show
  every commit of the item unchanged (`=`), push again without a new gate (the gate result carries over: `ops/` is
  outside everything the gate judges). Anything else moved, or the range-diff shows a change: rebase and run the merge
  gate again on the rebased tree, at most 2 extra gate runs. A rebase conflict ends in `conflict: <files>`. At most 5
  pushes in all; a refusal while origin/main did not move (a hook, rights) stays `push failed: <reason>`.
  "Nothing is pushed unless the gate is green for the pushed commit" holds up to the `ops/`-only carry-over.
- `./x merge --ops BRANCH` (orchestrator): fast-forward `origin/main` to an `ops/`-only branch (checked out and clean).
  No queue ticket, no gate. Refuses with `refused: outside ops/: <files>` (exit 1) if the branch changes anything
  else relative to `origin/main`; rebases onto `origin/main` and retries when the push is refused (5 pushes); then
  `merged <sha>`, `conflict: <files>` or `push failed: <reason>`. It replaces `git push origin orchestrator:main`.
- `./x worktrees clean` (human 2026-10-30; `tools/gate/worktrees.py`): removes the agent worktrees under the main
  worktree's `.claude/worktrees/` (never CodeHydra workspaces or the main checkout) whose HEAD is contained in
  `origin/main`, an `origin/feature/*` branch or a newer `origin` branch of the same item (the branch name without its attempt or
  step suffix), that have no tracked changes (untracked files stay: git refuses their removal and the worktree is listed),
  are not locked and not queued in `./x merge`; the current checkout stays. Branches are kept. Prints `removed <path>
  (<reason>)` and `kept <path>: <reason>` lines. `./x merge BRANCH` runs it after `merged` (lines on stderr).

## Agent helpers (A-agent-tooling, human 2026-10-28, turn-waste)
Code `tools/gate/agenttools.py` and `x`; tests `tools/gate/test_agenttools.py`. They exist so an agent needs one call
instead of a poll loop.
- Run transcript: every gate run (`./x gate`, `./x full`) writes its output lines also to `target/gate-logs/run.log`
  (`x` writes `RUNNING gate <mode>` the moment the command starts, also while it waits for the machine locks; the gate
  truncates it for its own run; a run that ends without verdict line, e.g. killed, gets one from `x`).
- `./x gate wait [--timeout S]`: blocks until the last line of `run.log` is a verdict (`OK gate ...`, `PARTIAL OK
  gate ...`, `FAIL gate ...`), prints it, exit 0 (OK) or 1 (FAIL). After S seconds (default 230, under the 5 minute
  prompt-cache lifetime) it prints `RUNNING gate (still running after Ns; call ./x gate wait again)`, exit 3; no log:
  `error: no gate run in this worktree`, exit 2. Start the gate with `run_in_background`, then wait with this.
- `./x pre`: in `./x env`, `cargo fmt --all --check`, `cargo clippy --workspace --all-targets -- -D warnings` and the
  test build (`cargo nextest run --workspace --no-run`), all three always; logs `target/gate-logs/pre-<stage>.log`;
  one line `OK pre (Ns): fmt, clippy, tests-compile` or `FAIL pre (Ns): <stage>: <first error> (log: ...)`.
- `./x cov-uncovered FILE`: uncovered code regions of FILE (a path suffix) from the profile data of the last coverage
  run (`cargo llvm-cov report --json` on `target/llvm-cov-target`; run `./x gate merge` first): one
  `path:line:col-line:col` per line, source order, at most 40 and a `... N more` line. A region of a generic function
  is covered if any instantiation ran it.
- No `./x commit`: `git commit -F <file>` is enough.
