# Feature 2: native builds, measured first
State: done

Status: plan, version 3, read against the code with no large finding (its fixes applied, no second read). Milestone:
milestone-process-tooling.md (specs/planned/rebuild/), feature 2, scoped to the Rust build (R49) and to plain native
cargo without a build cache (R50, from spike-native-cache.md). No public API, no `docs/` text.

## What it changes
Rust builds and test builds run natively in the `dev` toolbox, with plain cargo and no sccache, under a share of the
machine that `x` gives them. The container stays for what feature 3 hasn't moved yet.

## Evidence
spike-native-cache.md: a cold native dev build of the legacy workspace takes 91 to 97 s and fills 14 GB of
`target/`; a shared sccache saves 3 % in a second worktree, and 10 to 15 % only with a mount namespace per build,
because the 216 units that link (tests, binaries, benchmarks, proc macros) are never cached. The anon peak of one
build at 8 jobs is 5 to 8 GB; two cold builds at once take twice as long as one. Fewer test binaries, the larger
lever, is a design item of the CoreMark milestone.

## Assumptions about the code
- The only Rust is `legacy/` (its own workspace) and `hardware/fw/`; the measured workload is the legacy workspace,
  `cargo build --workspace --all-targets --locked` in `legacy/`, as in the spike.
- Today's builds run in the container (`env_command`, `x:121-156`): `CARGO_TARGET_DIR=/target`, `CARGO_HOME=/cache/cargo`,
  sccache (`env/Containerfile:113`, `x:147`), and the machine share: memory cap, CPU shares, `CARGO_BUILD_JOBS`
  (`x:84-109`, `x:150-153`), nice and ionice (`x:80`, `POLITE_PREFIX`).
- The root `.cargo/config.toml:1-3` links with `-fuse-ld=mold`, which needs `mold` where the compiler driver finds
  it; the toolbox has no mold.
- The tools are pinned in `env/versions.toml:50-120` (mold, nextest, llvm-cov, mutants, machete, deny, sccache) and
  downloaded by `env/fetch.py` into `~/.cache/sim-dev/dl/`; Rust in `rust-toolchain.toml`, also named in
  `env/versions.toml:8`.
- `unicorn-engine`'s build script finds the C library through pkg-config `unicorn` >= 2, else builds it with cmake,
  10.5 to 12.5 s per fresh `target/` (spike).
- `systemd-run --user --scope -p MemoryMax=… -p CPUWeight=…` works in the toolbox (spike).

## Mechanisms
| Concept | Today | After | Removed |
|---|---|---|---|
| where a Rust build runs | `./x env cargo` in the container (`env_command`, `x:121-156`) | native `./x cargo` beside it; the container keeps the gate, `./x mutants`, `./x vectors`, `./x docs-gen`, and `./x profile` until feature 3 | the container's cargo path, in feature 3 |
| a build's share of the machine | the container's caps (`x:84-109`, `x:150-153`), nice and ionice | `./x cargo` in a named systemd scope: `MemoryMax` from `polite_memory_bytes`, `CPUWeight` from `CPU_SHARES`, `CARGO_BUILD_JOBS` from `polite_cpus`, nice and ionice from `POLITE_PREFIX`, the same functions reused | the container caps, in feature 3 |
| tool pins | `env/versions.toml` and `env/fetch.py`, installed in the image | the same file and fetcher; `./x tools` installs the native binaries | the image's tool layers, in feature 3 |
| build caching | sccache in the container | none for native builds (R50) | sccache's pin, in feature 3 |

Where the native settings live, without touching `~/.cargo` or `~/.config`:
- **target directory:** `[build] target-dir = "target/native"` in the root `.cargo/config.toml` (relative to the
  config's parent), shared by plain cargo and `./x cargo`; the container's `target/` (Debian, `/cache/cargo`) stays
  apart, since the container's `CARGO_TARGET_DIR` takes precedence.
- **linker:** `target.x86_64-unknown-linux-gnu.linker = "tools/linker/cc-mold"`, a repository script that runs `cc`
  with `-B` at `~/.cache/sim-dev/bin`, where `./x tools` puts `ld.mold`; the existing `-fuse-ld=mold` then finds it
  there, and in the container, where that directory is absent, on `PATH`; plain cargo links the same way.
- **`CARGO_HOME`:** the default (`~/.cargo`) for plain cargo and `./x cargo` alike.
- **Unicorn's `.pc`:** `[env] PKG_CONFIG_PATH = { value = "target/native/pkgconfig", relative = true }` in the root
  `.cargo/config.toml`, the same for plain cargo and `./x cargo`, so unicorn-engine's build script doesn't rerun when
  a build switches between them in the shared `target/native`. `./x cargo` and the native `./x gate` link
  `target/native/pkgconfig/unicorn.pc` to `~/.cache/sim-dev/native/unicorn/lib/pkgconfig/unicorn.pc` before cargo
  starts, once `./x tools` has built it; without the link the build script falls back to its own cmake build, 10 to
  12 s slower per fresh target, never wrong.

## Tasks
- [x] Task 1: Measure before
- [x] Task 2: Native tools and the linker
- [x] Task 3: Unicorn's C library once
- [x] Task 4: `./x cargo`
- [x] Task 5: Measure after

1. **Measure before**, in a temporary worktree pinned to `95a1fcc85`, removed with `git worktree remove` at the end.
   Both sides alike (FAILED_APPROACHES.md: a timing needs no cache and a fresh target): no sccache
   (`RUSTC_WRAPPER=`), a fresh target, `CARGO_BUILD_JOBS` from `polite_cpus` (14 here), the anon peak from the
   cgroup's `memory.stat`, the wall time, the target size. Rows: the container, one build and two at once; native
   plain cargo, one build and two at once. Output: `measurements.md`. Waits for nothing.
2. **Native tools and the linker.** `./x tools` installs mold, nextest, llvm-cov, mutants, machete, and deny from the
   pinned downloads into `~/.cache/sim-dev/bin`; `tools/linker/cc-mold` and the config lines above. Tests first
   (tooling guidelines). Waits for nothing: task 1 builds at a pinned commit in its own worktrees.
3. **Unicorn's C library once.** Unicorn 2.1.3 (`legacy/Cargo.lock:1752`) with the arm and aarch64 targets
   (`legacy/crates/oracle-unicorn/Cargo.toml:21`), static, built in the toolbox into
   `~/.cache/sim-dev/native/unicorn` with its `.pc`. Its own rows: a native build with and without the `.pc`; kept
   only if it saves its 10 to 12 s. Waits for 1.
4. **`./x cargo`.** Native cargo in the named scope above; on SIGINT or SIGTERM `x` stops its unit, so a killed `x`
   leaves nothing running (a SIGKILL of `x` can't be caught; the scope then ends with its last process). Tests
   first. Waits for 2.
5. **Measure after**, task 1's native rows through `./x cargo`. Waits for 3 and 4.

The oracle tests of tasks 2, 3, and 4, for the gate's oracle check (feature 3's test writers corrected them since):

Oracle tests: a6813e816 tools/gate/test_native.py tools/gate/testdata/native
Oracle tests: a6813e816 tools/gate/test_native_unicorn.py tools/gate/testdata/native-unicorn

## Profiles
Unchanged here: `props` keeps its debug assertions, `gate` stays the speed check's profile
(`legacy/Cargo.toml:139-153`). The profile set of the new root `Cargo.toml` is decided in the CoreMark milestone.

## Moved to feature 3
The gate's other tools natively (Vale, arm-none-eabi-gcc, valgrind, QEMU, testfloat), its container paths, the five
target triples, the speed baseline's recapture, and the removal of the container's Rust path with its caps and the
sccache pin.
