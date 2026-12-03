# Local environment

How builds and tests run: the machine, the native builds, the pinned container, its toolchains, and the caches. The
image definition is in this directory.

## Machine
There is no CI. Everything runs locally, and no service, timer, or daemon stays running. Agents run on the host.
Builds, tests, and gates run natively: `./x cargo`, `./x check`, and `./x gate` each run in a systemd user scope of
their own, with the tools that `./x tools` installs; `./x vectors` runs the ISA vector generator
natively too. The pinned podman container (`./x env`) runs only the firmware corpus build, `./x hw`, `./x perf`, and
`pdftotext`, which the skills run.

## Native builds
- The scope gets the share of the machine a polite container gets: its memory cap without swap (`MemoryMax`), the
  same CPU weight (`CPUWeight`), `CARGO_BUILD_JOBS`, and the lowest CPU and I/O priority (`nice -n 19`, `ionice -c3`).
- On SIGINT, SIGTERM, or SIGHUP, `x` stops the scope, so nothing of the run keeps running. A SIGKILL of `x` can't be
  caught; the scope then ends with its last process.
- `./x tools` installs the native tools pinned in `env/versions.toml` (mold, nextest, Vale, and the others) into
  `~/.cache/sim-dev/bin`, and builds Unicorn's C library, the Arm GNU toolchain, QEMU, and TestFloat into
  `~/.cache/sim-dev/native`, each from its pinned download. Rust comes from `rust-toolchain.toml`.
- QEMU's build adds the bench peripherals' device, `tools/bench/peripherals/qemu-bench-peripherals.c`, and their C
  model to its source before `configure`, and installs into a tree keyed by their hash,
  `~/.cache/sim-dev/native/qemu-<version>-bench-<hash>` (`tools/bench/peripherals/qemu_tree.py`): a change of either
  builds a new tree, about 5 minutes, and worktrees with another device keep theirs beside it. The QEMU adapters run
  their checkout's tree; `bin/qemu-system-arm` links the tree of the last `./x tools`. Without
  `-device bench-peripherals` every such binary behaves as the archive's.
- For `./x bench-reference`, `./x tools` also unpacks Renode's portable release, pinned in `env/versions.toml` with its
  .NET runtime bundled, into `~/.cache/sim-dev/native/renode-<version>`, compiles the Unicorn runner
  `tools/bench/unicorn/run.c` and the bench peripherals' C model with the host's `cc` against that Unicorn into
  `~/.cache/sim-dev/native/bench-unicorn`, and compiles the C model alone into the library that Renode's peripheral
  calls, `libbench_peripherals.so` in `~/.cache/sim-dev/native/bench-peripherals-<hash>`, keyed by the model's hash.
  It runs natively at normal priority, since it measures wall time: each simulator alone, one after another, pinned to the
  same two physical cores, so nothing else should run meanwhile. No check refuses a run; the load, the temperature, and
  the clock are recorded. Renode's GDB server listens on every address, so Renode runs in a user and network namespace of
  its own with only the loopback (`unshare`), and GDB joins it (`nsenter`): the host must allow unprivileged user
  namespaces. `ldd` hashes the libraries the simulators link. It runs the entries of `bench/reference/reference.json` that
  are missing or whose key changed (the machine, the measuring code, the simulator, the ELF); the file is committed.
- `./x bench` and the gate's speed check run the benchmarks under the host's valgrind (callgrind), in the gate's scope;
  `./x bench-reference` counts with it too before it measures sim. Nothing pins it; `bench/numbers.toml` records its
  version, the Rust compiler's, the CPU model, and the C library, and a different one fails the speed check with "write
  it anew" (`./x bench --write`).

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
