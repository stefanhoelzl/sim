# Feature 2: the scoped gate
Status: design note; the human agreed the check groups and one `tools/gate/scope.toml` for every skip list
(2026-12-09). Built, after its design read and its diff read. Milestone: [ci](README.md), feature 2. No public API: the gate is
process tooling.

`./x gate` and `./x check` skip each whole check that the change against `main` can't reach, and `./x gate --full`
runs every check, as `./x gate` does today. The speed check is skipped on a host with another CPU model. The unit is a
whole check, never a part of one: [the measurement](scoping-measurement.md) found that a change to a root crate
reaches at least 6 of its 9 crates, which run 99 % of the unit tests.

```text
 git merge-base main HEAD ──► change: paths (diff to the working tree + untracked)
                                 │
 per check group: skip list ─────┤ every path on the list? ──► skipped: "no change reaches it"
                                 └ otherwise ─────────────────► runs
 speed: host CPU != numbers.toml cpu ──► skipped: "other host"
```

## The change
`tools/gate/change.py`, `paths(base)`: the paths of `git diff --name-only --no-renames <base>` (the working tree
against the base, uncommitted edits and deletions included; `--no-renames` lists both names of a moved file, so a move
out of `crates/` still reaches the root workspace) and of `git ls-files --others --exclude-standard`. The base is
`git merge-base main HEAD`. Without a ref `main`, or with `--full`, there is no change, and every check runs; the
summary says which. `./x mutants` keeps its own diff: it needs the unified patch per workspace against the user's
`--base` for `--in-diff` (`tools/gate/mutants.py:178`), another concept than the paths of a change.

## Check groups and skip lists
A group runs unless every changed path matches its skip list. A glob matches with `PurePosixPath.full_match`, whose
`*` stays within one path segment and `**` spans segments, so `*.md` is only a top-level file; `fnmatch` is not used,
since its `*` crosses `/`. A path that no list names runs every group: the lists name what is known not to reach,
never what is known to reach.

| Group | Checks | Skip list |
|---|---|---|
| a workspace | fmt, clippy, the test classes, bench, doctests, coverage, deny, machete (the check: fmt, clippy, tests) | `[workspace."<dir>"]` |
| speed | the speed check | `[workspace."."]`'s: it runs with the root workspace's checks |
| tool tests | `./x test-tools` | `[tool-tests]` |
| capture boards | `./x board build <board>` for each board of `hardware/boards/`, a check per board | `[board]` |
| docs | links, Vale | none: always, on the whole tree |

Every list is in one file, `tools/gate/scope.toml`, a table per group, each a `skip` list of globs (the human,
2026-12-09): one place and one format for a reviewer. A workspace the gate discovers without a table there, or a
table naming no workspace, is an error. Without a `[board]` table every change reaches the capture boards. `[workspace."."]` is the workspace whose directory is the root
(`ws.dir == ""`, `tools/gate/workspace.py:70`). The docs group has no table, since it always runs. `tools/gate/scope.py`
reads the file from the working tree, never from the base (FAILED_APPROACHES.md, "Suppressions and allow-lists": a
list read from a base counted as empty when first added), and decides. First lists, each checked against the
measurement's misses:
- `[workspace."."]`: `specs/**`, `legacy/**`, `hardware/**`, `.claude/**`, `.github/**`, `styles/**`, `.vale.ini`,
  the top-level `*.md`, `corpus/**`, `tools/hw/**`, `tools/corpus/**`, `tools/*/test_*.py`,
  `tools/bench/reference.py`, `tools/bench/sims/**`, `tools/bench/unicorn/**`, `tools/bench/peripherals/**`,
  `bench/reference/**` (the speed check reads `reference.json` only for its realtime line, no verdict,
  `tools/bench/bench.py:219-225`), `env/Containerfile`, `env/seccomp-perf.json`. Not skipped: `tools/bench/build.py`,
  `tools/tool/**` (the Arm GCC, mold), `tools/linker/**`, `sources/manifest.toml` (the benchmark sources),
  `bench/firmware/**`, `tests/**`.
- `[workspace."hardware/fw"]`: the root list without `hardware/**`, plus `bench/**` and `tools/bench/**`; never its own
  directory (`tests/cover.rs` through `#[path]`, `README.md` as crate docs) or `crates/**` (path dependencies,
  `hardware/fw/Cargo.toml:108`, `:110`).
- `[tool-tests]`: `specs/**`, `legacy/**`, `.claude/**`, `.github/**`, `styles/**`, `.vale.ini`, the top-level `*.md`,
  `crates/**` and `hardware/fw/**` but their `Cargo.toml` files and the `coverage-exempt-files` they name
  (`test_mutants.py:80`, `:89`, `:119` load every workspace, which reads each manifest and checks that each exempt file
  exists, `tools/gate/workspace.py:202-203`), `tests/vectors/**`. Not skipped: `bench/**` (`expected.txt`, `reference.json`), `corpus/build.py`, `env/**`.
- `[board]`: `specs/**`, `legacy/**`, `crates/**`, `hardware/fw/**`, `tests/**`, `bench/**`, `corpus/**`,
  `tools/bench/**`, `tools/corpus/**`, `tools/hw/**`, `tools/vectors/**`, `tools/memcheck/**`, `tools/*/test_*.py`,
  `env/Containerfile`, `env/seccomp-perf.json`, `.claude/**`, `.github/**`, `styles/**`, `.vale.ini`, the top-level
  `*.md`. Not skipped: `hardware/boards/**` (the boards' library and each board's data, its checked-in pin assignment
  and IBIS file with them), `x`, which runs the build, and `env/versions.toml` and `tools/tool/**`, which pin and
  install the build's KiCad and each board's downloads. The fw workspace's and the tool tests' lists name
  `hardware/boards/**`.

## The capture boards' builds
`gate.board_checks()` gives a check `board <name>` for each directory of `hardware/boards/` with a `src/target.py`:
`./x board build <name>`, every step of the board. The check is strict on every host: no host condition skips it, and
a build that fails or can't run fails the gate. So each input comes with the checkout or from a pin: KiCad, with its
ngspice and its libraries, from the tool module `tools/tool/kicad.py`; a board's downloads from `env/versions.toml`
through `tools/tool/fetch.py`; the Python packages from the library's `uv.lock`; and what no script can fetch, the
target's IBIS file, checked in with the board.

The `[tool-tests]` table holds plain globs; its two exceptions, every `Cargo.toml` and each workspace's
`coverage-exempt-files`, are derived in `scope.py` from the manifests, since a glob can't say "but" and a copied list
would drift (the human, 2026-12-09, diff read).

## The speed check on a foreign host
`speed.host_skip()` compares `common.cpuinfo()["model name"]` (`tools/bench/bench.py:132`) with the `cpu` of
`bench/numbers.toml`'s `[tools]`; another CPU model gives the reason "other host (<cpu>)", so a hosted runner needs no
valgrind. A `numbers.toml` that can't be parsed gives no reason: the check runs and fails "write it anew". The same CPU
with another `rustc`, valgrind, or C library fails with "write it anew", as today (`tools/gate/speed.py:57-58`).

## One skip mechanism
A check is never asked to skip itself; its function returns `(ok, detail)` as today (`tools/gate/gate.py:311-315`).
`all_checks` asks before adding a check: `scope.runs(group, paths)` for every group, and `speed.host_skip()` for the
speed check. A check it doesn't add becomes a `(name, reason)` skip entry, and `main` writes those lines. So both kinds
of skip meet in one place and one line format.

## The summary
A skipped check is a line `<name> skip 0 s  <reason>`; the last line counts them (`gate pass 41 s, 9 skipped`). The
first lines add the base: `base 1311974b7 (merge-base with main)` or `base none (--full)`. `gate.py`'s argument
becomes `gate|check [--full]`; today's `full` parameter, which tells the gate from the check (`gate.py:216`,
`:264`), is renamed `kind`.

## Tests that decide done
Tool tests, in `tools/gate/test_scope.py`, of the pure decision `runs(group, paths)`:
- each miss of the measurement runs its group: `hardware/fw/tests/cover.rs`, `hardware/fw/README.md`, and
  `hardware/fw/protocol/fw-protocol/README.md` the fw workspace; `crates/sim/src/lib.rs` the fw workspace too;
  `crates/sim-test-support/README.md` both workspaces; `crates/sim-test-support/src/watchdog/abort.rs` the tool tests; `tools/bench/build.py`, `tools/tool/arm_gcc.py`,
  `sources/manifest.toml`, and `tools/linker/cc-mold` the root workspace; `crates/sim/Cargo.toml`,
  `bench/firmware/coremark/expected.txt`, and `bench/reference/reference.json` the tool tests;
- a path on no list runs every group; an empty change runs only the docs group; a change of only `specs/**` runs only
  the docs group;
- no ref `main` and `--full` run every group;
- the speed check: another CPU skips before measuring; the same CPU with another `rustc` fails; an unparsable
  `numbers.toml` runs and fails.
Tool tests of `change.paths` on a scratch git repository under `target/`: an uncommitted edit, an untracked file, a
deletion, and a move out of `crates/` (both names listed). Tool tests of `scope.toml`: a discovered workspace without a
table and a table naming no workspace are each an error.
`./x gate` passes on this feature's tree, `./x gate --full` too, and `./x check` skips on a docs-only change.

## Docs
In this commit: the process README's gate section (`specs/process/README.md:109-119`: no longer "takes no arguments";
scoped, `--full`, skipped lines), `specs/architecture/testing.md` where it describes the gate's runs, the reviewer's
diff read ("every check passed or was skipped with its reason", `.claude/agents/reviewer.md:53`), and `AGENTS.md`'s
commands (`./x gate --full`).

## Risks
- A skip list can name a path that does reach its check; the full gate on the pull request is the backstop, and each
  list entry needs a reason a reviewer can check.
