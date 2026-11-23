# Spike: one native sccache across worktrees

Status: spike result for [native builds](native-builds.md), tasks 1 and 3. Measured on 2026-11-23 at `95a1fcc85`.
Full logs, timing reports, and scripts are in `~/.cache/sim-dev/spike-native/` (`logs/`, `timings/`, `scripts/`).

## Setup
- sccache 0.18.0 (musl) and mold 3.0.0 from `~/.cache/sim-dev/dl/`, Rust 1.99.0 native, in the toolbox (Ubuntu 24.04).
- Two detached worktrees of HEAD, `spike-a` and `spike-b`, next to the workspaces. Workload: `cargo build --workspace
  --all-targets --locked` in `legacy/` (dev), and once `--profile gate`.
- Each build ran in `systemd-run --user --scope -p MemoryMax=12G -p CPUWeight=50 nice -n 19 ionice -c3`, with
  `CARGO_BUILD_JOBS=8`, `CARGO_INCREMENTAL=0`, and `RUSTC_WRAPPER=sccache`. Inside the scope, the command started its
  own server on `SCCACHE_SERVER_UDS=<run>/<case>.sock`, ran cargo, read the stats, and ran `--stop-server`.
- Memory: `memory.peak` of the scope reaches the 12 GiB cap in most runs because it counts page cache (the
  `max` events in `memory.events`, no OOM). The table gives the peak of `anon` from `memory.stat` instead.
- Other workspaces built on the machine during the runs, so wall times vary by about 10 %.

## Results
| Case | Wall | Hits / cacheable | Anon peak | `target/` |
|---|---|---|---|---|
| 1 A cold, no base dirs | 97 s | 0 / 178 | n/a (first run) | 14 GB |
| 1 B same commit, no base dirs | 94 s | 123 / 178 (69 %) | 6.4 GB | 14 GB |
| 2 A cold, `SCCACHE_BASEDIRS=<spike-a>:<spike-b>` | 93 s | 0 / 178 | 6.8 GB | 14 GB |
| 2 B, the same base dirs | 97 s | 123 / 178 (69 %), the same 55 misses | 6.3 GB | 14 GB |
| 2n A cold, worktree bound to one stable path | 91 s | 0 / 178 | 7.1 GB | 14 GB |
| 2n B, the stable path | 83 s | 178 / 178 (100 %) | 5.1 GB | 14 GB |
| 4 A and B at once, cold, one cache, two servers | 177 s / 182 s | 0 / 178 each | 6.3 / 5.6 GB | 14 GB each |
| gate profile A cold, stable path | 260 s | 1 / 202 | 8.1 GB | 2.5 GB |
| gate profile B, stable path | 223 s | 202 / 202 (100 %) | 7.8 GB | 2.5 GB |
| plain cargo in B after a stable-path build | 4.4 s | 0 compiles, 3 crates rerun | 0.3 GB | 14 GB |

Every run had 225 non-cacheable calls (226 at gate): `crate-type` 216 (test, bin, bench, and proc-macro units, which
link), `missing input` 4 (`rustc -vV`), `-` 3 (stdin probes), and `argument parse` 2. sccache reported 5 compilation
failures per dev build, which are build-script probes; every cargo run ended with exit code 0. The cache held 211 MiB
after a dev build and 420 MiB after dev and gate.

## Answers
1. **No base dirs:** B hit 69 % of the cacheable units. The time barely changes (94 s against 97 s): of the summed
   unit time, the test binaries are 360 s to 460 s and the libraries only 150 s to 200 s, and sccache never caches a
   test binary.
2. **Base dirs:** the syntax is `SCCACHE_BASEDIRS="/a:/b"` (`:` on Unix, `;` on Windows, the longest prefix wins). In a
   config file it's `basedirs = ["/a", "/b"]`. `SCCACHE_CONF` pointed at such a file worked the same way: `--show-stats`
   listed both directories under "Base directories". For Rust it changes nothing. B missed the same 55 crates, and a
   one-file crate built from two directories missed even when only the absolute paths in its arguments differed.
   sccache 0.18's Rust hash key (`src/compiler/rust.rs`, `generate_hash_key`) applies no base directory. It hashes the
   cwd, the `CARGO_*` environment variables (`CARGO_MANIFEST_DIR`, `CARGO_MANIFEST_PATH`), and the values of the
   dep-info `env-dep` lines (`OUT_DIR`) as they are. The README's base directories apply to C and C++ only.
3. **B's misses, no base dirs:** every workspace library (cwd and `CARGO_MANIFEST_DIR` name the worktree). The other
   misses are registry crates whose build scripts put a target path into the key: `serde`, `cranelift-codegen`
   (`OUT_DIR`, `ISLE_DIR` env-dep), `cranelift-assembler-x64`, `thiserror`, `target-lexicon`, and `unicorn-engine`.
   Their dependents miss too, because the rlibs they depend on changed: `serde_json`, `toml`, `postcard`,
   `criterion`, `ciborium`, and the other cranelift crates. The misses that cost the most compile time: the
   `sim-periph-stm32` lib 30 s, the `sim-board-stm32u585` lib 19 s, `cranelift-codegen` 13 s,
   `cranelift-assembler-x64` 11 s, the `sim-periph` lib 4.5 s, `sim-machine` 4.2 s, and `sim-cortex-m` 3.4 s.
   Unicorn: its build script runs cmake with `/usr/bin/cc` and no launcher, so the C library never passes through
   sccache. It takes 10.5 s to 12.5 s in every fresh `target/`. The one C request sccache saw is the `alloca` crate's
   `cc-rs` build, which hit in B. With the stable path (below) all 55 misses hit, and `CMakeCache.txt` names the
   stable path.
4. **A server per command:** both builds ran at once against one `SCCACHE_DIR`, each with its own `SCCACHE_SERVER_UDS`.
   Each server was started inside its own scope, and every `rustc` and `sccache` process seen during the run sat in
   its own build's cgroup (`spike-c4-a.scope`, `spike-c4-b.scope`). After the two `--stop-server` calls, `pgrep`
   found no sccache or cargo process, and no `spike-*` unit was left. There were no cache write errors. A stale
   socket file left behind by an idle exit doesn't block the next start.
5. **Plain cargo:** `[build] rustc-wrapper = "sccache"`, `incremental = false`, and `jobs` work from a cargo config
   file, tested with `CARGO_HOME` set to a directory of the spike's own. So does `[env]`: the wrapper and its server
   got `SCCACHE_DIR`, `SCCACHE_IDLE_TIMEOUT`, and `SCCACHE_SERVER_UDS` from it. `{ value = ".cargo/sccache.sock",
   relative = true }` gives each worktree its own socket. A socket under `target/` fails on a fresh tree, because
   `target/` doesn't exist yet at the first `rustc -vV`. The sccache settings also work from `SCCACHE_CONF`, but only
   through an environment variable, which cargo `[env]` can set. Plain cargo misses three things. First, the scope:
   its server started in the agent's own cgroup (`app-codehydra-*.scope`), with no memory cap, CPU weight, or nice.
   Second, the server's lifetime: the server lives until `SCCACHE_IDLE_TIMEOUT` (default 600 s, 20 s and 30 s
   tested). Third, the stable path: workspace crates miss as in case 1. A plain build in a `target/` that a
   stable-path build made reran only three crates' build steps (4.4 s), so mixing the two doesn't break a tree.

## Recommended mechanism
- **Keys:** drop `SCCACHE_BASEDIRS` from the plan. It doesn't work for Rust in 0.18. `x` instead runs each build in a
  private mount namespace that binds the worktree to one fixed path:
  `unshare --user --map-root-user --mount sh -c 'mount --bind <worktree> <stable> && exec …'`. The fixed path is an
  empty directory such as `~/.cache/sim-dev/wt`. Each namespace sees only its own bind, so parallel builds don't
  collide. This gave 100 % hits for dev and gate. Unprivileged user namespaces work in this toolbox inside
  `systemd-run --scope`, with output files owned by the real user. `--map-current-user` refuses the mount.
- **Server:** one per command, started by `x` inside the command's scope and namespace, on its own
  `SCCACHE_SERVER_UDS`, with `--stop-server` at the end. Its `rustc` then counts against that scope's `MemoryMax`, and
  no build can stop another's server. All servers share one `SCCACHE_DIR`.
- **Where each setting lives:** `.cargo/config.toml` holds `build.rustc-wrapper`, `build.incremental = false`,
  `[env] SCCACHE_DIR`, a short `SCCACHE_IDLE_TIMEOUT`, and the relative per-worktree `SCCACHE_SERVER_UDS`, so an agent's
  plain cargo still caches its dependencies and leaves no server behind for long. `x` adds the scope, `CPUWeight`,
  nice and ionice, `CARGO_BUILD_JOBS`, the namespace, and the explicit start and stop. `SCCACHE_CACHE_SIZE` is set by
  `x` or in the config file through `SCCACHE_CONF`.
- **Memory cap:** an anon peak of 5 to 8 GB for one build at 8 jobs, so the 12 G cap holds. Page cache fills the cap
  by design.

## What stays open
- What a cache gains: the test binaries can't be cached and dominate both profiles. A second worktree saves about
  10 % of dev time (91 s to 83 s) and 15 % at gate (260 s to 223 s). The larger lever is fewer or shared test
  binaries, which this spike didn't measure.
- With the stable path, debuginfo, panic locations, and `CMakeCache.txt` name the stable path, which exists only
  inside the namespace. Not checked: backtraces and gdb against such a binary from outside, a `--remap-path-prefix`
  alternative, and whether a `target/` moves between the namespace and plain cargo for every crate.
- Two cold builds at once took twice as long as one (177 s against 91 s, 8 jobs each, while other workspaces also
  built). Four at once wasn't run.
- `SCCACHE_CLIENT_SIDE` exists in the 0.18 binary. Setting it to `1` still started a server; its meaning isn't
  documented in the tarball.
- `cargo test --no-run` and the `props` profile weren't measured.
