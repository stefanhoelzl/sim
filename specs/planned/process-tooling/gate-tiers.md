# Feature 3: the gate in tiers
State: done

Status: design and plan, version 3: read twice against the code; the second read found no large finding, so its
fixes need no further read. Milestone:
milestone-process-tooling.md (specs/planned/rebuild/), feature 3, in full (R54): every check of specs/process/README.md "Tiers",
natively, on the rebuilt tree, the root-workspace checks tested on fixtures until the CoreMark milestone creates the
root workspace. Facts: gate-map.md next to this file (cited as "map"). No public API (the gate is process tooling).

## What it changes
`./x gate --tier task|feature|milestone` runs natively, selects what each check covers from the change against a
base, and writes the summary as today (`target/gate-summary.txt`, logs in `target/gate-logs/`; commit, clean or
dirty, pass, fail, or skipped with its reason per check). Checks name no crate, board, runner, or image of legacy;
what they cover comes from per-workspace data. What only legacy uses moves under `legacy/tools/` (R55). The
container image stays as it is, so its tag, the corpus key, stays valid (map 2); only the gate and `./x mutants`
leave it.

```text
 ./x gate --tier T [--base REF] --plan FILE...
   ──► Change (paths since base; per workspace: touched crates and files)
   ──► each check: covers(T, Change) ──► run ──► pass | fail | skipped (with the reason)
   ──► summary and logs
```

## Concepts
- **Workspace:** a Cargo workspace the gate covers: every `Cargo.toml` with a `[workspace]` table under the root,
  except under `legacy/` (R5), any `testdata/` directory (the gate's fixtures), and `target/`. Today `hardware/fw/`;
  from CoreMark the root.
- **Workspace data:** `[workspace.metadata.gate]` in the workspace's own `Cargo.toml`: the platforms to type-check,
  target-only binaries, binaries outside coverage, the layer rules (today's `layers.toml` content), the crate groups
  of `./x mutants`, the perf runners with the crates each can be affected by, the boards with their firmware cases
  and the crates each case exercises (a `boot` flag for the boot set), the generators with their inputs and outputs,
  and the crate whose doctests run the Markdown examples. A workspace describes itself; the gate names none
  (Open/Closed). All of it, the allow-lists included (the binaries outside coverage and the `boot` cases), comes
  from the working tree; every entry added to or removed from an allow-list between the base and the working tree is
  flagged in the summary under "allow-list changes", for the reviewer and the human (R57: this replaces reading the
  allow-lists from the base, FAILED_APPROACHES.md:146, which made a first or moved list count as empty). The data
  comes from the working tree, uncommitted edits included; members and dependencies are read from the manifests
  (no `cargo metadata`), and an unknown key of the data is an error. Workspace-wide paths include `.cargo/`,
  `rust-toolchain.toml`, and `clippy.toml` in any directory above the workspace, since cargo, rustup, and clippy
  search up the tree (test_workspace.py, 520ac7e04). So a change can add a crate, a runner, a case, or an `inputs` entry. The reader replaces
  `crate_groups.py`'s manifest and member functions and `tools/layers/check.py`'s rule loading; the data replaces
  `crate-groups.toml` (its fw groups included), `layers.toml`, `PERF_RUNNERS`, and `l4.CASES` (map 3, 5).
- **The runner and board protocol:** unchanged from today, now stated as what a workspace's runner or board
  implements: a perf runner answers `--list` with its figures and the lockstep column, runs `--workload W --iters N`,
  and is measured in the configurations of `cgprofile.CONFIGS` in the profile its data names (`gate` today); a
  board binary takes `--for`, `--gpio`, and `--stats` and prints the `SIM-GPIO`, `SIM-CORE`, and stats lines `l4`
  reads (map 1). A firmware case is one of three kinds the data names: a load check (today `sim-harness load-elf`),
  a verify run (today Embench's), or an L4 case.
- **Change:** computed once per run from `git diff --name-only <base>..HEAD` plus the worktree's changes (plumbing:
  `diff-index`, `ls-files --others --exclude-standard`). Per workspace: the touched crates (the owner of each changed
  path by the manifests' directories, plus reverse dependents, generalized from `stale_crates`, map 5),
  and all crates when a workspace-wide path changed: its `Cargo.toml`, `Cargo.lock`, `.cargo/`,
  `rust-toolchain.toml`, `clippy.toml`, `deny.toml`, and the repository-wide `tests/**` and `env/**` (today's
  `GLOBAL_PATHS`, gate.py:26, plus `deny.toml`). A crate that reads a file outside its directory declares it in the workspace data
  (`inputs`), so its owner is found. Touched files for coverage: every file of a touched crate (map 7.2). Touched
  docs: the changed `*.md` files. Changed paths to crates is one function, `crates_of(workspace, paths)`: the run's
  `Change` calls it with base..HEAD, `./x mutants` with its own base, and the cleanup of stale instrumented builds with
  the paths that differ between the built tree and the worktree (gate.py:416-424, 517-522); they replace
  `mutants.classify` and `stale_crates`.
- **Base:** `--base REF`, default the merge base of HEAD with `origin/main`; an unknown ref fails before anything
  runs (FAILED_APPROACHES.md:165). At the task tier the merger passes the branch commit the task is rebased onto
  (after the rebase), so the range holds only the task's commits; at the feature tier the feature's start commit;
  the milestone tier checks everything.
- **Check:** one object per row of specs/process/README.md "Tiers": its name, its gate statement number, and
  `covers(tier, change)`, which returns what to run or a skip reason. A new check is one more object (Open/Closed).

## The checks by tier
| Check | Task | Feature | Milestone |
|---|---|---|---|
| build x86-64; type-check the other platforms | all crates; - | all; each workspace's platforms | all |
| unit tests and coverage 100 % | touched crates, their files | all | all |
| property and compile tests | touched crates | all | all |
| tool tests (`tools/**/test_*.py`, `./x test-tools`) | when a tool input changed: `tools/`, `x`, `.config/`, and today's `TOOL_PATHS` (gate.py:29-30: `corpus/build.py`, `bench/build.py`, `.vale.ini`, `styles/`, `clippy.toml`, `deny.toml`) | all | all |
| oracle tests unchanged | each `Oracle tests:` line of `--plan`, and the task's range doesn't change the plan file | each line of `--plan` | each line of the plans the milestone's file lists |
| firmware runs | - | cases whose crates are touched, plus the `boot` cases | all |
| speed (callgrind) | runners whose crates are touched, 2 % | all runners of the touched workspaces, 2 % | all, against the targets |
| cache misses (cachegrind); wall clock A/B | -; - | reported; - | reported; base and HEAD interleaved |
| generated files | generators whose inputs or outputs changed | all | all |
| fmt, clippy, the guideline lints (invariants over the whole tree) | all | all | all |
| crate dependency rules | each workspace | each | each |
| doc examples and links | all links (cheap, and a changed heading breaks links in other files); touched crates' doctests | all | all |
| licenses, duplicates; unused dependencies | when a manifest or lock changed | all | all |
| Vale | touched docs; all switched-on docs when `.vale.ini` or `styles/` changed | as task | all switched-on docs |
| mutation testing (`./x mutants`, review input, not pass or fail) | - | the feature's crates, run by the merger | the whole change |
| comparison with Renode, QEMU, Unicorn (`./x bench`) | - | - | the scenarios the milestone can run |

The plan parser reads only `Oracle tests:` lines outside code spans and code blocks, so an example in a how-to
isn't a line. "Against the targets" at the milestone tier reads the milestone's targets file named in its data
(for CoreMark: specs/planned/rebuild/targets.md's rows), skipped until one exists. The wall clock A/B builds the
base in a temporary worktree of its own (`git worktree add`, its own `target/`, removed after), never in the tree
under test (FAILED_APPROACHES.md:156, 179-180), and interleaves the two binaries' runs.

`--plan` is required at every tier (R58): the task and feature tiers take the feature plan, the milestone tier the
milestone file, whose `Plan:` lines name the feature plans; a missing flag fails "no --plan", and a plan with no
`Oracle tests:` line fails "no oracle tests in PLAN". `./x merge MILESTONE_FILE` (R58) takes the CodeHydra lock
`main-merge` (shared by every workspace on the machine), brings `origin/main` into the branch, runs the milestone
tier on that exact tree, pushes it as a fast-forward, and releases the lock, so `main` cannot move between the gate
and the push; another `./x merge` waits, reporting the holder. A workspace with no crates (the root until CoreMark) gives "skipped: no workspace". When the
corpus is missing, the gate builds it with `./x corpus` (the container, up to 45 minutes, network), as today
(gate.py:377-385).

## Mechanisms
| Concept | Today | After | Removed (task) |
|---|---|---|---|
| what a check covers | every statement runs whole; a docs-only skip flag (map 5) | `covers(tier, change)` per check | the skip flag (1) |
| finding the tool tests | gate.py's statement 2 (gate.py:238-243) | `x`'s `tool_test_argvs`, which `./x test-tools` and the gate's tool-test check share | gate.py's discovery (5) |
| a tool test's extra packages | none (the image had them) | a `test-packages.txt` in a tools directory names them; `x` pins each from `env/python-requirements.lock` and adds `--with name==version` for that directory only (task 7, for `tools/hw`'s pyusb) | - |
| a path's crate | `stale_crates`, `mutants.classify` | `crates_of` | both (4, 6) |
| workspace members and manifests | `crate_groups.py`, `tools/layers/check.py`'s loading | the workspace data reader | both (3) |
| where the gate runs | the container (`gate_code`, `x:557-559`) | natively, cargo through feature 2's settings, `target/native` | `gate_code`'s container path (7) |
| where `./x mutants` runs | the container | natively, `cargo-mutants` of `./x tools` | its container path (6) |
| workspace facts | `crate-groups.toml` (fw groups included), `layers.toml`, `PERF_RUNNERS`, `l4.CASES`, the root nextest props filter | workspace data; nextest config per workspace | the legacy lists (2); the fw groups (3) |
| generators | `./x regs`, `./x docs-gen`, the firmware generator, fixed in gate.py:595-607 | workspace data | the fixed list (2) |
| native tools | the image | `./x tools`: Vale, arm-none-eabi-gcc 15.2 (pinned archive), QEMU and testfloat built from their pinned sources, all once per version into `~/.cache/sim-dev` | `/opt/vale` in the gate's paths (5) |
| the speed baseline | flat `{figure: Ir}` | `{valgrind: <version>, figures: {...}}`; a mismatch fails "recapture"; `./x perf-baseline` natively | the flat format (6) |
| running Python | `python3` | `#!/usr/bin/env -S uv run --no-project --script` on `x`; `./x test-tools` (R51) | `python3` in `x`'s native paths and the gate (1); the container commands keep the image's Python (`x:627-629`, `x:689`) |

The container keeps its Rust and cargo tools for its other users: the corpus build (its embassy suite,
corpus/build.py:321-351), `./x hw` (tools/hw/hw.py:161), and the legacy commands `./x vectors` and `./x bench`. Each
leaves the container when a rebuilt feature first needs it natively; the image changes then.

## Commands
- Stay: `./x gate` (tiers), `./x merge MILESTONE_FILE` (the milestone tier under the merge lock, R58), `./x tools`, `./x cargo`, `./x mutants` (native),
  `./x perf-baseline` (native, new format), `./x corpus`, `./x hw`, `./x env`, `./x perf`.
- New: `./x test-tools [PATH...]`.
- Move with legacy (R55), out of `x`: `./x plan-check`, `./x regs`, `./x docs-gen`, `./x profile` (its `RULES` are
  legacy symbols). `./x vectors` and `./x bench` stay in `x` on the container for legacy until CoreMark.
  `./x perf`'s seccomp profile (`tools/bench/seccomp-perf.json`, x:618) moves to `env/`, since `./x perf` stays.
  `bench/build.py` reads the benchmark matrix from `legacy/tools/bench/matrix.py` until the CoreMark milestone's
  benchmark takes the matrix back into the rebuilt tools (its exit; until then `./x bench` serves legacy only).
- The docs that name moved commands or paths (specs/process/README.md "Commands", the agent files) are rewritten in
  feature 4; the summary and log paths don't change, so `reviewer.md` and `implementer.md` stay valid.

## What moves to `legacy/tools/`
The plan check (`tools/plan/`), the legacy docs checks (symbol check and `docs-symbols.toml`, the `Crates:` line
check, `sim-docs-tests` examples, the `model-api` doc build), `tools/docs/gen.py`, `seams.py`, the `ModelDef` ban,
`regsgen.py`, the firmware generator check, `l4.py`'s cases, `cgprofile.py`'s `RULES`, `perf-baseline.json`'s
figures, `crate-groups.toml`'s groups, `layers.toml`'s entries, the nextest props filter, and `tools/bench/`, each
with its tests (map 4). What stays in `tools/gate/` without legacy data: the coverage verdict, the retry,
`cgprofile.compare`, the docs link, README, and diagram checks, `vale_check`, `invariants.scan`, and `l4`'s verdict
code. The Markdown examples run as doctests of the crate the workspace data names, skipped until one exists.

## Other fixes
- The root gets the rebuild's `clippy.toml` (the coding guidelines' limits, R11), copied from legacy, which
  `hardware/fw/Cargo.toml:14-15` relies on.
- The native gate computes the corpus key itself: `SIM_ENV_IMAGE` from `x`'s `image()` (the tag is a hash of
  `ENV_FILES`, no container needed) and `CORPUS_CACHE` at `~/.cache/sim-dev/cache` (the corpus builder appends `corpus/` itself; corpus/build.py:25,
  628-630). No task of this feature edits a file of `ENV_FILES` (`x:35`): the native tools' entries already exist
  in `env/versions.toml` (14-150), and `./x tools` selects them through `NATIVE_TOOLS` (`x:200`).
- Licenses and unused dependencies run per workspace from its directory (machete on the workspace's member
  directories, so it never scans `legacy/`, which lies under the root workspace's directory); a workspace without `deny.toml` is
  "skipped: no deny.toml" until feature 5 adds the root one (R38).
- No disk check: the human dropped the disk floor (R58); a full disk shows as the failing build's own error.
- The five target triples go into `rust-toolchain.toml`.

## Assumptions about the code
The map (gate-map.md) holds the facts with their lines, and both reads spot-checked them. The ones a mechanism here
rests on: the summary and logs at `target/` (gate.py:17-18); the retry (gate.py:118-139); `stale_crates`
(gate.py:416-436) and `mutants.classify` (mutants.py:64-80) as today's path-to-crate code; `GLOBAL_PATHS` and
`TOOL_PATHS` (gate.py:26, 29-30); the corpus key from `SIM_ENV_IMAGE` (corpus/build.py:559-561, 628-630) and the
image tag from `ENV_FILES` (`x:35`, `x:47-51`); `NATIVE_TOOLS` (`x:200`); the pinned downloads in
`env/versions.toml`; `vale_check(root, files, home, binary)` (docs.py); the runner and board options (cgprofile.py,
l4.py).

## Tasks
- [x] Task 1: frame
- [x] Task 2: legacy out
- [x] Task 3: workspace data
- [x] Task 4: Rust checks
- [x] Task 5: docs and tools
- [x] Task 6: speed, firmware, mutants, generators
- [x] Task 7: native tools and only native
- [x] Task 8: measure

Each task: oracle tests first by the test writer (temporary repositories and fixture workspaces), then the
implementer, the task review, the merge. Task 1 makes the check list a registry: every module under
`tools/gate/checks/` exports its checks, and `gate.py` collects them, so tasks 4, 5, and 6 add modules and never
edit the same file. Each task's tests are files of their own.

| Task | Builds | Files | Waits for |
|---|---|---|---|
| 1 frame | `Change` (paths), base and its validation, the registry, `covers`, `--tier`, `--plan` required, the disk check, the summary; today's checks wrapped unchanged as one module; the `uv` shebang, `./x test-tools` | `tools/gate/gate.py`, `tools/gate/change.py`, `tools/gate/checks/legacy_wrapped.py`, `x`, `tools/gate/test_frame.py` | - |
| 2 legacy out | the moves to `legacy/tools/`; gate.py's and `x`'s imports and commands of them (gate.py:12-15, 351-364, 595-607; `x:33-34`; the `x` commands named in "Commands"); `./x perf`'s seccomp file to `env/` | `tools/plan/`, `tools/docs/`, `tools/bench/`, `tools/gate/{seams,regsgen,l4,cgprofile,docs,invariants}.py` (their legacy parts), `tools/gate/checks/legacy_wrapped.py`, `crate-groups.toml`, `layers.toml`, `.config/nextest.toml`, `x`, `env/seccomp-perf.json`, `legacy/tools/` | 1 |
| 3 workspace data | `[workspace.metadata.gate]`, its reader (allow-lists from the tree, their changes flagged, R57), `crates_of`, `hardware/fw`'s data (its groups from `crate-groups.toml`), per-workspace nextest config, the root `clippy.toml`, the five triples; `crate_groups.py` and `fw_crates` (gate.py:174-185) replaced | `tools/gate/workspace.py`, `tools/gate/change.py`, `tools/gate/crate_groups.py`, `tools/gate/gate.py` (`fw_crates`), `hardware/fw/Cargo.toml`, `hardware/fw/.config/nextest.toml`, `clippy.toml`, `rust-toolchain.toml`, `tools/gate/test_workspace.py` | 2 |
| 4 Rust checks | build, type-check, unit tests and coverage, property and compile tests, fmt, clippy, the guideline lints (invariants over the whole tree, its paths from workspace data), dependency rules, licenses, duplicates, unused dependencies, doctests; the stale-build cleanup through `crates_of` | `tools/gate/checks/rust.py`, `tools/gate/checks/legacy_wrapped.py` (the statements it replaces), `tools/gate/workspace.py` (the `target` key), `tools/layers/check.py`, `tools/gate/invariants.py`, `tools/gate/testdata/`, `tools/gate/test_rust_checks.py` | 3 |
| 5 docs and tools | links, README, diagrams, Vale natively (`NATIVE_TOOLS` gets Vale), the tool tests, the oracle check | `tools/gate/checks/docs.py`, `tools/gate/docs.py` (generic part), `tools/gate/oracle.py`, `x` (`NATIVE_TOOLS`), `tools/gate/test_docs_checks.py`, `tools/gate/test_oracle.py` | 2 |
| 6 speed, firmware, mutants, generators | perf runners, the baseline with its valgrind version, cachegrind, wall clock A/B, the three firmware case kinds, the corpus key, generators, `./x mutants` natively through `crates_of` | `tools/gate/checks/speed.py`, `tools/gate/checks/legacy_wrapped.py` (the statements it replaces), `tools/gate/checks/firmware.py`, `tools/gate/checks/generated.py`, `tools/gate/cgprofile.py`, `tools/gate/l4.py`, `tools/gate/mutants.py`, `x` (`./x mutants`, `./x perf-baseline`), `tools/gate/test_speed_firmware.py` | 3 |
| 7 native tools and only native | arm-none-eabi-gcc, QEMU, testfloat in `./x tools` (`NATIVE_TOOLS` and the builds of QEMU and testfloat); `gate_code`'s container path and `checks/legacy_wrapped.py` removed; `./x merge` on the milestone tier; every host tool test passes (test_invariants, test_vale (test_docs_api moved with legacy in task 2)) | `x`, `tools/gate/gate.py`, `tools/gate/test_merge.py`, `tools/gate/test_invariants.py`, `tools/gate/test_vale.py` | 4, 5, 6 |
| 8 measure | the gate's time per tier on the rebuilt tree | `specs/planned/process-tooling/measurements.md` | 7 |

Until task 7, `./x gate` still runs in the container, which has neither `uv` nor `~/.cache/sim-dev`, so the new
native checks (tool tests, Vale) fail there: between tasks 5 and 7 a task's gate is the tool tests run natively
(`./x test-tools`), as in feature 2, and task 7 ends the interim.

The oracle tests of each task, for the gate's oracle check (written by the lead; updated with each test
writer's correction):

Oracle tests: ac1a8bbf1 tools/gate/test_frame.py tools/gate/testdata/frame
Oracle tests: 85d3d812d tools/gate/test_legacy_out.py
Oracle tests: bb43c3636 tools/gate/test_workspace.py tools/gate/testdata/workspace
Oracle tests: 44dee0ef2 tools/gate/test_rust_checks.py tools/gate/testdata/rust-checks
Oracle tests: 85d3d812d tools/gate/test_docs_checks.py tools/gate/test_oracle.py
Oracle tests: ac1a8bbf1 tools/gate/test_speed_firmware.py tools/gate/test_generated.py tools/gate/testdata/speed-firmware
Oracle tests: ac1a8bbf1 tools/gate/test_native_tools.py

Order: 1, then 2; then 3 and 5 at once; then 4 and 6 at once (5 may still run); then 7, then 8. Tasks 2 and 5 meet
only in `x` at different functions (the commands it drops, `NATIVE_TOOLS`); the second to merge rebases.

## Decisions
- GQ1 (human yes, R55): the legacy-only tools move to `legacy/tools/`, deleted with the code they serve.
- GQ2 (human yes, R55): the disk floor is 40 GB, revised from task 8's measurement; dropped by R58.
- R56 (human): arm-none-eabi-gcc 15.2, QEMU, and testfloat run natively from this feature on, installed and built by
  `./x tools`; the container image stays unchanged.
