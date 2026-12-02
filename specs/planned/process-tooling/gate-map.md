# Gate map: today's `./x gate` against the tiers (input to feature 3)

Status: fact map for the feature 3 design, read on `re-write` at 95ff32244. Not a design. Tiers: the table of
process.md section 8 (the draft, deleted in feature 4; its tiers are in specs/process/README.md "Tiers"). "G" is `tools/gate/gate.py`.

## 1. The statements today
`./x gate` runs G in the container (`x:557-559`, `python3 -I`, `SIM_ENV_IMAGE` set); every stage runs, logs go to
`target/gate-logs/NN-name.log`, the summary to `target/gate-summary.txt` (G:17-18, G:665-702). Each command has a
2 h limit (G:20, G:50-60). Nextest limits: unit 10 s, terminated (`.config/nextest.toml:8-9`); props and compile
60 s x 3 (`:28-29`, `:87-88`). A run that failed only on time limits reruns those tests once, one thread, by name; a
wrong result never retries (G:118-139); used by statements 2 and 4 only.

| # | What it runs (G lines) | Inputs | Other limits | Tier (process.md s8) |
|---|---|---|---|---|
| 1 | `cargo build --workspace --all-targets`; `cargo clippy --target T -p <product crates> --lib --bins` for 5 triples (G:22-23, G:235-246); fw host and target builds | root `Cargo.toml`; `tools/layers/layers.toml` minus `harness_only` (G:228-232) | - | build x86-64: all tiers; type-check: feature, milestone |
| 2 | nextest `props` and `compile` profiles, workspace (G:266-276); fw classes (G:257-263); every `tools/**/test_*.py` dir by `unittest discover` (G:251-254); nextest config check (G:101-115) | `.config/nextest.toml` filters (`:34-90`, name legacy binaries); `crate-groups.toml` | retry | property/compile: touched crates (task), all; tool tests: not in the table |
| 3 | build corpus if missing (`corpus/build.py`, G:377-385); manifest rule (G:292-301); every ELF through `sim-harness load-elf` (G:335-348); Embench verify on `u585-cpu-only` (G:351-364); `l4.CASES` on `u585-full`, `armcm33` (G:367-374) | corpus cache dirs keyed by `SIM_ENV_IMAGE` (`corpus/build.py:559-561`, `:628-630`); `corpus/suites.toml`; `tools/gate/l4.py:57-91` | corpus cmd 2 h (`corpus/build.py:29`); L4 pins 60 s (`l4.py:288`), budgets per case | feature: touched images + boot set; milestone: all |
| 4 | `cargo llvm-cov nextest --workspace --no-clean -E <unit filter>`, 100 % regions per listed file, uncovered regions printed (G:487-556); fw host crates (G:497-510) | `cargo metadata`, worktree tree id, `target/llvm-cov-target/gate-built-tree` (G:513-534) | retry | unit tests: touched crates (task), all; coverage: touched files (task), all |
| 5 | callgrind on `perf_runner` (sim-engine) and `machine_perf_runner` (sim-board-stm32u585), profile `gate`, Ir per iteration from N=10 and 40, +2 % fails (`cgprofile.py:24-41`, `:277-333`; G:561-573) | `tools/gate/perf-baseline.json` (flat `{figure: Ir}`, no tool version, `cgprofile.py:341-351`) | build 2 h, run 1 h (`cgprofile.py:36`) | task: affected rows 2 %; feature: feature's workloads 2 %; milestone: targets. Cachegrind and wall clock A/B: new |
| 6 | `./x regs` script (`regsgen.py:5-32`), `legacy`-era firmware generator `--check` (G:595-602), `tools/docs/gen.py --check` (G:605-607); drift = `git status --porcelain` on outputs (G:578-584) | SVD under `/sources`, `crates/sim-periph-stm32`, `crates/sim-machine/tests/*` | - | when a generator's input changed (task); feature, milestone |
| 7 | `cargo fmt --check`, `cargo clippy --workspace --all-targets -D warnings`, fw fmt and clippy (G:612-620); `invariants.check` (`invariants.py:705-765`); `seams.check` (`seams.py:31-149`) | `.rs` under `crates`, `hardware/fw` (`invariants.py:708`); hard-coded legacy seam users (`seams.py:35-87`) | - | all tiers |
| 8 | `tools/layers/check.py` (G:623-624): edges, harness-only, `forbid(unsafe_code)`, `__private` users (`check.py:40-72`) | root `cargo metadata`, `layers.toml` | - | all tiers |
| 9 | `cargo doc` of group `model-api` with `-D missing_docs,broken_intra_doc_links` (`docs.py:774-840`); `cargo test --workspace --doc`, fw host doctests; `docs_check` (G:639-644, `docs.py:744-760`) | `crate-groups.toml`, `.vale.ini` switch, `Cargo.lock`, `layers.toml`, `docs-symbols.toml`, `crates/**/*.rs` | - | touched docs (task); feature, milestone |
| 10 | `cargo deny check licenses bans`, root and fw (G:627-629) | root `deny.toml` (missing), `hardware/fw/deny.toml` | - | when `Cargo.toml` changed (task); feature, milestone |
| 11 | `cargo machete --skip-target-dir` from the root (G:632-634) | every manifest below the root, `legacy/` included | - | as 10 |
| 12 | Vale on the switched-on docs files (G:647-648, `docs.py:853-950`) | `.vale.ini` sections (`:25-72`), `styles/`, `/opt/vale` | 600 s (`docs.py:847`) | touched docs (task, feature); all (milestone) |

Not in G today: the oracle-tests check, the disk-full message, cachegrind, wall clock A/B, mutation testing (a separate
`./x mutants`, `x:641-648`, `mutants.py:40-41`: 3x test time, 30 min cap), `./x bench`.

## 2. Container dependencies
| Dependency | Where the code needs it | In the image | Native on this host |
|---|---|---|---|
| Vale 3.26.0 + Google style + dictionaries | `docs.py:842-843` (`VALE_HOME = "/opt/vale"`), `test_vale.py:72,97` | `env/Containerfile:96-102` | no `vale` on PATH; archives in `~/.cache/sim-dev/dl/vale-3.26.0`, `vale-google-0.6.3`; not in `NATIVE_TOOLS` (`x:200`) |
| valgrind (callgrind) | `cgprofile.py:354-358` | Debian trixie apt (`Containerfile:12`), version not checked | `/usr/bin/valgrind` 3.22.0 |
| arm-none-eabi-gcc 15.2 | `corpus/build.py:431,567`; `bench/build.py:120,154-156,187`; legacy firmware generator `BIN = "/opt/arm-gnu-toolchain/bin/arm-none-eabi-"` (`legacy/crates/sim-machine/tests/firmware.py:17`); `tools/hw/hw.py:362` (nm) | `Containerfile:36-38` | `/usr/bin/arm-none-eabi-gcc` 13.2.1 (not the pin); 15.2 archive in `dl/arm-gnu-toolchain-15.2.rel1` |
| Zephyr SDK, cmsis-toolbox (`cbuild`), Python venv | corpus builds (`corpus/build.py:567`) | `Containerfile:41-55` | `cbuild` absent; archives in `dl/` |
| QEMU 11.1.2 (`qemu-system-arm`) | L1 oracle `legacy/crates/sim-harness/src/l1/qemu.rs:1,336`; `tools/bench/bench.py:62,961` | built from source, `Containerfile:58-61` at 95ff32244; the image has none since c40a5e6fa, and `./x tools`' native build is the only QEMU | absent; source in `dl/qemu-src-11.1.2` |
| Berkeley TestFloat `testfloat_gen` | `legacy/crates/sim-isa-thumb/tests/thumb/props/testfloat.rs:211` (a props test) | `Containerfile:82-87` | absent; sources in `dl/berkeley-*-3e` |
| Renode 1.17.0 | `tools/bench/bench.py:437,962` | `Containerfile:69-72` | absent; archive in `dl/renode-portable-1.17.0` |
| Unicorn C library | `oracle-unicorn` (legacy) | built by the crate's cmake | `~/.cache/sim-dev/native/unicorn` (`./x tools`, `x:258-370`) |
| cargo tools (nextest, llvm-cov, mutants, machete, deny, mold) | G throughout; `mutants.py:32` | `Containerfile:24-33,75-77,89-91` | `~/.cache/sim-dev/bin/` has all six + `ld.mold`, not on PATH; `cargo-deny` also in `~/.cargo/bin` |
| sccache | `RUSTC_WRAPPER=sccache` (`Containerfile:113`) | yes | absent (R50: none natively) |
| linux-perf | `./x perf`, `./x bench` (`x:618-638`) | `Containerfile:64` | `/usr/bin/perf` |
| picotool, libusb | `./x hw` (`Containerfile:106-111`) | yes | absent (stays in the `./x hw` container) |
| `/sources` (read-only mount) | `regsgen.py:5` SVD path | mount `x:141-142` | `~/.cache/sim-dev/sources/` (SVD under `keil-stm32u5xx-dfp-3.2.0-extract/`) |
| `/cache` (corpus, bench, cmsis packs) | `corpus/build.py:25`, `bench/build.py:27` (`CORPUS_CACHE` overrides); `CMSIS_PACK_ROOT=/cache/cmsis-packs` (`Containerfile:55`) | mount `x:140` | `~/.cache/sim-dev/cache/` (34 corpus entries, keyed by the image tag) |
| `/target`, `CARGO_HOME=/cache/cargo` | `x:44,154` | yes | native target `target/native` (`.cargo/config.toml:1-2`); G uses `CARGO_TARGET_DIR` or `ROOT/target` (G:19), which disagrees with it |
| `SIM_ENV_IMAGE` | G:282, `corpus/build.py:628-630`, `bench/build.py:166-168` | set by `x:559` | none natively: the corpus key needs a replacement |
| rust-std of 5 triples | G:22-23 | `env/versions.toml:9-11` | `rust-toolchain.toml:4` lists only `thumbv8m.main-none-eabihf`; installed here: `aarch64-apple-darwin`, `x86_64-pc-windows-msvc` |
| Python 3 | G, `x:1` (`#!/usr/bin/env python3`) | venv | `uv` at `~/.local/bin/uv`; R51 asks for a `uv` shebang |
| Playwright | `fetch-source` skill | not in the image | `~/.cache/sim-dev/tools/playwright` |

## 3. Paths that name the pre-legacy layout
No root `Cargo.toml`, `Cargo.lock`, `clippy.toml`, `deny.toml`, `crates/`, or `docs/` exists; they are under
`legacy/`.

| Site | What it names |
|---|---|
| G:26 `GLOBAL_PATHS`, G:243, 272-275, 391, 525, 616, 629, 634 | root `Cargo.toml`/`Cargo.lock`, `cargo ... --workspace` at the root |
| G:228-232, `docs.py:22,677-687`, `tools/layers/check.py:65-67` | `layers.toml` with the legacy crates |
| G:343, 358, 369-370 | `sim-harness load-elf`, `sim-board-stm32u585`, `sim-board-armcm33` |
| G:595-596 | `crates/sim-machine/tests/firmware.py` and its dirs |
| `cgprofile.py:39-41` and the figures of `perf-baseline.json` | `sim-engine`, `sim-board-stm32u585` runners, profile `gate` (`legacy/Cargo.toml:139-153`) |
| `regsgen.py:5-25` | `crates/sim-periph-stm32`, `sim-svd`, board stubs |
| `docs.py:23,29-43,751` | `Cargo.lock`, `crates/*/...` docs globs, `crates/sim-docs-tests`, `crates/**/*.rs` |
| `invariants.py:81,705-765` | `crates/`, root and `crates/*/Cargo.toml`, `crates/sim-periph/src/model/mod.rs`, model crates' `clippy.toml` |
| `seams.py:35-87` | legacy test and source files |
| `tools/docs/gen.py:43-46,131` | inventory, specs, `u585-hardware`, `crates/*/Cargo.toml` |
| `crate-groups.toml:14-45` | every legacy crate group |
| `.config/nextest.toml:34-81` | legacy binary ids |
| `.vale.ini:25,47,59-67` | `docs/`, `crates/*` sections |
| `x:13`, `x:668` | `./x regs` paths in the usage; `./x tools` reads `legacy/Cargo.lock` |
| `hardware/fw/Cargo.toml:14-15` | the root `Cargo.toml` lints and root `clippy.toml` limits, which no longer exist at the root |

Tool tests on the host (run here, `uv run --no-project python -B -m unittest`):

| Module | Result | Cause |
|---|---|---|
| `test_vale` | 15 of 20 fail | no `vale` on PATH, no `/opt/vale` (`test_vale.py:72,97`) |
| `test_invariants` | 6 of 45 error | `LintSettingsTest` reads live `Cargo.toml`, `clippy.toml`, `deny.toml`, `crates/*/clippy.toml` (`test_invariants.py:409-507`): moved paths, not the container |
| `test_firmware` | 1 error | loads `crates/sim-machine/tests/firmware.py` (`test_firmware.py:8`) |
| `test_bench` | 1 of 88 error | `test_gate_kernels_are_kernels_with_workloads` reads `crates/sim-board-stm32u585/tests/firmware/gen_perf.py` (`test_bench.py:547-553`) |
| `test_mutants` (not run: builds) | fails per the brief | `cargo-mutants` not on PATH (`test_mutants.py:393,644`), real run on `testdata/rustfx/`; G129 compares the image's pin (`:636-645`) |
| `test_docs_api` (not run: builds) | fails per the brief | reads root `Cargo.toml` (`test_docs_api.py:187`), `cargo test --doc` on `crates/` (`:302-310`) |

So 23 of the 37 failures are pinned here; the rest are in the two unrun modules. Fixture-based, unaffected by the
layout: `test_gate` (temporary repos, `test_gate.py:16`), `test_docs`, `test_cgprofile`, `test_l4`, `test_merge`,
`test_native*`, `test_seams`, `tools/layers/test_check.py`, `tools/plan/test_plancheck.py`, `tools/docs/test_gen.py`,
`tools/hw/test_hw.py`. Statement 2 runs all of them (G:251-254), `tools/hw` included.

## 4. What only legacy needs
- The plan check: `tools/plan/plancheck.py` (Part, `Files:`, `Removes:`, `DV` deviations), `x:682-683`; milestone
  says it goes (`milestone-process-tooling.md:73`).
- Docs checks bound to legacy: the symbol check and `docs-symbols.toml` (`docs.py:573-665`, words from
  `crates/**/*.rs`); the `Crates:` line check against `layers.toml` (`docs.py:519-571`); the example check through
  `crates/sim-docs-tests` (`docs.py:39-43,429-466`); the API doc build of `model-api` (`docs.py:774-840`); the
  `crates/*/spec` README roots (`docs.py:33`); `tools/docs/gen.py` (CLI pages, hardware matrix).
- Legacy model checks: `seams.py` (hidden seams of `sim-machine`), the `ModelDef` ban of `invariants.py:705-765`,
  `regsgen.py`, the firmware generator check (G:595-602), `l4.py` cases and boards, `cgprofile.py` `RULES` buckets
  (`:44-80`, legacy symbols) and `PERF_RUNNERS`, `perf-baseline.json` figures, `crate-groups.toml` groups,
  `layers.toml` entries, the nextest props filter.

## 5. Reuse
| Fits the tiers as is | Needs a rewrite |
|---|---|
| `nextest_with_retry`, `junit_outcomes` (G:76-139) | `STATEMENTS` and `main` (G:655-702): one list, one skip flag |
| `commands`, `run`, `checked`, `combine`, `joined`, `summary_text` (G:46-159, 681-686) | `build`, `tests`, `coverage`, `lints`: hard `--workspace` at the root |
| `coverage_verdict`, `below_full_coverage`, `uncovered` (G:456-556): filter by touched files is a dict filter | `root_coverage`'s whole-workspace run; `stale_crates` assumes crate dirs |
| `stale_crates` (G:416-436): path -> owning crate + dependents, `GLOBAL_PATHS` | `firmware` (fixed `l4.CASES`, legacy boards) |
| `cgprofile.compare`, `counted`, `write_baseline`, `parse_callgrind` (`:85-351`) | baseline format: add the valgrind version; runner list |
| `docs.py` link, README, diagram checks, Vale ini parsing and `vale_check(root, files, home, binary)` (takes a file list and a home) | `VALE_HOME` default, `vale_files` (all switched-on files) |
| `invariants.scan`, `seams.findings` (pure over texts) | their `inputs`/`check` path lists |
| `crate_groups.workspace_members`, `nextest_profiles`, `unit_filter` | `crate-groups.toml` contents |
| `mutants.classify` (`:64-80`): `.rs` path -> crate -> group; `item_diffs` from the merge base (`:439-449`) | - |
| `x` `merge` (`x:562-609`), `cargo_code`, scope and `polite_*` (`x:86-118,372-444`) | `gate_code` (`x:557-559`): container |

Skip rule today: a tree whose diff from `origin/main` (plus untracked files, G:212-217) is only `*.md` and `ops/`,
and no path of `TOOL_PATHS` (G:29-30), skips 1-5, 8, 10, 11 and runs 6, 7, 9, 12 (G:220-223, 655-658; 7 never skips
because Markdown reaches rustc by `include_str!`, G:653-654). Tested in `test_gate.py:144`. In the tiers it becomes
"touched docs" for 9 and 12 at task level; `ops/` moves to `specs/backlog/` in feature 5 (`milestone:29`).

"Touched" today: only two places compute it, both from paths: `stale_crates` (built tree vs worktree tree, for the
instrumented cache, G:416-436) and `mutants.classify` (diff from the merge base of `--base`). Nothing selects
tests, coverage files, or docs by a change; every statement runs whole.

## 6. The firmware workspace `hardware/fw/`
Six members (`hardware/fw/Cargo.toml:6-7`); G runs it in its directory with `CARGO_TARGET_DIR=TARGET/fw` (G:169-171);
binaries from `crate-groups.toml:70-76` (G:174-207).

| # | In `hardware/fw` |
|---|---|
| 1 | host crates and `fw-host-cli` build on the host, `fw`, `fw-target-test` for `thumbv8m.main-none-eabihf` (G:245-246) |
| 2 | props and compile classes over the host crates, `--no-tests=fail` (G:41, 257-263); `hardware/fw/.config/nextest.toml` |
| 4 | host crates under llvm-cov, full clean every run (G:497-510) |
| 7 | fmt, clippy host and target (G:617-619); invariants scan `hardware/fw` (`invariants.py:706-708`) |
| 9 | host doctests (G:643); links and invariant entries of `hardware/fw/**/*.md` (`docs.py:26`) |
| 10 | `cargo deny` with `hardware/fw/deny.toml` (G:629) |
| 11 | from the root's machete run (G:632-634) |
| 12 | `.vale.ini:72` section |
| mutants | groups `fw-protocol`, `fw-core`, `fw-host` (`crate-groups.toml:54-67`) |

Not run there: 3, 5, 6, 8. Its clippy limits come from a root `clippy.toml` that is now `legacy/clippy.toml`
(`hardware/fw/Cargo.toml:14-15`).

## 7. Open questions for the designer
1. "Touched crates" with no root workspace: per Cargo workspace (`hardware/fw` today, the root from CoreMark), by
   `stale_crates`-style path ownership plus reverse dependents, or by `cargo metadata` of each workspace? Against
   which base: `origin/main`, the merge base, or the task's start commit?
2. "Touched files" for coverage: the changed `.rs` files only, or every file of a touched crate (a change can uncover
   a region elsewhere)?
3. The `Oracle tests:` lines: in the plan file `specs/planned/<milestone>/<feature>.md` (`process-howto.md:13-18`),
   as `<commit> <path> ...`; how the gate finds the current plan and task, and how it detects "the task changed the
   plan file" (`process-howto.md:56-58`).
4. The tier selection: a flag of `./x gate`, or inferred; which tier `./x merge` runs (`x:562-609` calls the one gate).
5. The speed baseline natively: host valgrind 3.22.0 vs the image's; where the version is recorded (the flat JSON has
   no field, `cgprofile.py:349`); "rows a task can affect" needs a map from files to workloads; no runner exists until
   CoreMark, so statement 5 is fixtures-only for now.
6. The corpus key without `SIM_ENV_IMAGE` (`corpus/build.py:559-561`): the image tag stays the key (the container
   still builds the corpus) or a hash of the toolchain pins; `CORPUS_CACHE` for native runs; "images that use what the
   feature touched" needs a map from images to crates (today a fixed `l4.CASES`).
7. Native Vale, QEMU, Renode, testfloat: added to `./x tools` (Vale is a static binary; QEMU and testfloat need a
   build), or run from the container; host arm-none-eabi-gcc is 13.2.1, not the 15.2 pin.
8. The target directory: G's `ROOT/target` (G:19) vs native `target/native` (`.cargo/config.toml:2`); llvm-cov's
   `llvm-cov-target` and nextest's JUnit path (G:94-98) follow it.
9. Statement 10 and 11 without root files: `cargo machete` from the root reads `legacy/` (R5 puts it outside the
   gate); no root `deny.toml` until feature 5 (`milestone:92`).
10. The five triples in `rust-toolchain.toml` (milestone feature 3, `milestone:59`); only two are installed here.
11. Disk full: no check exists today (no `statvfs` or `ENOSPC` handling in `tools/` or `x`); where the threshold comes
    from.
12. The tool tests: a `./x` command (R51), and whether statement 2 still runs them on every non-docs tree.
