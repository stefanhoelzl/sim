# Local environment

How builds and tests run: the machine, the native builds, the pinned container, its toolchains, and the caches. The
image definition is in this directory.

## Machine
There is no CI. Everything runs locally, and no service, timer, or daemon stays running. Agents run on the host.
Builds, tests, and gates run natively: `./x cargo`, `./x check`, and `./x gate` each run in a systemd user scope of
their own, with the tools that `./x tools` installs; `./x vectors` runs the legacy vector generator `l1`
natively too. The pinned podman container (`./x env`) runs only the firmware corpus build, `./x hw`, `./x perf`, and
`pdftotext`, which the skills run.

## Native builds
- The scope gets the share of the machine a polite container gets: its memory cap without swap (`MemoryMax`), the
  same CPU weight (`CPUWeight`), `CARGO_BUILD_JOBS`, and the lowest CPU and I/O priority (`nice -n 19`, `ionice -c3`).
- On SIGINT, SIGTERM, or SIGHUP, `x` stops the scope, so nothing of the run keeps running. A SIGKILL of `x` can't be
  caught; the scope then ends with its last process.
- `./x tools` installs the native tools pinned in `env/versions.toml` (mold, nextest, Vale, and the others) into
  `~/.cache/sim-dev/bin`, and builds Unicorn's C library, the Arm GNU toolchain, QEMU, and TestFloat into
  `~/.cache/sim-dev/native`, each from its pinned download. It also builds the legacy vector generator `l1` once from
  commit `d646a121f` (the legacy workspace's crate `oracle-unicorn`, against that Unicorn), linked as
  `~/.cache/sim-dev/bin/l1`. Rust comes from `rust-toolchain.toml`.
- For `./x bench`, `./x tools` also unpacks Renode's portable release, pinned in `env/versions.toml` with its .NET
  runtime bundled, into `~/.cache/sim-dev/native/renode-<version>`, and compiles the Unicorn runner
  `tools/bench/unicorn/run.c` with the host's `cc` against that Unicorn into `~/.cache/sim-dev/native/bench-unicorn`.
  `./x bench` runs natively at normal priority, because wall time is one of its metrics. It counts with the host's
  `perf`, which nothing pins: the first that counts `instructions:u`, either `perf` on the PATH or one of
  `/usr/lib/linux-tools*/perf`. Its version goes with every result; without one it names the package to install.
  Renode's GDB server listens on every address, so Renode runs in a user and network namespace of its own with only
  the loopback (`unshare`), and GDB joins it (`nsenter`): the host must allow unprivileged user namespaces. A second
  perf attaches to each simulator (`perf stat --per-thread -p`) to count its emulation thread apart, so the host must
  let a user's perf attach to that user's processes (`kernel.perf_event_paranoid` at most 2, as for
  `instructions:u`); `ldd` hashes the libraries the competitors link. `./x bench` counts sim's host instructions,
  which don't move under load, so it runs on a busy machine too; it compares them with the competitors' entries of
  `bench/reference/reference.json`, one per simulator and benchmark, each keyed by the machine, the measurement code,
  the simulator's adapter and binaries, and the ELF; `./x bench` uses an entry whose key matches in all but the
  machine's power and boot settings (the same CPU, microcode, and kernel), else shows "-" and why. Its real-time
  factor shows only for a run whose window saw no other CPUs or SMT siblings busy, no foreign time on the run's own
  CPUs, and a clock (cycles over task-clock) near the reference's idle clock; else "-" and the failed check.
  `./x bench-reference` measures the entries that are missing or whose key changed (`--all`: every one) on a quiet
  machine: a disturbed run is refused and repeated, nothing else should run meanwhile, and before each benchmark it
  waits for a hot CPU to cool down; its file is committed.
- The gate's speed check counts with the same perf, so the host must let perf read the CPU counters; a host without
  them (a VM without a virtual PMU, such as GitHub's hosted runners) fails the check with one line. The rustc
  version, the CPU model, and the C library are recorded in `speed-baseline.toml`, and a different one fails the
  check with "make a new baseline" (`./x speed-baseline`).

## Container
- Mounts: only the repository, the caches, and the toolchains. No home directory, SSH, credentials, or other projects.
- USB: only `./x hw <cmd>` bind-mounts `/dev/bus/usb`, with the SELinux label off, under the CodeHydra lock `fw-probe`;
  `./x env` and the other containers see no USB device. The host grants the user access through a udev rule
  ([driver-module firmware](../hardware/fw/hardware-test.md#the-containers-usb-access)).
- Network: open. `x` sets no network limit, so a container reaches what the host reaches.
- Permissions inside the container are broad.
- Every container gets equal CPU weight (`--cpu-shares=1024`), with no hard CPU cap. A run alone gets the whole host, and
  runs at once share it equally. Its processes run under `nice -n 19` and `ionice -c3`.
- The host keeps a share: a quarter of the RAM, at least 2 GiB, and an eighth of the cores, at least 1. A container's
  `--memory` and `CARGO_BUILD_JOBS` are the rest. A run that exceeds its memory is killed by the kernel and fails.
- One container differs. The tools of `./x hw` run without `nice` and `ionice`: they have timeouts that a gate running
  at the same time must not starve.

## Toolchains and oracles
Pinned in the image:
- Rust (`rust-toolchain.toml`) with the `thumbv8m.main-none-eabihf` target;
- Arm GNU toolchain;
- Zephyr SDK, west, and twister;
- CMSIS-Toolbox;
- QEMU;
- Unicorn, the source of the crate `unicorn-engine` pinned in `env/versions.toml`;
- Playwright and Chromium;
- valgrind, for callgrind in container runs;
- picotool, for flashing the driver-module firmware through its reset interface.

A version bump is its own piece of work.

## Image identity
`./x env <cmd>` runs a command in the image. The image tag is a hash of `env/Containerfile`, `env/versions.toml`,
`env/python-requirements.lock`, and `env/fetch.py`. The tool computes the tag from the checkout, builds the image only if
it is missing, and otherwise reuses it, so an old branch gets its own image. Downloads go to a persistent cache volume.

## Firmware corpus
Suites are pinned in `corpus/suites.toml`, and built in the container and cached as ELF files plus a manifest. The cache
key covers the suite version, the build configuration, and the image, so an environment change means a new build with
`./x corpus`. Project test firmware lives in the repository and is cached by content
hash. Adjustments for boards and runners live as overlays in the repository, and upstream sources stay unmodified. See
[the corpus manual](../corpus/README.md).

## Builds
- Native builds use no sccache. Each worktree has its own `target/`, and a new workspace starts with it empty. A cold
  gate takes a few minutes more than a warm one.
- Plain cargo and `./x cargo` build into `target/native`, which the root `.cargo/config.toml` names; the gate builds
  each Cargo workspace into `target/native/workspace/<its directory>`.
- In the container, a shared sccache in the persistent cache volume serves all worktrees and branches. `./x` mounts the
  worktree's `target/` at `/target` and sets `CARGO_TARGET_DIR=/target` for every container build, so paths compiled
  into those binaries are the same in every worktree. Inside the container, `<worktree>/target` is the same directory,
  so paths shown to the host keep the worktree form.
- The native `l1` links the C library that `./x tools` builds, found through `PKG_CONFIG_PATH`.

## Persistence and cleanup
Only data persists: container images and `~/.cache/sim-dev`, which holds the native tools, the cache volume (sccache,
downloads, the corpus, and PDFs), and Vale's styles. To remove all of it:
`podman rmi -f $(podman images -q localhost/sim-env)` and `podman unshare rm -rf ~/.cache/sim-dev`.

## Text for the human to read
Text the human reads word for word opens as diffs in pinned tabs, one call per file. `ch ws diff` opens a preview tab, so
each call replaces the last.

```text
ch ws vscode-command --command vscode.diff --args \
  '[{"$vscode":"Uri","value":"file:///base/copy"},{"$vscode":"Uri","value":"file:///the/file"},"title",{"preview":false}]'
```

## Tooling language
`./x` and the development tooling are Python. `x` uses the standard library only; the gate runs under uv
(`uv run --no-project`), and the corpus build inside the container. Rust-native checks, such as benchmarks, live as
Rust tests and binaries in the workspace. Rules for the tools are in
the [tooling guidelines](../specs/tooling-guidelines.md).
