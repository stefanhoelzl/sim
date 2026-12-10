# Feature 1: tool modules and stage modules
Status: built (feature 1 of [ci](README.md)), after its design read and its diff read; the human agreed the stage table, `cc-mold` through the mold module,
and the deletion of TestFloat (2026-12-09). Milestone: [ci](README.md), feature 1. No public API: `x` and `tools/`
are process tooling.

Each pinned tool becomes a module that installs it on first use, every `x` command becomes a stage module that uses
only those, and `x` becomes a table from command to stage. `./x tools` and the systemd scope go.

```text
 ./x CMD ARGS ──► x: COMMANDS[CMD] ──► uv run <stage>.py CMD ARGS
                                          │      (terminal: exec; otherwise: own group, killed on a signal)
                                          ▼
                                    tools/tool/<name>.py: path() ──► <cache>/sim-dev/...
                                                          env()
                                          ▲
                                    tools/tool/fetch.py: download, sha256, cache layout
                                          ▲
                                    env/fetch.py (the image build)
```

## Tool modules
- `tools/tool/fetch.py`: `fetch(name) -> path`, the one download of a `[[download]]` of `env/versions.toml` into
  `~/.cache/sim-dev/dl/<name>-<version>/<file>`, sha256-checked, written by rename; today's `env/fetch.py:21-38` and
  `checked_download` (`x:222-232`) in one. `env/fetch.py` keeps its command line and imports it by inserting
  `tools/tool` into `sys.path` (which works under `-I`, `x:72`); `tools/tool/fetch.py` joins `ENV_FILES` (`x:48`),
  so the image tag covers it and changes once.
- `tools/tool/<name>.py`, one per tool with a user: `mold`, `nextest`, `llvm_cov`, `mutants`, `machete`, `deny`,
  `vale` (with its styles and dictionaries, `x:270-308`), `arm_gcc` (`x:476-489`), `qemu` (`x:492-533`),
  `unicorn` (`x:334-358`), `renode` (`x:568-582`), `bench_unicorn` (`x:585-610`), and `bench_peripherals`
  (`x:613-630`). Each install keeps today's place under `~/.cache/sim-dev`. The `qemu` module takes over
  `qemu_tree.py` whole (`tree()`, `library_dir()`, `NATIVE`, the key at `:30-43`) and `x`'s `files_hash`, and
  `qemu_tree.py` goes.
- `path()` returns the executable (or the tree). It installs when the tool's stamp is missing or names another
  version, under the lock `<dest>.lock` (`dir_lock`, `x:309-321`), so a second worktree waits. Every tool gets a
  stamp, `<dest>.version` with its pin, as the native builds have (`stamped`, `x:434-437`); the `bin/` programs and
  Vale's home have none today (`x:244-249`, `x:278-286`), so the first `path()` reinstalls them once; the native
  trees keep their `VERSION` stamp inside the tree, so they stay valid. The modules import as the package `tool`
  (`from tool import mutants`), apart from the stage `tools/gate/mutants.py`. An installed
  tool costs one stamp read, never a hash.
- `env()` returns the `PATH` entries for the tools cargo finds by name, and calls `path()` first, so a fresh machine
  gets them. It replaces `cargo_env`'s `PATH` (`x:681-687`) in `gate.py`, `bench.py`, `reference.py`, `cargo.py`, and
  `mutants.py:162`. Each stage adds only the tools it uses: `./x cargo` mold and its subcommand's tool; the gate mold,
  nextest, llvm-cov, deny, and machete; bench and bench-reference mold; mutants mutants, nextest, and mold. Only the six
  tools cargo finds by name have `env()`; no module has a `run()`, since no caller needs one. A missing tool without network fails in one line,
  `x <stage>: <tool>: <reason>`. `uv run --no-project tools/tool/<name>.py` prints `path()`, for shell callers.
- The shared steps of the builds (`build_log`, `scratch`, `run_step`, `unpack_*`, `one_top`, `stamped`,
  `link_programs`, `x:360-447`; `replace_dir`, `x:633-650`; `dir_lock`) move to `tools/tool/install.py`. The builds
  run `make` and `cmake` with all of the host's cores and without `nice` (`x:349`, `:381`, `:511`, `:552`), as every
  native command now does.
- TestFloat and SoftFloat (`x:536-565`) have no user in the tree: their build and their two `[[download]]` pins in
  `env/versions.toml` go (the human, 2026-12-09), with the image's TestFloat layer; `specs/backlog/soc-boot.md:10`
  brings them back as a tool module with the FPU feature that uses them.
- The tool cache is `sim-dev` in the user's cache directory, `$XDG_CACHE_HOME` or else `~/.cache`, from one function
  in `tools/tool/` that every user calls; `cc-mold` computes the same in shell (the human, 2026-12-09, diff read).

## Stage modules
| Command | Stage module |
|---|---|
| `gate`, `check` | `tools/gate/gate.py` (as today); its tool tests call `tool_tests.py`, not `x test-tools` (`gate.py:268`) |
| `mutants` | `tools/gate/mutants.py` |
| `test-tools` | `tools/gate/tool_tests.py`, from `x:875-916` |
| `bench`, `bench-reference` | `tools/bench/bench.py`, `tools/bench/reference.py` |
| `cargo`, `fuzz` | `tools/cargo/cargo.py`, from `x:681-690`, `x:713-717`, `x:961-966` |
| `vectors` | `tools/vectors/vectors.py`, from `x:922-958`; it calls `cargo` and `hw` through their modules |
| `env`, `hw`, `perf`, `corpus` | `tools/env/env.py`, from `x:58-195`, `x:747-856`, `x:917`, `x:1001-1007`; the containers' settings unchanged |

Each stage takes its command as its first argument. `bench.jobs()` takes `CARGO_BUILD_JOBS`, else every core, now that
no scope sets it.

A stage reaches a pinned tool only through its module, and only when it uses it, never at import: `core.BIN`
(`tools/bench/core.py:11`), `build.py:32`, the adapters' `BINARY` and `LIBRARY_DIR` (`sims/qemu.py:9`,
`sims/qemu_icount.py:5`, `sims/unicorn.py:5`, `:16`, `sims/renode.py:19`, `:24`, `:50`, `:53`), `mutants.py:30`,
`:144-145`, `docs.py:102`, and `reference.py:157-158` go. `reference.py:166` computes the key of every simulator, so
`./x bench-reference --simulator sim` on an empty cache builds every competitor; accepted, since it runs on the
quiet development machine.

## The dispatcher
`x` holds the help text and `COMMANDS`, a table from command to stage path. It runs `uv run --no-project --script
<stage> CMD ARGS` with `PYTHONDONTWRITEBYTECODE=1`, so no stage writes `__pycache__` into `tools/` (today `x:43`,
`x:871`).
- When standard input is a terminal, `x` execs it: the terminal's job control sends ^C and the hangup to the stage
  and everything it starts, and no `x` stays behind to clean up.
- Otherwise (an agent, CI), `x` starts it in a process group of its own (`process_group=0`). On SIGINT, SIGTERM, or
  SIGHUP, `x` sends SIGTERM to the group, waits 90 s, then SIGKILL, so stopping `x` by its PID stops its children
  (`AGENTS.md` rule 7). This replaces `bench_reference_code` (`x:972-998`).
- Every stage treats SIGINT and SIGHUP as SIGTERM. A stage that starts process groups of its own ends them on
  SIGTERM, within the 90 s: `run_tool_tests` (`x:905`) and `reference.py`'s runs. The env stage starts the podman
  client, and `ch lock run` for `hw`, in a group of its own, so `x`'s SIGTERM reaches only the stage, which keeps
  `run_container`'s order (`x:187-193`): the container goes (at most 60 s, `x:174`), then the client (5 s); `ch`
  holds `fw-probe` until then (`x:748-749`). From a terminal, the client stays in the foreground group, since a
  background group can't read the terminal; `x` execs then, so no SIGTERM comes from it.
- No `nice`, `ionice`, job share, or memory cap: the scope (`x:653-745`) is deleted.

## Plain cargo and mold
`.cargo/config.toml:5-6` links every native build through `tools/linker/cc-mold`, also inside `./x env` and `./x hw`,
where `ROOT` is mounted at `ROOT` (`x:138`) and mold is `/usr/local/bin/mold` (`env/Containerfile:26-27`).
`cc-mold`, in shell: `~/.cache/sim-dev/bin/ld.mold` present, then `-B` there as today; else `mold` on `PATH` (the
container), then plain `cc -fuse-ld=mold`; else `uv run --no-project tools/tool/mold.py`, which installs mold and
prints its directory. An installed mold costs no Python start; the author measures the first link's cost.

## Tests that decide done
- `tools/bench/test_qemu_tree.py` moves to the `qemu` module's test: the tree's key (`:28-42`) against `tree()`; the
  build into the device's tree and the adapter running it (`:44-62`) against `qemu.build()`, its mocks on
  `fetch.fetch`, `install.dir_lock`, `install.run_step`, and `install.link_programs`, and `qemu.BINARY` replaced by
  `qemu.path()` relative to `qemu.NATIVE`.
- New, where a bug passes silently: a SIGTERM to `x` without a terminal, running a stage whose child sleeps, leaves
  no process of the group; the same through `test-tools` with a child in a session of its own (`x:905`); under a
  pseudo-terminal (`os.openpty`), a stage that reads standard input gets its line and ^C ends it and its child; two
  processes calling one tool module's `path()` at once install once.
- Each tool module's `path()` against an empty cache directory (the module's cache root as a parameter), run once by
  the author, with the log in the feature's report; feature 3's CI run repeats it.
- `./x gate` passes; `./x bench`, `./x bench-reference --simulator sim`, `./x env true`, and `./x vectors list` run.

## Deleted
`./x tools`; `x`'s install, scope, and container code; `qemu_tree.py`; TestFloat and SoftFloat. The text of
`./x tools` and of the scope, grepped in every form: `AGENTS.md:63` ("polite share") and `:67`, `env/README.md`,
`.vale.ini:9`, `env/Containerfile:80`, the docstrings of `build.py:6`, `sims/qemu.py:2`, `sims/unicorn.py:1`,
`sims/renode.py:6`, `:48`, `mutants.py:4`, `gate.py:2`, `test_qemu_tree.py:1-3`, `cc-mold`'s comment, and
TestFloat in the milestone file (`README.md:90`).

## Risks
- `uv run` per stage costs its start, about 50 ms (an estimate); today `./x gate` already runs `gate.py` that way
  (`x:675-678`).
