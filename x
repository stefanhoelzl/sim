#!/usr/bin/env -S uv run --no-project --script
"""Project task runner.

  ./x env [--tag | --build] [CMD...]   run CMD in the pinned dev container (builds the image once per definition)
  ./x hw [CMD...]                      run CMD like ./x env, with the host's USB devices, under the lock fw-probe
  ./x tools                            install the native tools into ~/.cache/sim-dev: the pinned programs, Vale's
                                       styles, Unicorn, the Arm GNU toolchain, QEMU with the bench peripherals'
                                       device, TestFloat, and the bench peripherals' library; programs linked from
                                       ~/.cache/sim-dev/bin
  ./x cargo ARGS...                    native cargo in a systemd scope with the polite share of the machine
  ./x check                            fmt, clippy, and the unit tests of every Cargo workspace; seconds
  ./x gate                             every check a tree must pass to land; target/gate-summary.txt
  ./x bench [REF] [--write]            sim's deterministic numbers (tools/bench/bench.py): under callgrind, per
                                       benchmark, the window's host instructions of generated code and Rust, beside
                                       REF's bench/numbers.toml (the tree's without REF), and an approximate realtime
                                       factor (~) scaled from the last measured one; --write writes the file, which
                                       the gate checks; any load, like ./x cargo
  ./x bench-reference [ARGS]           sim, QEMU, QEMU with -icount, Renode, and Unicorn in wall time, on a quiet
                                       machine: runs the entries of bench/reference/reference.json that are missing or
                                       stale and shows the ratios (tools/bench/reference.py; commit it); --force:
                                       every one; --simulator S,..., --benchmark B,...: only these; natively, not niced
  ./x test-tools [PATH...]             the tool tests: every tools/ directory with tests, or the given files and dirs
  ./x mutants --base REF [--group G]   cargo-mutants per mutant group on the Rust changed since REF; exit 1 on a
                                       missed mutant; target/mutants/; --group G (repeatable): only these groups
  ./x corpus [SUITE...] [--jobs N]     build the pinned firmware corpus into /cache/corpus (skips cached keys)
  ./x vectors ARGS                     the ISA vectors on tests/vectors: inputs, expect, and list natively; record
                                       [--class C] [--all] [--verify] steps the inputs without a result line of their
                                       hash on the board under ./x hw, every input again with --all, each run twice
                                       with --verify; gen [--class C]: inputs, the board's self-test, record, expect
  ./x fuzz SECONDS                     random cases of the translator's cut properties for SECONDS, natively, in the
                                       fuzz profile; a failure prints the line of its fixed case, exit 1
  ./x perf stat|record|annotate ARGS   perf in the perf-enabled container (user-space events; env/README.md)

The image tag is a content hash of the environment definition (env/Containerfile, env/versions.toml,
env/python-requirements.lock, env/fetch.py). Any checkout computes its own tag and gets the matching image; it is
built only if missing.
"""
import contextlib, fcntl, hashlib, json, math, os, pathlib, select, shlex, shutil, signal, subprocess, sys, tarfile
import tempfile, time, tomllib, zipfile
import uuid

ROOT = pathlib.Path(__file__).resolve().parent
sys.dont_write_bytecode = True  # no __pycache__ in the tree from the imports of tools/gate
sys.path.insert(0, str(ROOT / "tools/gate"))  # for the imports of host and of mutants (in mutants_run)
from host import host_cores, host_memory  # noqa: E402 (the host's share; ./x mutants reuses its RAM share)
sys.path.insert(0, str(ROOT / "tools/bench/peripherals"))  # for qemu_tree, which the QEMU adapters share
import qemu_tree  # noqa: E402
ENV_FILES = ["env/Containerfile", "env/versions.toml", "env/python-requirements.lock", "env/fetch.py"]
CACHE = pathlib.Path.home() / ".cache" / "sim-dev"
IMAGE = "localhost/sim-env"
TOOL_TEST_TIMEOUT = 300  # seconds, of the tool tests of one directory
# The worktree's target/ is mounted here and is every build's CARGO_TARGET_DIR: build state naming the target
# directory (CMake caches, generated sources, OUT_DIR paths in binaries) and the perf binaries are then the same in
# every worktree.
TARGET = "/target"


def tag():
    """The image tag of this checkout's environment definition: a content hash of ENV_FILES."""
    h = hashlib.sha256()
    for f in ENV_FILES:
        h.update(f.encode() + b"\0" + (ROOT / f).read_bytes() + b"\0")
    return h.hexdigest()[:16]


def image():
    """The image name of this checkout; also the key of its firmware corpus."""
    return f"{IMAGE}:{tag()}"


def build():
    subprocess.run([sys.executable, "-I", str(ROOT / "env/fetch.py")], check=True)
    v = tomllib.loads((ROOT / "env/versions.toml").read_text())
    r = v["rust"]
    cmd = ["podman", "build", "-f", "env/Containerfile", "-t", image(),
           "-v", f"{CACHE / 'dl'}:/dl:ro,Z",
           "--build-arg", f"BASE_IMAGE={v['base']['image']}",
           "--build-arg", f"RUST_VERSION={r['version']}",
           "--build-arg", f"RUST_TARGETS={','.join(r['targets'])}",
           "--build-arg", f"RUST_COMPONENTS={','.join(r['components'])}",
           "--label", f"sim-env.tag={tag()}", "."]
    subprocess.run(cmd, cwd=ROOT, check=True)


def ensure_image():
    if subprocess.run(["podman", "image", "exists", image()]).returncode != 0:
        print(f"building {image()} (once per environment definition)", file=sys.stderr)
        build()


def git_common_dir():
    out = subprocess.run(["git", "rev-parse", "--path-format=absolute", "--git-common-dir"],
                         cwd=ROOT, capture_output=True, text=True, check=True)
    return pathlib.Path(out.stdout.strip())


# The lowest CPU and I/O priority, put before the command itself: inside the container (a nice on the podman client
# would not reach it) and inside the scope of `./x cargo`.
POLITE_PREFIX = ["nice", "-n", "19", "ionice", "-c3"]
# Equal CPU weight of every polite container, as podman --cpu-shares; crun turns it into the cgroup v2 cpu.weight
# cpu_weight(CPU_SHARES), which the scope of `./x cargo` gets.
CPU_SHARES = 1024


def polite_cpus():
    """CARGO_BUILD_JOBS of the polite containers: the cores minus the host's share, at least one."""
    cores = os.cpu_count() or 1
    return max(1, cores - host_cores(cores))


def polite_memory_bytes(meminfo="/proc/meminfo"):
    """--memory bytes of every polite container: host RAM minus the host's share, read at run time. cgroup v2 counts
    the container's page cache against it, so build files cannot push the desktop into swap. A host whose RAM is at
    most its own share refuses the run."""
    with open(meminfo) as f:
        total = next(int(line.split()[1]) * 1024 for line in f if line.startswith("MemTotal:"))
    host = host_memory(total)
    if total <= host:
        sys.exit(f"host has {total / 2**30:g} GiB RAM; a run needs more than the host's share of {host / 2**30:g} GiB")
    return total - host


def run_in_env(argv, env=(), opts=()):
    """Run argv in the dev container and exit with its exit code. See env_command."""
    sys.exit(run_container(*env_command(argv, env, opts)))


def env_command(argv, env=(), opts=(), low_priority=True):
    """(podman command, container name) of argv in the dev container, with its share of the machine
    (polite_memory_bytes, polite_cpus). low_priority: the processes run at the lowest CPU and I/O priority
    (POLITE_PREFIX); `./x hw` opts out (the tools' timeouts must not starve behind a gate)."""
    mem = polite_memory_bytes()  # a small host refuses before anything starts
    ensure_image()
    (ROOT / "target").mkdir(exist_ok=True)  # bind mount source of TARGET
    (CACHE / "cache").mkdir(parents=True, exist_ok=True)
    # Shared SELinux label (z, not Z): several containers use the cache volume at the same time, and a
    # private relabel by a new container revokes access for the ones already running.
    mounts = [f"{ROOT}:{ROOT}:z", f"{ROOT / 'target'}:{TARGET}:z", f"{CACHE / 'cache'}:/cache:z"]
    if (CACHE / "sources").is_dir():  # downloaded documents: untrusted data, read-only
        mounts.append(f"{CACHE / 'sources'}:/sources:ro,z")
    common = git_common_dir()
    if not common.is_relative_to(ROOT):  # worktree: its git metadata lives in the main repo
        mounts.append(f"{common}:{common}:z")
    # --init: a reaper as PID 1, so orphaned children (mold, git) do not stay zombies. --name: the client removes
    # the container when it is killed (run_container); podman does not stop a container whose client died.
    name = f"sim-env-{os.getpid()}-{uuid.uuid4().hex[:8]}"
    cmd = ["podman", "run", "--rm", "--init", "--name", name, "--userns=keep-id", "-w", str(ROOT), *opts]
    if sys.stdin.isatty():
        cmd.append("-it")
    for m in mounts:
        cmd += ["-v", m]
    cmd += ["-e", f"CARGO_TARGET_DIR={TARGET}", "-e", "CARGO_HOME=/cache/cargo",
            "-e", "SCCACHE_CACHE_SIZE=50G"]  # default 10 GiB evicts on a full cache
    for e in env:
        cmd += ["-e", e]
    cmd += [f"--cpu-shares={CPU_SHARES}", f"--memory={mem}", f"--memory-swap={mem}"]  # no container swap
    if not any(e.startswith("CARGO_BUILD_JOBS=") for e in env):
        cmd += ["-e", f"CARGO_BUILD_JOBS={polite_cpus()}"]
    cmd.append(image())
    cmd += (POLITE_PREFIX if low_priority else []) + (argv or ["bash"])
    return cmd, name


CLIENT_END_TIMEOUT = 5  # seconds the client process has after SIGTERM before SIGKILL


def run_container(cmd, name, relay=None):
    """Run the podman command; if this client is terminated (SIGTERM, SIGINT, SIGHUP) or fails, remove the container
    `name`, so that nothing keeps running without a client, then end the process: SIGTERM, and SIGKILL after
    CLIENT_END_TIMEOUT. relay: called with the process, its stderr a pipe, until the pipe's end; without it, the command
    writes to this stderr. Returns the exit code."""
    def remove():
        subprocess.run(["podman", "rm", "-f", "-t", "0", name], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL,
                       timeout=60)

    def on_signal(signum, _frame):
        sys.exit(128 + signum)  # the finally below removes the container

    for sig in (signal.SIGTERM, signal.SIGINT, signal.SIGHUP):
        signal.signal(sig, on_signal)
    proc = subprocess.Popen(cmd, stderr=subprocess.PIPE if relay else None)
    try:
        if relay:
            relay(proc)
        return proc.wait()
    finally:
        if proc.poll() is None:  # leaving on a signal or an error: the container goes, then the podman client
            remove()
            proc.terminate()
            try:
                proc.wait(timeout=CLIENT_END_TIMEOUT)
            except subprocess.TimeoutExpired:  # it ignores SIGTERM
                proc.kill()
                proc.wait()


NATIVE_TOOLS = ["mold", "cargo-nextest", "cargo-llvm-cov", "cargo-mutants", "cargo-machete", "cargo-deny", "vale"]
NATIVE_LINKS = {"mold": ["ld.mold"]}  # names besides the program, each a symbolic link to it
# Vale's home (the `home` of tools/gate/docs.py's vale_check): the Google style package and the en_US dictionary
VALE_HOME_DOWNLOADS = ["vale-google", "hunspell-en-us-dic", "hunspell-en-us-aff"]
VALE_GOOGLE = "Google"  # the directory of the style package's zip archive that becomes styles/Google/


def downloads(versions, names):
    """The `[[download]]` entries of NAMES in the versions.toml at `versions`, in that order."""
    entries = {d["name"]: d for d in tomllib.loads(pathlib.Path(versions).read_text())["download"]}
    if missing := [name for name in names if name not in entries]:
        sys.exit(f"x tools: {versions} has no download of {', '.join(missing)}")
    return [entries[name] for name in names]


def native_tools(versions):
    """The `[[download]]` entries of NATIVE_TOOLS in the versions.toml at `versions`, in that order."""
    return downloads(versions, NATIVE_TOOLS)


def vale_home_downloads(versions):
    """The `[[download]]` entries of VALE_HOME_DOWNLOADS in the versions.toml at `versions`, in that order."""
    return downloads(versions, VALE_HOME_DOWNLOADS)


def checked_download(dl, d):
    """The path of the download `d` in the download cache `dl` (the layout env/fetch.py leaves), once its sha256 matches
    the pin; a missing or mismatching file ends the process with one line naming the download."""
    path = pathlib.Path(dl) / f"{d['name']}-{d['version']}" / d["url"].rsplit("/", 1)[1]
    try:
        digest = hashlib.sha256(path.read_bytes()).hexdigest()
    except OSError as e:
        sys.exit(f"x tools: {d['name']}: {path}: {e.strerror or e} (./x env --build downloads it)")
    if digest != d["sha256"]:
        sys.exit(f"x tools: {d['name']}: {path} has sha256 {digest}, pinned {d['sha256']}")
    return path


def install_tools(dl, bin_dir):
    """`./x tools`: each native tool from its archive in the download cache `dl` (the layout env/fetch.py leaves) into
    `bin_dir`. Every archive's sha256 is checked, and its program read, before the first change; each file then
    replaces its old copy in one rename. Returns the names installed."""
    programs = [(d["name"], program(d["name"], checked_download(dl, d)))
                for d in native_tools(ROOT / "env/versions.toml")]
    bin_dir = pathlib.Path(bin_dir)
    bin_dir.mkdir(parents=True, exist_ok=True)
    installed = []
    for name, data in programs:
        replace_file(bin_dir / name, lambda tmp, data=data: (tmp.write_bytes(data), tmp.chmod(0o755)))
        installed.append(name)
        for link in NATIVE_LINKS.get(name, []):
            replace_file(bin_dir / link, lambda tmp, name=name: tmp.symlink_to(name))
            installed.append(link)
    return installed


def program(name, archive):
    """The bytes of the one regular file `name` in the tar archive, wherever in the archive it lies."""
    with tarfile.open(archive) as tar:
        members = [m for m in tar.getmembers() if m.isfile() and pathlib.PurePosixPath(m.name).name == name]
        if len(members) != 1:
            sys.exit(f"x tools: {name}: {archive} holds {len(members)} files named {name}, not one")
        return tar.extractfile(members[0]).read()


def replace_file(path, make):
    """Puts what `make` creates at a temporary path in place of `path`, in one rename."""
    tmp = path.with_name(f".{path.name}.{os.getpid()}.tmp")
    tmp.unlink(missing_ok=True)
    make(tmp)
    os.replace(tmp, path)


def install_vale_home(dl, home):
    """`./x tools`: Vale's home `home` from the downloads of VALE_HOME_DOWNLOADS in the download cache `dl`:
    `styles/Google/`, the Google/ directory of the style package's zip archive, and `dictionaries/en_US.dic` and
    `en_US.aff`. Every sha256 is checked, and the archive read, before the first change; the new home is built next to
    `home` and then replaces it whole, so a file of an earlier install that the archive lacks goes."""
    google, dic, aff = (checked_download(dl, d) for d in vale_home_downloads(ROOT / "env/versions.toml"))
    rules = style_files(google)
    home = pathlib.Path(home)
    with dir_lock(home, "Vale"), scratch(home, "new") as stage:
        (stage / "styles" / VALE_GOOGLE).mkdir(parents=True)
        for rel, data in rules:
            (stage / "styles" / VALE_GOOGLE / rel).parent.mkdir(parents=True, exist_ok=True)
            (stage / "styles" / VALE_GOOGLE / rel).write_bytes(data)
        (stage / "dictionaries").mkdir()
        shutil.copyfile(dic, stage / "dictionaries/en_US.dic")
        shutil.copyfile(aff, stage / "dictionaries/en_US.aff")
        replace_dir(stage, home)


def style_files(archive):
    """[(path below Google/, bytes)] of the files of the zip archive's Google/ directory; an archive that can't be
    read, holds none, or names a path that leaves the directory ends the process with one line."""
    try:
        with zipfile.ZipFile(archive) as z:
            out = []
            for info in z.infolist():
                parts = pathlib.PurePosixPath(info.filename).parts
                if info.is_dir() or parts[:1] != (VALE_GOOGLE,):
                    continue
                if ".." in parts or len(parts) < 2:
                    sys.exit(f"x tools: vale-google: {archive} names {info.filename}, outside {VALE_GOOGLE}/")
                out.append((pathlib.PurePosixPath(*parts[1:]), z.read(info)))
    except (OSError, zipfile.BadZipFile) as e:
        sys.exit(f"x tools: vale-google: {archive}: {e}")
    if not out:
        sys.exit(f"x tools: vale-google: {archive} holds no file under {VALE_GOOGLE}/")
    return out


@contextlib.contextmanager
def dir_lock(dest, what):
    """Holds the lock `<dest>.lock` next to the directory `dest` (created with its parent), so that a second `./x tools`
    waits for this one before it replaces `dest`; a lock file that can't be opened ends the process with one line."""
    dest = pathlib.Path(dest)
    try:
        dest.parent.mkdir(parents=True, exist_ok=True)
        lock = open(dest.with_name(f"{dest.name}.lock"), "a")
    except OSError as e:
        sys.exit(f"x tools: {what}: {e.filename}: {e.strerror or e}")
    with lock:  # the kernel releases the lock when this process ends, however
        fcntl.flock(lock, fcntl.LOCK_EX)
        yield


# The configure flags of Unicorn's C library: the targets the legacy oracle-unicorn enables, the all-in-one static
# archive the unicorn-engine crate's build script links, installed with the .pc (both default from
# PROJECT_IS_TOP_LEVEL, so they are explicit), no tests, and lib/ rather than GNUInstallDirs' lib64.
UNICORN = "unicorn-engine"  # the download: the crate's source, which holds the C library's
UNICORN_FLAGS = ["-DUNICORN_ARCH=arm;aarch64", "-DBUILD_SHARED_LIBS=OFF", "-DCMAKE_BUILD_TYPE=Release",
                 "-DUNICORN_INSTALL=ON", "-DUNICORN_LEGACY_STATIC_ARCHIVE=ON", "-DUNICORN_BUILD_TESTS=OFF",
                 "-DCMAKE_INSTALL_LIBDIR=lib"]
UNICORN_PC = "lib/pkgconfig/unicorn.pc"


def build_unicorn(dl, native):
    """`./x tools`: Unicorn's C library, static, from the pinned source archive in `dl` into `native/unicorn/` with its
    pkg-config file; nothing when it holds that version. The new build replaces the old only once complete; cmake's
    output goes to a log file next to it."""
    [archive], [d] = checked_downloads(dl, [UNICORN])
    version, dest = d["version"], pathlib.Path(native).absolute() / "unicorn"
    with dir_lock(dest, "Unicorn"):
        if stamped(dest, version, UNICORN_PC):
            return
        log = build_log(dest)
        with scratch(dest, "new") as stage, scratch(dest, "build") as work, open(log, "w") as out:
            print(f"building Unicorn {version} into {dest}; cmake's output: {log}", flush=True)
            src = unpack_tar(UNICORN, archive, work / "src")
            for step, args in (("configure", ["-S", src, "-B", work / "build", *UNICORN_FLAGS,
                                              f"-DCMAKE_INSTALL_PREFIX={stage}"]),
                               ("build", ["--build", work / "build", "--parallel", str(polite_cpus())]),
                               ("install", ["--install", work / "build"])):
                run_step("Unicorn", f"cmake {step}", ["cmake", *args], out, log)
            pc = stage / UNICORN_PC
            if not pc.is_file():
                sys.exit(f"x tools: Unicorn: cmake --install wrote no {UNICORN_PC}, see {log}")
            pc.write_text(pc.read_text().replace(str(stage), str(dest)))  # its libdir and includedir name the stage
            (stage / "VERSION").write_text(f"{version}\n")
            replace_dir(stage, dest)


def build_log(dest):
    """The log file of the build of `dest`, next to it."""
    return dest.with_name(f"{dest.name}-build.log")


@contextlib.contextmanager
def scratch(dest, kind):
    """A new temporary directory next to `dest` (the same file system, so a rename moves it into place), removed
    with what is left in it at the end."""
    path = pathlib.Path(tempfile.mkdtemp(dir=dest.parent, prefix=f".{dest.name}-{kind}-"))
    try:
        yield path
    finally:
        shutil.rmtree(path, ignore_errors=True)


def run_step(what, step, argv, out, log, cwd=None, env=None):
    """`argv` at the lowest priority in `cwd` with the environment `env` (this one's by default), its output into the
    open file `out` (the file `log`); a failure ends the process with one line naming `what`, the step, and the log."""
    out.flush()
    try:
        code = subprocess.run([*POLITE_PREFIX, *map(str, argv)], cwd=cwd, env=env, stdin=subprocess.DEVNULL, stdout=out,
                              stderr=subprocess.STDOUT).returncode
    except OSError as e:
        sys.exit(f"x tools: {what}: {step}: {e.strerror or e}")
    if code:
        sys.exit(f"x tools: {what}: {step} failed with exit code {code}, see {log}")


def unpack_tar(what, archive, into):
    """The one top directory of the tar `archive`, unpacked below `into` through unpack_filter. An archive that can't
    be unpacked (a member the filter refuses included) or has another number of top directories ends the process
    with one line naming `what`."""
    try:
        with tarfile.open(archive) as tar:
            tar.extractall(into, filter=unpack_filter)
    except (OSError, tarfile.TarError) as e:
        sys.exit(f"x tools: {what}: {archive}: {first_line(e)}")
    return one_top(what, archive, into)


def unpack_filter(member, dest):
    """tarfile's `data` filter (it refuses a member, hard link, or symbolic link that leaves `dest`, an absolute
    name, and device files and FIFOs), except that a symbolic link to an absolute path is skipped: QEMU's source holds
    one (roms/edk2/EmulatorPkg/Unix/Host/X11IncludeHack, to /opt/X11/include) in a part the build doesn't use."""
    if member.issym() and member.linkname.startswith("/"):
        return None
    return tarfile.data_filter(member, dest)


def unpack_zip(what, archive, into):
    """The one top directory of the zip `archive`, unpacked below `into` (zipfile drops absolute paths and `..`);
    errors as unpack_tar."""
    try:
        with zipfile.ZipFile(archive) as z:
            z.extractall(into)
    except (OSError, zipfile.BadZipFile) as e:
        sys.exit(f"x tools: {what}: {archive}: {first_line(e)}")
    return one_top(what, archive, into)


def one_top(what, archive, into):
    """The one entry of the directory `into`, which must be a directory."""
    tops = list(pathlib.Path(into).iterdir())
    if len(tops) != 1 or not tops[0].is_dir() or tops[0].is_symlink():
        sys.exit(f"x tools: {what}: {archive} holds {len(tops)} top entries, not one directory")
    return tops[0]


def first_line(error):
    """The first line of the message of `error` (tarfile's open error lists every method it tried, one per line)."""
    return (str(error).splitlines() or [type(error).__name__])[0]


def stamped(dest, stamp, program):
    """Whether `dest` holds `program` and its VERSION holds `stamp` and a newline."""
    version = dest / "VERSION"
    return (dest / program).exists() and version.is_file() and version.read_text() == f"{stamp}\n"


def link_programs(bin_dir, programs):
    """A symbolic link in `bin_dir` (created with its parents) to each of `programs`, named like it; a link or file of
    that name is replaced."""
    bin_dir = pathlib.Path(bin_dir)
    bin_dir.mkdir(parents=True, exist_ok=True)
    for target in programs:
        replace_file(bin_dir / target.name, lambda tmp, target=target: tmp.symlink_to(target))


ARM, QEMU, SOFTFLOAT, TESTFLOAT = "arm-gnu-toolchain", "qemu-src", "berkeley-softfloat", "berkeley-testfloat"
# The configure flags of the native QEMU `./x tools` builds: Arm system emulation (`./x bench-reference` on
# mps2-an505), TCG plugins, no docs, and no -Werror for a newer host compiler. This build is the only QEMU; the
# container has none.
QEMU_FLAGS = ["--target-list=arm-softmmu", "--enable-plugins", "--disable-docs", "--disable-werror"]
QEMU_PROGRAM = "bin/qemu-system-arm"
TESTFLOAT_PROGRAM = "bin/testfloat_gen"
BERKELEY_BUILD = "build/Linux-x86_64-GCC"  # the build directory of SoftFloat and TestFloat for this host
RENODE = "renode-portable"  # ./x bench-reference's Renode
RENODE_PROGRAM = "renode"
BENCH_UNICORN_SOURCE = "tools/bench/unicorn/run.c"  # ./x bench-reference's Unicorn runner
# The bench peripherals of membench-registers (specs/planned/memory-access/bench-peripherals-competitors.md): their C
# model, which QEMU's device, the Unicorn runner, and Renode (through the library) share, and QEMU's device.
BENCH_PERIPHERALS = "tools/bench/peripherals"
BENCH_MODEL = qemu_tree.MODEL
BENCH_QEMU_DEVICE = qemu_tree.DEVICE
BENCH_LIBRARY = "libbench_peripherals.so"
NATIVE_BUILDS = [ARM, QEMU, SOFTFLOAT, TESTFLOAT, UNICORN, RENODE]  # the downloads of the native builds


def checked_downloads(dl, names):
    """([the checked archive (checked_download) of each download], [its entry]) of the downloads NAMES of
    env/versions.toml, in that order."""
    entries = downloads(ROOT / "env/versions.toml", names)
    return [checked_download(dl, d) for d in entries], entries


def install_arm_toolchain(dl, native, bin_dir):
    """`./x tools`: the Arm GNU toolchain from its archive in `dl` into `native/arm-gnu-toolchain-<version>/` (the tree
    below the archive's top directory), each program of its bin/ linked from `bin_dir`. The archive's sha256 is
    checked first; a matching VERSION unpacks nothing, else the new tree replaces the old whole."""
    [archive], [d] = checked_downloads(dl, [ARM])
    dest = pathlib.Path(native).absolute() / f"{ARM}-{d['version']}"
    with dir_lock(dest, "Arm toolchain"):
        if not stamped(dest, d["version"], "bin"):
            print(f"unpacking the Arm GNU toolchain {d['version']} into {dest}", flush=True)
            with scratch(dest, "new") as work:
                top = unpack_tar(ARM, archive, work / "unpacked")
                (top / "VERSION").write_text(f"{d['version']}\n")
                replace_dir(top, dest)
        link_programs(bin_dir, sorted((dest / "bin").iterdir()))


def build_qemu(dl, native, bin_dir):
    """`./x tools`: QEMU's `qemu-system-arm` with the bench peripherals' device, built from its source archive in `dl`
    into a tree keyed by the device's and the C model's hash, `native/qemu-<version>-bench-<hash>/` (qemu_tree.tree),
    so a worktree with another device builds its own beside it; linked from `bin_dir` (without `-device` every such
    binary is the archive's). The archive's sha256 is checked first; a matching VERSION builds nothing. configure's
    prefix is the destination and `make install` writes below a DESTDIR, so the build replaces the destination only
    once complete; the tools' output goes to a log file next to it."""
    [archive], [d] = checked_downloads(dl, [QEMU])
    version = d["version"]
    dest = qemu_tree.tree(pathlib.Path(native).absolute(), version, ROOT / BENCH_PERIPHERALS)
    stamp = qemu_tree.stamp(version, ROOT / BENCH_PERIPHERALS)
    with dir_lock(dest, "QEMU"):
        if not stamped(dest, stamp, QEMU_PROGRAM):
            log = build_log(dest)
            with scratch(dest, "build") as work, open(log, "w") as out:
                print(f"building QEMU {version} into {dest} (takes a while); the build's output: {log}", flush=True)
                src, staged = unpack_tar(QEMU, archive, work / "src"), work / "install"
                add_bench_device(src)
                run_step("QEMU", "configure", ["./configure", f"--prefix={dest}", *QEMU_FLAGS], out, log, cwd=src)
                run_step("QEMU", "make", ["make", f"-j{polite_cpus()}"], out, log, cwd=src)
                run_step("QEMU", "make install", ["make", "install", f"DESTDIR={staged}"], out, log, cwd=src)
                tree = staged / dest.relative_to(dest.anchor)
                if not (tree / QEMU_PROGRAM).is_file():
                    sys.exit(f"x tools: QEMU: make install wrote no {QEMU_PROGRAM}, see {log}")
                (tree / "VERSION").write_text(f"{stamp}\n")
                replace_dir(tree, dest)
        link_programs(bin_dir, [dest / QEMU_PROGRAM])


def files_hash(names):
    """The sha256 of the files NAMES of BENCH_PERIPHERALS, each with its name."""
    return qemu_tree.files_hash(names, ROOT / BENCH_PERIPHERALS)


def add_bench_device(src):
    """QEMU's source tree `src` with the bench peripherals' device and their C model in hw/misc/, listed in its
    meson.build: `-device bench-peripherals` adds them to any machine, and without it QEMU is the archive's."""
    misc = src / "hw/misc"
    for name in [BENCH_QEMU_DEVICE, *BENCH_MODEL]:
        shutil.copy2(ROOT / BENCH_PERIPHERALS / name, misc / name)
    with open(misc / "meson.build", "a") as f:
        f.write(f"system_ss.add(files('{BENCH_QEMU_DEVICE}', '{BENCH_MODEL[0]}'))\n")


def build_testfloat(dl, native, bin_dir):
    """`./x tools`: Berkeley TestFloat's `testfloat_gen` on SoftFloat with the Arm VFP NaNs, built from their zip
    archives in `dl` into `native/testfloat-<version>/bin/`, linked from `bin_dir`. Both sha256 are checked first;
    a VERSION naming both versions builds nothing. Failure and replacement as build_qemu."""
    archives, entries = checked_downloads(dl, [SOFTFLOAT, TESTFLOAT])
    stamp = " ".join(f"{d['name']}-{d['version']}" for d in entries)
    dest = pathlib.Path(native).absolute() / f"testfloat-{entries[1]['version']}"
    with dir_lock(dest, "TestFloat"):
        if not stamped(dest, stamp, TESTFLOAT_PROGRAM):
            log = build_log(dest)
            with scratch(dest, "build") as work, open(log, "w") as out:
                print(f"building TestFloat {entries[1]['version']} into {dest}; the build's output: {log}", flush=True)
                soft, test = (unpack_zip(d["name"], a, work / d["name"]) for a, d in zip(archives, entries))
                side = work / "side"  # side by side, as TestFloat's Makefile wants SoftFloat (../../../SoftFloat-3e)
                side.mkdir()
                soft, test = soft.rename(side / soft.name), test.rename(side / test.name)
                jobs = f"-j{polite_cpus()}"
                run_step("TestFloat", "make SoftFloat", ["make", "-C", soft / BERKELEY_BUILD,
                                                         "SPECIALIZE_TYPE=ARM-VFPv2", jobs], out, log)
                run_step("TestFloat", "make testfloat_gen", ["make", "-C", test / BERKELEY_BUILD, "testfloat_gen",
                                                             jobs], out, log)
                built = test / BERKELEY_BUILD / "testfloat_gen"
                if not built.is_file():
                    sys.exit(f"x tools: TestFloat: make wrote no testfloat_gen, see {log}")
                stage = work / "dest"
                (stage / "bin").mkdir(parents=True)
                shutil.copy2(built, stage / TESTFLOAT_PROGRAM)
                (stage / "VERSION").write_text(f"{stamp}\n")
                replace_dir(stage, dest)
        link_programs(bin_dir, [dest / TESTFLOAT_PROGRAM])


def install_renode(dl, native):
    """`./x tools`: Renode's portable release from its archive in `dl` into `native/renode-<version>/` (the tree below
    the archive's top directory), for `./x bench-reference`. The archive's sha256 is checked first; a matching VERSION unpacks
    nothing, else the new tree replaces the old whole."""
    [archive], [d] = checked_downloads(dl, [RENODE])
    dest = pathlib.Path(native).absolute() / f"renode-{d['version']}"
    with dir_lock(dest, "Renode"):
        if not stamped(dest, d["version"], RENODE_PROGRAM):
            print(f"unpacking Renode {d['version']} into {dest}", flush=True)
            with scratch(dest, "new") as work:
                top = unpack_tar(RENODE, archive, work / "unpacked")
                if not (top / RENODE_PROGRAM).is_file():
                    sys.exit(f"x tools: Renode: {archive} holds no {RENODE_PROGRAM}")
                (top / "VERSION").write_text(f"{d['version']}\n")
                replace_dir(top, dest)


def build_bench_unicorn(native):
    """`./x tools`: the competitor benchmark's Unicorn runner, tools/bench/unicorn/run.c, compiled with the host's cc
    against the Unicorn of build_unicorn into `native/bench-unicorn/run`; nothing when its VERSION holds the hash of the
    source and Unicorn's version. Outside the Cargo workspace, so the gate doesn't depend on it."""
    native = pathlib.Path(native).absolute()
    unicorn, dest = native / "unicorn", native / "bench-unicorn"
    stamp = bench_unicorn_stamp(ROOT / BENCH_UNICORN_SOURCE, unicorn / "VERSION")
    with dir_lock(dest, "bench-unicorn"):
        if stamped(dest, stamp, "run"):
            return
        log = build_log(dest)
        model = ROOT / BENCH_PERIPHERALS
        with scratch(dest, "new") as stage, open(log, "w") as out:
            run_step("bench-unicorn", "cc", ["cc", "-O2", "-std=c11", "-Wall", "-Wextra", "-Werror",
                                             f"-I{unicorn / 'include'}", f"-I{model}", ROOT / BENCH_UNICORN_SOURCE,
                                             model / BENCH_MODEL[0], unicorn / "lib/libunicorn.a", "-lpthread",
                                             "-lm", "-o", stage / "run"], out, log)
            (stage / "VERSION").write_text(f"{stamp}\n")
            replace_dir(stage, dest)


def bench_unicorn_stamp(source, unicorn_version):
    """The VERSION of the Unicorn runner: the sha256 of its source, of the bench peripherals' C model it links, and the
    version of the Unicorn it links."""
    digest = hashlib.sha256(pathlib.Path(source).read_bytes()).hexdigest()
    return f"{digest} model {files_hash(BENCH_MODEL)} unicorn {pathlib.Path(unicorn_version).read_text().strip()}"


def build_bench_peripherals(native):
    """`./x tools`: the bench peripherals' C model as the library that Renode's peripheral calls through P/Invoke,
    compiled with the host's cc into a directory keyed by the model's hash, `native/bench-peripherals-<hash>/`
    (qemu_tree.library_dir), so a worktree with another model builds its own beside it; nothing when its VERSION holds
    the model's hash."""
    dest = qemu_tree.library_dir(pathlib.Path(native).absolute(), ROOT / BENCH_PERIPHERALS)
    stamp = files_hash(BENCH_MODEL)
    with dir_lock(dest, "bench-peripherals"):
        if stamped(dest, stamp, BENCH_LIBRARY):
            return
        log = build_log(dest)
        model = ROOT / BENCH_PERIPHERALS
        with scratch(dest, "new") as stage, open(log, "w") as out:
            run_step("bench-peripherals", "cc", ["cc", "-O2", "-std=c11", "-Wall", "-Wextra", "-Werror", "-shared",
                                                 "-fPIC", f"-I{model}", model / BENCH_MODEL[0], "-o",
                                                 stage / BENCH_LIBRARY], out, log)
            (stage / "VERSION").write_text(f"{stamp}\n")
            replace_dir(stage, dest)


def replace_dir(new, path):
    """Puts the directory `new` in place of `path`: the old one moves aside, the new one in, and the old one goes. A
    rename that fails puts the old one back and ends the process with one line. The caller holds the
    dir_lock of `path`, so no other `./x tools` renames there at the same time."""
    old = path.with_name(f".{path.name}-old")
    shutil.rmtree(old, ignore_errors=True)
    try:
        if path.exists():
            os.rename(path, old)
        try:
            os.rename(new, path)
        except OSError:
            if old.exists():
                os.rename(old, path)
            raise
    except OSError as e:
        sys.exit(f"x tools: replacing {path}: {e.strerror or e}")
    shutil.rmtree(old, ignore_errors=True)


def cpu_weight(shares):
    """The cgroup v2 cpu.weight that crun gives a container with --cpu-shares=`shares` (crun's
    convert_shares_to_weight, a quadratic in log2: 2 -> 1, 1024 -> 100, 262144 -> 10000)."""
    l = math.log2(shares)
    return math.ceil(10 ** ((l * l + 125 * l) / 612 - 7 / 34))


def scope_command(argv, unit):
    """`argv` in the systemd user scope `unit`, with the share of the machine a polite container gets
    (env_command): its memory cap without swap, its CPU weight, and the lowest CPU and I/O priority. A small host
    refuses."""
    mem = polite_memory_bytes()
    return ["systemd-run", "--user", "--scope", "--unit", unit, "--quiet", "--collect",
            "-p", f"MemoryMax={mem}", "-p", "MemorySwapMax=0", "-p", f"CPUWeight={cpu_weight(CPU_SHARES)}",
            *POLITE_PREFIX, *argv]


def cargo_command(argv, unit):
    """`cargo argv` in the scope `unit` (scope_command)."""
    return scope_command(["cargo", *argv], unit)


def gate_command(args, unit):
    """tools/gate/gate.py with `args` (none: the gate; `check`: the check) under uv in the scope `unit`
    (scope_command), as `./x cargo` runs cargo."""
    return scope_command(["uv", "run", "--no-project", "--script", str(ROOT / "tools/gate/gate.py"), *args], unit)


def cargo_env(base):
    """The environment of `./x cargo`: a copy of `base` with the polite containers' jobs unless it sets its own, the
    native tools first on PATH."""
    env = dict(base)
    env.setdefault("CARGO_BUILD_JOBS", str(polite_cpus()))
    env["PATH"] = prepend(CACHE / "bin", base.get("PATH"))
    return env


def prepend(directory, search_path):
    """The search path `search_path` (None or empty: no path) with `directory` first."""
    return os.pathsep.join([str(directory), *([search_path] if search_path else [])])


SCOPE_STOP_TIMEOUT = 60  # seconds `systemctl --user stop` has to end a scope


def stop_scope(unit, what="cargo"):
    """Stops the scope `unit` of `./x what`. A failed stop is said in one line; its exit status is not checked,
    because the scope may have ended on its own just before."""
    try:
        subprocess.run(["systemctl", "--user", "stop", f"{unit}.scope"], stdout=subprocess.DEVNULL,
                       stderr=subprocess.DEVNULL, timeout=SCOPE_STOP_TIMEOUT)
    except (OSError, subprocess.TimeoutExpired) as e:
        print(f"x {what}: stopping {unit}.scope failed: {e}", file=sys.stderr)


def new_unit(what):
    """A systemd unit name of its own for one run of `./x what`."""
    return f"sim-{what}-{os.getpid()}-{uuid.uuid4().hex[:8]}"


def cargo_code(argv):
    """`./x cargo ARGS`: native cargo in a scope of its own (cargo_command); its exit code (scope_code)."""
    unit = new_unit("cargo")
    cmd = cargo_command(argv, unit)
    return scope_code(cmd, unit, "cargo")


def scope_code(cmd, unit, what):
    """The exit code of the scope command `cmd` of the unit `unit`, run in cargo_env. On SIGINT, SIGTERM, or SIGHUP
    this stops the scope, so nothing of the run keeps running, and exits with 128 + the signal. `what`: the command
    its error lines name (`x <what>: ...`)."""
    def on_signal(signum, _frame):
        sys.exit(128 + signum)  # the finally below stops the scope

    for sig in (signal.SIGTERM, signal.SIGINT, signal.SIGHUP):
        signal.signal(sig, on_signal)
    try:
        proc = subprocess.Popen(cmd, env=cargo_env(os.environ))
    except OSError as e:  # no systemd-run
        print(f"x {what}: {cmd[0]}: {e.strerror or e}", file=sys.stderr)
        return 1
    try:
        code = proc.wait()
        return 128 - code if code < 0 else code
    finally:
        if proc.poll() is None:  # leaving on a signal or an error
            stop_scope(unit, what)
            try:
                proc.wait(timeout=CLIENT_END_TIMEOUT)
            except subprocess.TimeoutExpired:  # the scope did not take it along
                proc.kill()
                proc.wait()


HW_LOCK = "fw-probe"  # the CodeHydra lock of the driver module (hardware/fw/README.md)
# The checkout's own lock: CodeHydra's lock belongs to the workspace, but `ch lock run` releases it when its process
# ends, so a second `./x hw` of the same checkout could lose fw-probe while the first still flashes.
HW_CHECKOUT_LOCK = "target/hw.lock"
HW_OPTS = ["-v", "/dev/bus/usb:/dev/bus/usb", "--security-opt", "label=disable"]
# Runs under `ch lock run` on the host: marks the start in the status file, runs the podman command, records its exit
# status. No status file after `ch` returns means `ch` did not run the command (lock refused or a `ch` error).
HW_WRAPPER = 's=$1; shift; : > "$s"; "$@"; echo $? > "$s"'
LOCK_START_TIMEOUT = 30  # seconds from starting `ch` to the wrapper's start mark; the started command has no limit
LOCK_START_POLL = 0.05  # seconds between two looks for the start mark


def hw_code(argv):
    """`./x hw CMD`: CMD in the dev container with the host's USB devices, under the lock fw-probe and the checkout's
    lock HW_CHECKOUT_LOCK; its exit code."""
    ch = shutil.which("ch")
    if ch is None:
        print(f"x hw: no `ch` on the host; ./x hw runs under the CodeHydra lock {HW_LOCK}", file=sys.stderr)
        return 1
    try:
        (ROOT / "target").mkdir(exist_ok=True)
        lock = open(ROOT / HW_CHECKOUT_LOCK, "a")
    except OSError as e:  # for example target/ is a file
        print(f"x hw: {e.filename}: {e.strerror or e}", file=sys.stderr)
        return 1
    with lock:  # the kernel releases the lock when this process ends, however
        try:
            fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
        except BlockingIOError:
            print(f"x hw: another ./x hw of this checkout holds {HW_CHECKOUT_LOCK}", file=sys.stderr)
            return 1
        return hw_locked_code(ch, argv)


def hw_locked_code(ch, argv):
    """hw_code once the checkout's lock is held. The status file is fresh per call, so one that a killed run left
    never reads as this run's."""
    cmd, name = env_command(argv, opts=HW_OPTS, low_priority=False)
    with tempfile.TemporaryDirectory(dir=ROOT / "target", prefix="hw-") as tmp:
        status = pathlib.Path(tmp) / "status"
        relay = StartRelay(status)
        try:
            run_container([ch, "lock", "run", HW_LOCK, shlex.join(argv or ["bash"]), "--no-wait", "--",
                           "sh", "-c", HW_WRAPPER, "sh", str(status), *cmd], name, relay)
        except StartTimeout:
            print(f"x hw: `ch lock run` did not start the command within {LOCK_START_TIMEOUT} s", file=sys.stderr)
            return 1
        if not status.exists():
            print(f"x hw: lock {HW_LOCK} not taken: {relay.ch_error()}", file=sys.stderr)
            return 1
        relay.flush()  # held output of a start mark that appeared only after ch's stderr ended; usually nothing
        if not (code := status.read_text().strip()):
            print("x hw: the command ended without an exit status", file=sys.stderr)
            return 1
        return int(code)


class StartTimeout(Exception):
    """`ch` ran LOCK_START_TIMEOUT without starting the command; run_container's cleanup then ends it."""


class StartRelay:
    """Passes the stderr of `ch lock run` through once the command started (its status file exists) and holds back
    what came before: `ch`'s own error, which hw_code turns into one line. Raises StartTimeout when the start takes
    longer than LOCK_START_TIMEOUT, also when `ch` closes its stderr before the start and then neither exits nor starts
    the command. The deadline bounds only the start: once the status file exists, the command runs without a limit."""
    def __init__(self, started):
        self.started, self.held = started, b""

    def __call__(self, proc):
        fd = proc.stderr.fileno()
        deadline = time.monotonic() + LOCK_START_TIMEOUT
        while not self.started.exists():
            if (left := deadline - time.monotonic()) <= 0:
                raise StartTimeout
            if select.select([fd], [], [], min(left, LOCK_START_POLL))[0]:
                if not (chunk := os.read(fd, 1 << 16)):
                    return self.wait_exit(proc, deadline)  # ch's stderr ended before the start: a refusal or an error
                self.held += chunk
        self.flush()
        while chunk := os.read(fd, 1 << 16):
            sys.stderr.buffer.write(chunk)
            sys.stderr.buffer.flush()

    def wait_exit(self, proc, deadline):
        """After ch's stderr ended: returns once ch exits or the command starts; run_container waits for the end."""
        while not self.started.exists():
            if (left := deadline - time.monotonic()) <= 0:
                raise StartTimeout
            try:
                proc.wait(timeout=min(left, LOCK_START_POLL))
                return
            except subprocess.TimeoutExpired:
                pass

    def flush(self):
        sys.stderr.buffer.write(self.held)
        sys.stderr.buffer.flush()
        self.held = b""

    def ch_error(self):
        """The `error` of ch's JSON error line, else its last line of text."""
        lines = self.held.decode(errors="replace").strip().splitlines()
        if not lines:
            return "ch ran nothing and said nothing"
        try:
            return str(json.loads(lines[-1])["error"])
        except (ValueError, KeyError, TypeError):
            return lines[-1]


def gate_code(args, check=False):
    """`./x gate` (`check` False) or `./x check` (True): tools/gate/gate.py natively, in a scope of its own
    (gate_command); its exit code (scope_code). Neither takes an argument."""
    if args:
        print(f"x {'check' if check else 'gate'}: takes no argument", file=sys.stderr)
        return 1
    unit = new_unit("gate")
    return scope_code(gate_command(["check"] if check else [], unit), unit, "check" if check else "gate")


def bench_code(args):
    """`./x bench ARGS`: tools/bench/bench.py natively, in a scope of its own like the gate; its exit code."""
    unit = new_unit("bench")
    cmd = scope_command(["uv", "run", "--no-project", "python", "-B", str(ROOT / "tools/bench/bench.py"), *args], unit)
    return scope_code(cmd, unit, "bench")


def tool_test_argvs(root, paths):
    """One unittest discovery per test location, each under uv: without PATHS every directory under ROOT/tools holding a
    `test_*.py` outside any testdata/ directory, with PATHS each file as its directory and its name, each directory with
    `test_*.py`. A path that doesn't exist is a one-line error, exit 1."""
    if paths:
        resolved = [pathlib.Path(p).resolve() for p in paths]
        if missing := [p for p, r in zip(paths, resolved) if not r.exists()]:
            sys.exit(f"test-tools: no such path: {missing[0]}")
        locations = [(p.parent, p.name) if p.is_file() else (p, "test_*.py") for p in resolved]
    else:
        tools = pathlib.Path(root) / "tools"
        locations = [(d, "test_*.py") for d in sorted({p.parent for p in tools.rglob("test_*.py")
                                                         if "testdata" not in p.relative_to(tools).parts})]
    return [["uv", "run", "--no-project", "python", "-B", "-m", "unittest", "discover", "-s", str(d), "-p", pattern]
            for d, pattern in locations]


def test_tools_code(paths):
    """`./x test-tools [PATH...]`: every argv of tool_test_argvs (run_tool_tests); 1 when any failed or timed out, else
    0."""
    return 1 if run_tool_tests(tool_test_argvs(ROOT, paths), ROOT) else 0


def run_tool_tests(argvs, cwd):
    """The test directories (the `-s` of each argv of tool_test_argvs) whose run failed or timed out. Every argv runs
    in `cwd` to its end or to TOOL_TEST_TIMEOUT, in a session of its own, so a timeout kills its whole process group
    (uv and the Python it starts)."""
    failed = []
    for argv in argvs:
        where = argv[argv.index("-s") + 1]
        proc = subprocess.Popen(argv, cwd=cwd, stdin=subprocess.DEVNULL, start_new_session=True)
        try:
            if proc.wait(timeout=TOOL_TEST_TIMEOUT) != 0:
                failed.append(where)
        except subprocess.TimeoutExpired:
            os.killpg(proc.pid, signal.SIGKILL)
            proc.wait()
            print(f"test-tools: {where}: timeout after {TOOL_TEST_TIMEOUT} s", file=sys.stderr, flush=True)
            failed.append(where)
    return failed


PERF_OPTS = ["--security-opt", f"seccomp={ROOT / 'env/seccomp-perf.json'}", "--security-opt", "label=disable"]


# The vectors' board side (hardware/fw): the runner's target and the host binary vectors-oracle, built and run in the
# dev container under ./x hw.
VECTORS_RUNNER_TARGET = "thumbv8m.main-none-eabihf"
VECTORS_RUNNER = f"{TARGET}/{VECTORS_RUNNER_TARGET}/release/vectors-runner"


def vectors_hw_command(args):
    """The shell command `./x hw` runs for vectors-oracle ARGS: the runner built for its target and the host binary run
    from hardware/fw, on tests/vectors."""
    build = ["cargo", "build", "--release", "--quiet", "--locked", "-p", "vectors-runner", "--target",
             VECTORS_RUNNER_TARGET]
    run = ["cargo", "run", "--release", "--quiet", "--locked", "-p", "vectors-oracle", "--", *args, "--root",
           str(ROOT / "tests/vectors"), "--runner", VECTORS_RUNNER]
    return ["bash", "-c", f"cd {shlex.quote(str(ROOT / 'hardware/fw'))} && {shlex.join(build)} && {shlex.join(run)}"]


def vectors_code(rest):
    """`./x vectors ARGS`: the ISA vectors on tests/vectors. `inputs`, `expect`, and `list` run the binary `sim-vectors`
    natively by `./x cargo run` in the release profile in the repository's root; `record [--class C] [--all] [--verify]`
    runs vectors-oracle on the board under `./x hw`, its self-test first; `gen [--class C]` runs inputs, record, then
    expect. Its exit code, the first that isn't 0."""
    os.chdir(ROOT)
    native = ["run", "--release", "--quiet", "--locked", "-p", "sim-vectors", "--bin", "sim-vectors", "--"]
    cmd, args = (rest[0], rest[1:]) if rest else ("", [])
    if cmd == "record":
        return hw_code(vectors_hw_command(["record", *args]))
    if cmd != "gen":
        return cargo_code([*native, *rest])
    at = args.index("--class") + 1 if "--class" in args else None
    if at == len(args):
        sys.exit("x vectors gen: --class needs a class")
    classes = args[at] if at else "all"
    steps = [lambda: cargo_code([*native, "inputs", "--class", classes]),
             lambda: hw_code(vectors_hw_command(["record", *args])),
             lambda: cargo_code([*native, "expect", "--class", classes])]
    for step in steps:
        if code := step():
            return code
    return 0


def fuzz_code(rest):
    """`./x fuzz SECONDS`: the fuzzer of the translator's cut properties, the example `fuzz` of sim-engine, built and
    run by `./x cargo run` in the fuzz profile; its exit code. The fuzzer checks the arguments."""
    os.chdir(ROOT)
    return cargo_code(["run", "--profile", "fuzz", "--quiet", "--locked", "-p", "sim-engine", "--example", "fuzz",
                       "--", *rest])


BENCH_END_TIMEOUT = 60  # seconds reference.py has, after a SIGTERM, to kill its runs and end


def bench_reference_code(rest):
    """`./x bench-reference ARGS`: tools/bench/reference.py natively and at normal priority (it measures wall time), with
    the native tools first on PATH, in a session of its own; its exit code. On SIGINT, SIGTERM, or SIGHUP this sends
    SIGTERM to that session's process group (the script then kills its runs' process groups), waits BENCH_END_TIMEOUT,
    then SIGKILLs the group, and exits with 128 + the signal."""
    def on_signal(signum, _frame):
        sys.exit(128 + signum)  # the finally below ends reference.py

    for sig in (signal.SIGTERM, signal.SIGINT, signal.SIGHUP):
        signal.signal(sig, on_signal)
    argv = ["uv", "run", "--no-project", "python", "-B", str(ROOT / "tools/bench/reference.py"), *rest]
    proc = subprocess.Popen(argv, cwd=ROOT, env=cargo_env(os.environ), start_new_session=True)
    try:
        code = proc.wait()
        return 128 - code if code < 0 else code
    finally:
        if proc.poll() is None:  # leaving on a signal
            for sig in (signal.SIGTERM, signal.SIGINT, signal.SIGHUP):
                signal.signal(sig, signal.SIG_IGN)
            with contextlib.suppress(ProcessLookupError):
                os.killpg(proc.pid, signal.SIGTERM)
            try:
                proc.wait(timeout=BENCH_END_TIMEOUT)
            except subprocess.TimeoutExpired:
                with contextlib.suppress(ProcessLookupError):
                    os.killpg(proc.pid, signal.SIGKILL)
                proc.wait()


def perf_command(rest):
    """(argv, podman opts) of `./x perf ARGS`: perf in the perf-enabled container (a seccomp profile that allows
    perf_event_open, no SELinux label). A polite container; user-space events only (host
    perf_event_paranoid = 2)."""
    if not rest:
        sys.exit("usage: ./x perf stat|record|report|annotate|... ARGS (perf in the container; user-space events, e.g. -e instructions:u)")
    return ["perf", *rest], PERF_OPTS


def mutants_run(rest):
    """`./x mutants --base REF [--group NAME]...`: tools/gate/mutants.py in this process, with the native cargo-mutants
    of `./x tools`; its exit code."""
    import mutants  # noqa: E402 (loaded when used)
    return mutants.main(rest)


def main():
    args = sys.argv[1:]
    if not args or args[0] in ("-h", "--help"):
        print(__doc__)
        return
    cmd, rest = args[0], args[1:]
    if cmd == "env":
        if rest[:1] == ["--tag"]:
            print(image())
        elif rest[:1] == ["--build"]:
            build()
        else:
            run_in_env(rest)
    elif cmd == "hw":
        sys.exit(hw_code(rest))
    elif cmd == "tools" and not rest:
        bin_dir, dl, native = CACHE / "bin", CACHE / "dl", CACHE / "native"
        versions = ROOT / "env/versions.toml"
        names = [*VALE_HOME_DOWNLOADS, *NATIVE_TOOLS, *NATIVE_BUILDS]
        subprocess.run([sys.executable, "-I", str(ROOT / "env/fetch.py"), *names], check=True)
        # every download is checked before the first change, so a bad one leaves the cache as it was
        for d in downloads(versions, names):
            checked_download(dl, d)
        install_vale_home(dl, CACHE / "vale")
        print(f"installed Vale's styles and dictionaries into {CACHE / 'vale'}")
        print(f"installed into {bin_dir}: {' '.join(install_tools(dl, bin_dir))}")
        build_unicorn(dl, native)
        build_bench_unicorn(native)
        build_bench_peripherals(native)
        install_renode(dl, native)
        for install in (install_arm_toolchain, build_qemu, build_testfloat):
            install(dl, native, bin_dir)
        print(f"installed into {bin_dir}: arm-none-eabi-*, qemu-system-arm, testfloat_gen")
        print(f"installed into {native}: renode-*, bench-unicorn, bench-peripherals (./x bench-reference)")
    elif cmd == "cargo":
        sys.exit(cargo_code(rest))
    elif cmd == "gate":
        sys.exit(gate_code(rest))
    elif cmd == "check":
        sys.exit(gate_code(rest, check=True))
    elif cmd == "bench":
        sys.exit(bench_code(rest))
    elif cmd == "bench-reference":
        sys.exit(bench_reference_code(rest))
    elif cmd == "test-tools":
        sys.exit(test_tools_code(rest))
    elif cmd == "mutants":
        sys.exit(mutants_run(rest))
    elif cmd == "corpus":
        run_in_env(["python3", "-I", str(ROOT / "corpus/build.py"), *rest], env=[f"SIM_ENV_IMAGE={image()}"])
    elif cmd == "vectors":
        sys.exit(vectors_code(rest))
    elif cmd == "fuzz":
        sys.exit(fuzz_code(rest))
    elif cmd == "perf":
        argv, opts = perf_command(rest)
        run_in_env(argv, opts=opts)
    else:
        sys.exit(f"unknown command {cmd!r}; see ./x --help")


if __name__ == "__main__":
    main()
