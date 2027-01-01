# Local environment

How builds and tests run: the machine, the native builds, the pinned container, its toolchains, and the caches. The
image definition is in this directory.

## Machine
The GitHub Actions workflow `.github/workflows/gate.yml` runs the gate on every pull request and, on demand, on a
feature's branch; on a push to `main` it only fills the caches that the others restore. Beside it, everything runs locally, and no service,
timer, or daemon stays running. Agents run on the host.
Builds and tests run natively: `./x cargo`, `./x check`, and `./x coverage`, with the pinned tools that their stage
modules install on first use. `./x vectors`, `./x hw`, and `./x perf` run natively too, and `./x board` builds a
capture board with the pinned KiCad, which the boards' library installs through its tool module on first use
(`hardware/boards/lib/src/cache.py`), and with ST's pin data, a pinned download too. The pinned podman container
(`./x env`) runs only the firmware corpus build, whose downloaded build scripts run nowhere else. The skills run the
host's `pdftotext` (`poppler-utils`).

## Tool cache
The tool cache is `sim-dev` in the user's cache directory: `$XDG_CACHE_HOME/sim-dev` when `XDG_CACHE_HOME` is an
absolute path, else `~/.cache/sim-dev`. `tools/tool/cache.py` computes it, and every tool takes it from there;
`tools/linker/cc-mold` computes the same in shell. It holds the pinned tools (`bin/`, `native/`, `vale/`), their
downloads (`dl/`), the benchmark ELFs (`bench/`), the container's cache volume (`cache/`, at `/cache`), and the source
documents (`sources/`). Every worktree shares it.

## Native builds
- `x` runs the stage module of each command under uv, its table `COMMANDS`. From a terminal, `x` execs the stage, so
  the terminal's ^C and hangup reach the stage and everything it starts. Without a terminal, the stage runs in a
  process group of its own; on SIGINT, SIGTERM, or SIGHUP, `x` sends SIGTERM to that group, waits up to 90 s for it to
  end, then sends SIGKILL, so stopping `x` by its PID stops what it started. A SIGKILL of `x` can't be caught; the stage
  then keeps running. Native commands run without `nice`, `ionice`, a job share, or a memory cap.
- Each pinned tool is a module in `tools/tool/` that installs the tool into the [tool cache](#tool-cache) on first use,
  from its download pinned in `env/versions.toml` and checked by its sha256: mold, nextest, cargo-llvm-cov,
  cargo-machete, cargo-deny, picotool, and Vale into `bin/`, with Vale's styles and dictionaries in `vale/`; the Arm GNU
  toolchain, QEMU, Renode, cargo-gamma, built from its crate, TestFloat's generator, compiled with the host's
  `cc` on SoftFloat, and KiCad, the tree its AppImage unpacks itself into, into `native/`. A tool has a lock, so a second worktree waits for an install, and a stamp of its pin, so
  a new pin installs it anew. A missing tool on a machine without network fails in one line. Rust comes from
  `rust-toolchain.toml`.
- Plain cargo, an editor's too, links through `tools/linker/cc-mold`: mold from the tool cache's `bin/`,
  where mold's tool module installs it first when it's missing.
- QEMU's build adds the bench peripherals' device, `tools/bench/peripherals/qemu-bench-peripherals.c`, and their C
  model to its source before `configure`, and installs into a tree keyed by their hash,
  `native/qemu-<version>-bench-<hash>` of the tool cache (`tools/tool/qemu.py`): a change of either
  builds a new tree, about 5 minutes, and worktrees with another device keep theirs beside it. The QEMU adapter runs
  its checkout's tree; `bin/qemu-system-arm` links the tree of the last build. Without
  `-device bench-peripherals` every such binary behaves as the archive's.
- For `./x bench-reference`, the tool modules also unpack Renode's portable release, pinned in `env/versions.toml` with its
  .NET runtime bundled, into `native/renode-<version>`, and compile the bench board's C
  model with the host's `cc` into the library that Renode's peripheral calls, `libbench_peripherals.so` in
  `native/bench-peripherals-<hash>`, keyed by the model's hash.
  An ssh-runner builds QEMU, that library, and sim's runner, and a cloud machine measures them
  ([benchmarks.md](../specs/architecture/benchmarks.md#the-build)); here the command builds only the ELF files, and
  unpacks Renode and GDB. What the ssh-runner built stays in `bench-reference/parts` of the tool cache, the last three
  used of each kind.
- `./x bench-reference` needs four host programs that nothing pins: `cloudlift` on `PATH` with credentials for its cloud
  provider, with the fix of its pull request 5, since an older one hangs at the upload; the client of the ssh-runner skill at
  `~/.claude/skills/ssh-runner/ssh-runner.ts`; `node`, which runs the client; and `gh`, logged in. The ssh-runner gets
  valgrind and the packages of QEMU's build by apt (`PACKAGES` in `tools/bench/reference.py`), the cloud machine's
  container the libraries of QEMU, GDB, and Renode (`LIBRARIES`), in the image pinned there by its digest.
- `./x bench` and the gate's speed check run the benchmarks under the host's valgrind (callgrind);
  `./x bench-reference` counts with it too, on the ssh-runner. Nothing pins it; `bench/numbers.toml` records its
  version, the Rust compiler's, and the C library, and a different one fails the speed check with "write it anew"
  (`./x bench --write`). The CPU model doesn't count: valgrind gives the measured program a synthetic CPU on every
  host with the CPU flags `bench.tools()` requires (`HOST_FLAGS`), and a host without one fails in one line.

- `./x hw` runs a command with the pinned picotool, Arm GNU toolchain, and mold on `PATH`, builds into
  `target/native/hw`, and holds the CodeHydra lock `fw-probe`. The host has libusb and grants the user access to the
  boards through a udev rule ([driver-module firmware](../hardware/fw/hardware-test.md#usb-access)).
- `./x perf` runs the host's perf, whose version nothing pins: `perf` on `PATH` where it works, else the newest one of
  Ubuntu's `linux-tools` packages.

## Container
- Mounts: only the repository, the caches, and the toolchains. No home directory, SSH, credentials, or other projects.
- USB: a container sees no USB device.
- Network: open. `x` sets no network limit, so a container reaches what the host reaches.
- Permissions inside the container are broad.
- Every container gets equal CPU weight (`--cpu-shares=1024`), with no hard CPU cap. A run alone gets the whole host, and
  runs at once share it equally. Its processes run under `nice -n 19` and `ionice -c3`.
- The host keeps a share: a quarter of the RAM, at least 2 GiB, and an eighth of the cores, at least 1. A container's
  `--memory` and `CARGO_BUILD_JOBS` are the rest. A run that exceeds its memory is killed by the kernel and fails.

## Toolchains and oracles
Pinned in the image:
- rustup, which installs the toolchain that Embassy names into the cache volume, and sccache;
- Arm GNU toolchain;
- Zephyr SDK, west, and twister;
- CMSIS-Toolbox.

A version bump is its own piece of work.

## Image identity
`./x env <cmd>` runs a command in the image. The image tag is a hash of `env/Containerfile`, the pins of
`env/versions.toml` that the image uses (`[base]` and each download that the Containerfile names as
`/dl/<name>-<version>/`), `env/python-requirements.lock`, `env/fetch.py`, and `tools/tool/fetch.py`, the download that
`env/fetch.py` shares with the tool modules. A bump of a tool that only runs natively keeps the image and the corpus.
The tool computes the tag from the checkout, builds the image only if it is missing, and otherwise reuses it, so an old
branch gets its own image. Downloads go to a persistent cache volume.

## Firmware corpus
Suites are pinned in `corpus/suites.toml`, and built in the container and cached as ELF files plus a manifest. The cache
key covers the suite version, the build configuration, and the image, so an environment change means a new build with
`./x corpus`. Project test firmware lives in the repository and is cached by content
hash. Adjustments for boards and runners live as overlays in the repository, and upstream sources stay unmodified. See
[the corpus manual](../corpus/README.md).

## Builds
- Native builds use no sccache. Each worktree has its own `target/`, and a new workspace starts with it empty.
- Plain cargo and `./x cargo` build into `target/native`, which the root `.cargo/config.toml` names; `./x check` and
  `./x coverage` build each other Cargo workspace into `target/native/workspace/<its directory>`.
- In the container, a shared sccache in the persistent cache volume serves all worktrees and branches. `./x` mounts the
  worktree's `target/` at `/target` and sets `CARGO_TARGET_DIR=/target` for every container build, so paths compiled
  into those binaries are the same in every worktree. Inside the container, `<worktree>/target` is the same directory,
  so paths shown to the host keep the worktree form.

## Persistence and cleanup
Only data persists: container images and the [tool cache](#tool-cache). To remove all of it (the tool cache in its
default place): `podman rmi -f $(podman images -q localhost/sim-env)` and `podman unshare rm -rf ~/.cache/sim-dev`.

## Text for the human to read
Text the human reads word for word opens as diffs in pinned tabs, one call per file. `ch ws diff` opens a preview tab, so
each call replaces the last.

```text
ch ws vscode-command --command vscode.diff --args \
  '[{"$vscode":"Uri","value":"file:///base/copy"},{"$vscode":"Uri","value":"file:///the/file"},"title",{"preview":false}]'
```

## Tooling language
`./x` and the development tooling are Python. `x` uses the standard library only and runs each stage module under uv
(`uv run --no-project`); the corpus build runs inside the container. Rust-native checks, such as benchmarks, live as
Rust tests and binaries in the workspace. Rules for the tools are in
the [tooling guidelines](../specs/tooling-guidelines.md).
