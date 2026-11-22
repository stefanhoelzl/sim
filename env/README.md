# Local environment

How builds and tests run: the machine, the pinned container, its toolchains, and the caches. The image definition is in
this directory.

## Machine
There is no CI. Everything runs locally, and no service, timer, or daemon stays running. Agents run on the host, and
builds, tests, and gates run in the pinned podman container through `./x env`.

## Container
- Mounts: only the repository, the caches, and the toolchains. No home directory, SSH, credentials, or other projects.
- USB: only `./x hw <cmd>` bind-mounts `/dev/bus/usb`, with the SELinux label off, under the CodeHydra lock `fw-probe`;
  `./x env` and the gate see no USB device. The host grants the user access through a udev rule
  ([driver-module firmware](../hardware/fw/hardware-test.md#the-containers-usb-access)).
- Network: open. `x` sets no network limit, so a container reaches what the host reaches.
- Permissions inside the container are broad.
- Every container gets equal CPU weight (`--cpu-shares=1024`), with no hard CPU cap. A run alone gets the whole host, and
  runs at once share it equally. Its processes run under `nice -n 19` and `ionice -c3`.
- The host keeps a share: a quarter of the RAM, at least 2 GiB, and an eighth of the cores, at least 1. A container's
  `--memory` and `CARGO_BUILD_JOBS` are the rest. A run that exceeds its memory is killed by the kernel and fails.
- Two containers differ. The tools of `./x hw` run without `nice` and `ionice`: they have timeouts that a gate running
  at the same time must not starve. The benchmark container of `./x bench` runs without them as well, and without the
  CPU weight and the host's share: it has a fixed memory limit of its own.

## Toolchains and oracles
Pinned in the image:
- Rust (`rust-toolchain.toml`) with the `thumbv8m.main-none-eabihf` target;
- Arm GNU toolchain;
- Zephyr SDK, west, and twister;
- CMSIS-Toolbox;
- QEMU;
- Unicorn, pinned through `Cargo.lock`;
- Renode;
- Playwright and Chromium;
- valgrind, for callgrind;
- picotool, for flashing the driver-module firmware through its reset interface.

A version bump is its own piece of work, and a toolchain update recaptures the speed baseline with `./x perf-baseline`.

## Image identity
`./x env <cmd>` runs a command in the image. The image tag is a hash of `env/Containerfile`, `env/versions.toml`,
`env/python-requirements.lock`, and `env/fetch.py`. The tool computes the tag from the checkout, builds the image only if
it is missing, and otherwise reuses it, so an old branch gets its own image. Downloads go to a persistent cache volume.

## Firmware corpus
Suites are pinned in `corpus/suites.toml`, and built in the container and cached as ELF files plus a manifest. The cache
key covers the suite version, the build configuration, and the image, so an environment change means a new build, which
the gate runs when it finds the corpus missing. Project test firmware lives in the repository and is cached by content
hash. Adjustments for boards and runners live as overlays in the repository, and upstream sources stay unmodified. See
[the corpus manual](../corpus/README.md).

## Builds
- A shared sccache in the persistent cache volume serves all worktrees and branches.
- Each worktree has its own `target/`, and a new workspace starts with it empty. A cold gate takes a few minutes more than
  a warm one.
- `./x` mounts the worktree's `target/` at `/target` and sets `CARGO_TARGET_DIR=/target` for every build. Paths compiled
  into binaries are then the same in every worktree, so perf runners are byte-identical across worktrees and instruction
  counts do not shift with the path length.
- Inside the container, `<worktree>/target` is the same directory, so paths shown to the host keep the worktree form.
- A build run on the host without `./x` writes its own paths into `target/`. If a `target/` holds stale paths, delete it.
- unicorn-engine is built from C by its build script with CMake, about 50 s of CPU per Cargo profile that needs it. The
  crate's own build keeps this keyed by version and features. A system library would need its own pin and a guard against
  `Cargo.lock`, and would run different machine code in the L1 oracle.

## Persistence and cleanup
Only data persists: container images and the cache volume, which holds sccache, downloads, the corpus, and PDFs. To remove
all of it: `podman rmi -f $(podman images -q localhost/sim-env)` and `podman unshare rm -rf ~/.cache/sim-dev`.

## Text for the human to read
Text the human reads word for word opens as diffs in pinned tabs, one call per file. `ch ws diff` opens a preview tab, so
each call replaces the last.

```text
ch ws vscode-command --command vscode.diff --args \
  '[{"$vscode":"Uri","value":"file:///base/copy"},{"$vscode":"Uri","value":"file:///the/file"},"title",{"preview":false}]'
```

## Tooling language
`./x` and the development tooling are Python. The host part uses the standard library only, and the container part runs
inside `./x env`. Rust-native checks, such as benchmarks, live as Rust tests and binaries in the workspace. Rules for the
tools are in the [tooling guidelines](../specs/tooling-guidelines.md).
