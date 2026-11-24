#!/usr/bin/env -S uv run --no-project --script
"""Project task runner.

  ./x env [--tag | --build] [CMD...]   run CMD in the pinned dev container (builds the image once per definition)
  ./x hw [CMD...]                      run CMD like ./x env, with the host's USB devices, under the lock fw-probe
  ./x tools                            install the native tools (mold, nextest, vale, ...) into ~/.cache/sim-dev/bin,
                                       Vale's styles and dictionaries into ~/.cache/sim-dev/vale, build Unicorn's
                                       C library into ~/.cache/sim-dev/native/unicorn, and install the Arm GNU
                                       toolchain and build QEMU and TestFloat into ~/.cache/sim-dev/native, their
                                       programs linked from ~/.cache/sim-dev/bin
  ./x cargo ARGS...                    native cargo in a systemd scope with the polite share of the machine
  ./x gate --tier T [--base REF] --plan FILE...
                                       the checks that must hold for a tree to land, natively in the scope of
                                       ./x cargo; target/gate-summary.txt
  ./x test-tools [PATH...]             the tool tests: every tools/ directory with tests, or the given files and dirs
  ./x hook stop                        the Claude Code stop hook (tools/hooks/hooks.py): its input on stdin, its
                                       decision on stdout; .claude/settings.json runs it
  ./x merge MILESTONE_FILE             under the CodeHydra lock main-merge: bring origin/main in, run the gate's
                                       milestone tier with --plan MILESTONE_FILE on that exact commit, and push it
                                       to main as a fast-forward
  ./x mutants --base REF               mutation run on the Rust changed since REF, the input of the feature review
  ./x corpus [SUITE...] [--jobs N]     build the pinned firmware corpus into /cache/corpus (skips cached keys)
  ./x vectors gen --class C --count N --seed S   L1: generate vectors, run Unicorn + QEMU, store agreeing ones
  ./x vectors check                    L1: re-run all stored vectors on both oracles (oracle regression)
  ./x vectors probe [--out FILE]       L1: oracle capability probes (FP, NOCP, stack limit)
  ./x bench [--build] [OPTIONS]        competitor benchmark (legacy/tools/bench/README.md); --build: firmware only
  ./x perf stat|record|annotate ARGS   perf in the perf-enabled container (user-space events; env/README.md)
  ./x perf-baseline                    recapture tools/gate/perf-baseline.json, the speed baseline of the gate

The image tag is a content hash of the environment definition (env/Containerfile, env/versions.toml,
env/python-requirements.lock, env/fetch.py). Any checkout - including old branches and worktrees - computes
its own tag and gets the matching image; it is built only if missing.
"""
import contextlib, fcntl, hashlib, json, math, os, pathlib, re, select, shlex, shutil, signal, subprocess, sys, tarfile
import tempfile, time, tomllib, zipfile
import uuid

ROOT = pathlib.Path(__file__).resolve().parent
sys.path.insert(0, str(ROOT / "tools/gate"))  # for the imports of mutants_run and perf_baseline_run
ENV_FILES = ["env/Containerfile", "env/versions.toml", "env/python-requirements.lock", "env/fetch.py"]
CACHE = pathlib.Path.home() / ".cache" / "sim-dev"
IMAGE = "localhost/sim-env"
BENCH_MEMORY = "8g"  # fixed memory limit of the benchmark container
TOOL_TEST_TIMEOUT = 3600  # seconds, of the tool tests of one directory
GIT_TIMEOUT = 600  # seconds, of each git command of `./x merge` (a fetch or push talks to the remote)
COMMIT_ID = re.compile(r"[0-9a-f]{40}")
# The worktree's target/ is mounted here and is every build's CARGO_TARGET_DIR: build state naming the target
# directory (CMake caches, generated sources, OUT_DIR paths in binaries) and the perf binaries are then the same in
# every worktree.
TARGET = "/target"


def tag(root=None):
    """The image tag of the environment definition of the tree `root` (this checkout when None): a content hash of
    ENV_FILES."""
    root = ROOT if root is None else pathlib.Path(root)
    h = hashlib.sha256()
    for f in ENV_FILES:
        h.update(f.encode() + b"\0" + (root / f).read_bytes() + b"\0")
    return h.hexdigest()[:16]


def image(root=None):
    """The image name of the tree `root` (this checkout when None); also the key of its firmware corpus."""
    return f"{IMAGE}:{tag(root)}"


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


def host_cores(cores):
    """Cores the host keeps of `cores`: an eighth, at least 1."""
    return max(cores // 8, 1)


def host_memory(total):
    """RAM bytes the host keeps of `total`: a quarter, at least 2 GiB."""
    return max(total // 4, 2 << 30)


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


def run_in_env(argv, env=(), opts=(), share=True, low_priority=True):
    sys.exit(run_in_env_code(argv, env, opts, share, low_priority))


def run_in_env_code(argv, env=(), opts=(), share=True, low_priority=True):
    """Run argv in the dev container; its exit code. See env_command."""
    return run_container(*env_command(argv, env, opts, share, low_priority))


def env_command(argv, env=(), opts=(), share=True, low_priority=True):
    """(podman command, container name) of argv in the dev container. share: the container gets its share of the
    machine (polite_memory_bytes, polite_cpus); low_priority: the processes run at the lowest CPU and I/O priority
    (POLITE_PREFIX). Only the benchmark container opts out of both (it needs the whole machine), and `./x hw` out of the
    priority (the tools' timeouts must not starve behind a gate)."""
    mem = polite_memory_bytes() if share else None  # a small host refuses before anything starts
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
    if share:
        cmd += [f"--cpu-shares={CPU_SHARES}", f"--memory={mem}", f"--memory-swap={mem}"]  # no container swap
        if not any(e.startswith("CARGO_BUILD_JOBS=") for e in env):
            cmd += ["-e", f"CARGO_BUILD_JOBS={polite_cpus()}"]
    cmd.append(image())
    cmd += (POLITE_PREFIX if low_priority else []) + (argv or ["bash"])
    return cmd, name


CLIENT_END_TIMEOUT = 5  # seconds the client process has after SIGTERM before SIGKILL


def run_container(cmd, name, relay=None, stop=None, env=None):
    """Run the podman command, or with `name` None another command (`./x merge`'s `ch`); if this client is terminated
    (SIGTERM, SIGINT, SIGHUP) or fails, call STOP, by default the removal of the container `name`, so that nothing
    keeps running without a client, then end the process: SIGTERM, and SIGKILL after CLIENT_END_TIMEOUT. relay: called
    with the process, its stderr a pipe, until the pipe's end; without it, the command writes to this stderr. env: the
    command's environment (this process's by default). Returns the exit code."""
    def remove():
        subprocess.run(["podman", "rm", "-f", "-t", "0", name], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL,
                       timeout=60)

    def on_signal(signum, _frame):
        sys.exit(128 + signum)  # the finally below removes the container

    for sig in (signal.SIGTERM, signal.SIGINT, signal.SIGHUP):
        signal.signal(sig, on_signal)
    proc = subprocess.Popen(cmd, stderr=subprocess.PIPE if relay else None, env=env)
    try:
        if relay:
            relay(proc)
        return proc.wait()
    finally:
        if proc.poll() is None:  # leaving on a signal or an error: the container goes, then the podman client
            (stop or remove)()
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


# The configure flags of Unicorn's C library: the targets oracle-unicorn enables (legacy/crates/oracle-unicorn/
# Cargo.toml), the all-in-one static archive its build script links, installed with the .pc (both default from
# PROJECT_IS_TOP_LEVEL, so they are explicit), no tests, and lib/ rather than GNUInstallDirs' lib64.
UNICORN_FLAGS = ["-DUNICORN_ARCH=arm;aarch64", "-DBUILD_SHARED_LIBS=OFF", "-DCMAKE_BUILD_TYPE=Release",
                 "-DUNICORN_INSTALL=ON", "-DUNICORN_LEGACY_STATIC_ARCHIVE=ON", "-DUNICORN_BUILD_TESTS=OFF",
                 "-DCMAKE_INSTALL_LIBDIR=lib"]
UNICORN_PC = "lib/pkgconfig/unicorn.pc"


def unicorn_version(lock):
    """The version of the package `unicorn-engine` in the Cargo.lock at `lock`."""
    versions = [p["version"] for p in tomllib.loads(pathlib.Path(lock).read_text()).get("package", [])
                if p["name"] == "unicorn-engine"]
    if len(versions) != 1:
        sys.exit(f"x tools: {lock} holds {len(versions)} versions of unicorn-engine, not one")
    return versions[0]


def cargo_registry(environ=os.environ):
    """The unpacked crate sources of cargo's home: CARGO_HOME of `environ` when set, else its default ~/.cargo."""
    return pathlib.Path(environ.get("CARGO_HOME") or pathlib.Path.home() / ".cargo") / "registry/src"


def unicorn_source(version, registry=None):
    """The source directory of the crate unicorn-engine `version` in the cargo registry `registry` (None: the one
    of cargo_registry)."""
    registry = cargo_registry() if registry is None else registry
    if found := sorted(pathlib.Path(registry).glob(f"*/unicorn-engine-{version}")):
        return found[0]
    sys.exit(f"x tools: no source of unicorn-engine {version} in {registry}; `./x cargo fetch` in legacy/ gets it")


def build_unicorn(src, dest, version):
    """Unicorn's C library `version` from its source `src`, static, installed into `dest` with its pkg-config file;
    nothing when `dest` already holds that version. The new build replaces `dest` only once it is complete, and a
    failed one leaves `dest` as it was; cmake's output goes to a log file next to `dest`. A second `./x tools` waits
    for the lock `<dest>.lock` next to `dest`, then finds the version built and does nothing."""
    dest = pathlib.Path(dest)
    with dir_lock(dest, "Unicorn"):
        if not ((dest / UNICORN_PC).is_file() and (dest / "VERSION").is_file()
                and (dest / "VERSION").read_text().strip() == version):
            build_unicorn_locked(src, dest, version)


def build_unicorn_locked(src, dest, version):
    """build_unicorn's build, once its lock is held."""
    log = build_log(dest)
    with scratch(dest, "new") as stage, scratch(dest, "build") as work, open(log, "w") as out:
        print(f"building Unicorn {version} into {dest}; cmake's output: {log}", flush=True)
        for step, args in (("configure", ["-S", str(src), "-B", str(work), *UNICORN_FLAGS,
                                          f"-DCMAKE_INSTALL_PREFIX={stage}"]),
                           ("build", ["--build", str(work), "--parallel", str(polite_cpus())]),
                           ("install", ["--install", str(work)])):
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


def run_step(what, step, argv, out, log, cwd=None):
    """`argv` at the lowest priority in `cwd`, its output into the open file `out` (the file `log`); a failure ends
    the process with one line naming `what`, the step, and the log."""
    out.flush()
    try:
        code = subprocess.run([*POLITE_PREFIX, *map(str, argv)], cwd=cwd, stdin=subprocess.DEVNULL, stdout=out,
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
# The Containerfile's configure flags of QEMU: Arm system emulation (the L1 oracle on mps2-an505, ./x bench), TCG
# plugins, no docs, and no -Werror for a newer host compiler.
QEMU_FLAGS = ["--target-list=arm-softmmu", "--enable-plugins", "--disable-docs", "--disable-werror"]
QEMU_PROGRAM = "bin/qemu-system-arm"
TESTFLOAT_PROGRAM = "bin/testfloat_gen"
BERKELEY_BUILD = "build/Linux-x86_64-GCC"  # the build directory of SoftFloat and TestFloat for this host
NATIVE_BUILDS = [ARM, QEMU, SOFTFLOAT, TESTFLOAT]  # the downloads of install_arm_toolchain, build_qemu, build_testfloat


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
    """`./x tools`: QEMU's `qemu-system-arm` built from its source archive in `dl` into `native/qemu-<version>/`,
    linked from `bin_dir`. The archive's sha256 is checked first; a matching VERSION builds nothing. configure's
    prefix is the destination and `make install` writes below a DESTDIR, so the build replaces the destination only
    once complete; the tools' output goes to a log file next to it."""
    [archive], [d] = checked_downloads(dl, [QEMU])
    version, dest = d["version"], pathlib.Path(native).absolute() / f"qemu-{d['version']}"
    with dir_lock(dest, "QEMU"):
        if not stamped(dest, version, QEMU_PROGRAM):
            log = build_log(dest)
            with scratch(dest, "build") as work, open(log, "w") as out:
                print(f"building QEMU {version} into {dest} (takes a while); the build's output: {log}", flush=True)
                src, staged = unpack_tar(QEMU, archive, work / "src"), work / "install"
                run_step("QEMU", "configure", ["./configure", f"--prefix={dest}", *QEMU_FLAGS], out, log, cwd=src)
                run_step("QEMU", "make", ["make", f"-j{polite_cpus()}"], out, log, cwd=src)
                run_step("QEMU", "make install", ["make", "install", f"DESTDIR={staged}"], out, log, cwd=src)
                tree = staged / dest.relative_to(dest.anchor)
                if not (tree / QEMU_PROGRAM).is_file():
                    sys.exit(f"x tools: QEMU: make install wrote no {QEMU_PROGRAM}, see {log}")
                (tree / "VERSION").write_text(f"{version}\n")
                replace_dir(tree, dest)
        link_programs(bin_dir, [dest / QEMU_PROGRAM])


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


def link_unicorn_pc(root, cache):
    """Links `root`/target/native/pkgconfig/unicorn.pc, the directory the root .cargo/config.toml puts on
    PKG_CONFIG_PATH for plain cargo and `./x cargo` alike, to the .pc of the native Unicorn in `cache`, once that is
    built; a link to anything else is replaced. Without the cached .pc it changes nothing."""
    pc = pathlib.Path(cache) / "native/unicorn" / UNICORN_PC
    link = pathlib.Path(root) / "target/native/pkgconfig/unicorn.pc"
    if not pc.is_file() or (link.is_symlink() and link.readlink() == pc):
        return
    link.parent.mkdir(parents=True, exist_ok=True)
    replace_file(link, lambda tmp: tmp.symlink_to(pc))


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
    """tools/gate/gate.py with `args` under uv in the scope `unit` (scope_command), as `./x cargo` runs cargo."""
    return scope_command(["uv", "run", "--no-project", "--script", str(ROOT / "tools/gate/gate.py"), *args], unit)


def cargo_env(base):
    """The environment of `./x cargo`: a copy of `base` with the polite containers' jobs unless it sets its own, and
    the native tools first on PATH."""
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
    link_unicorn_pc(ROOT, CACHE)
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
    what came before: `ch`'s own error, which hw_code and merge_code turn into one line. Raises StartTimeout when the start takes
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


def gate_code(args=()):
    """`./x gate ARGS`: tools/gate/gate.py with ARGS natively, in a scope of its own (gate_command); its exit code
    (scope_code), with Unicorn's .pc linked as for `./x cargo` (link_unicorn_pc). The firmware check computes the
    corpus key itself (checks/firmware.py)."""
    unit = new_unit("gate")
    link_unicorn_pc(ROOT, CACHE)
    return scope_code(gate_command(list(args), unit), unit, "gate")


def tool_test_argvs(root, paths):
    """One unittest discovery per test location, each under uv: without PATHS every directory under ROOT/tools holding a
    `test_*.py` outside any testdata/ directory (a test module may share its name with another directory's), with
    PATHS each file as its directory and its name, each directory with `test_*.py`. A location whose directory holds
    TEST_PACKAGES runs with those packages (test_packages). A path that doesn't exist is a one-line error, exit 1."""
    if paths:
        resolved = [pathlib.Path(p).resolve() for p in paths]
        if missing := [p for p, r in zip(paths, resolved) if not r.exists()]:
            sys.exit(f"test-tools: no such path: {missing[0]}")
        locations = [(p.parent, p.name) if p.is_file() else (p, "test_*.py") for p in resolved]
    else:
        tools = pathlib.Path(root) / "tools"
        locations = [(d, "test_*.py") for d in sorted({p.parent for p in tools.rglob("test_*.py")
                                                         if "testdata" not in p.relative_to(tools).parts})]
    return [["uv", "run", "--no-project", *test_packages(root, d), "python", "-B", "-m", "unittest", "discover",
             "-s", str(d), "-p", pattern] for d, pattern in locations]


TEST_PACKAGES = "test-packages.txt"  # in a tool test directory: the packages its tests import, one name per line
PYTHON_LOCK = "env/python-requirements.lock"  # the pinned `name==version` of every package


def test_packages(root, directory):
    """The `--with name==version` options of the packages that TEST_PACKAGES in `directory` names (none without the
    file), each at its version in the PYTHON_LOCK of the tree `root`; a name the lock lacks is a one-line error,
    exit 1."""
    listed = pathlib.Path(directory) / TEST_PACKAGES
    if not listed.is_file():
        return []
    names = [n for line in listed.read_text().splitlines() if (n := line.split("#", 1)[0].strip())]
    lock = (pathlib.Path(root) / PYTHON_LOCK).read_text().splitlines()
    pins = {name.lower(): f"{name}=={version}" for line in lock if "==" in line
            for name, version in [line.strip().split("==", 1)]}
    if missing := [n for n in names if n.lower() not in pins]:
        sys.exit(f"test-tools: {listed}: {missing[0]} is not pinned in {PYTHON_LOCK}")
    return [option for n in names for option in ("--with", pins[n.lower()])]


def test_tools_code(paths):
    """`./x test-tools [PATH...]`: every argv of tool_test_argvs (run_tool_tests); 1 when any failed or timed out, else
    0."""
    return 1 if run_tool_tests(tool_test_argvs(ROOT, paths), ROOT) else 0


def run_tool_tests(argvs, cwd, out=None):
    """The test directories (the `-s` of each argv of tool_test_argvs) whose run failed or timed out. Every argv runs
    in `cwd` to its end or to TOOL_TEST_TIMEOUT, in a session of its own, so a timeout kills its whole process group
    (uv and the Python it starts). OUT: the open file that takes the output and the timeout lines (None: this
    process's stdout and stderr)."""
    failed = []
    for argv in argvs:
        where = argv[argv.index("-s") + 1]
        proc = subprocess.Popen(argv, cwd=cwd, stdin=subprocess.DEVNULL, stdout=out,
                                stderr=None if out is None else subprocess.STDOUT, start_new_session=True)
        try:
            if proc.wait(timeout=TOOL_TEST_TIMEOUT) != 0:
                failed.append(where)
        except subprocess.TimeoutExpired:
            os.killpg(proc.pid, signal.SIGKILL)
            proc.wait()
            print(f"test-tools: {where}: timeout after {TOOL_TEST_TIMEOUT} s", file=sys.stderr if out is None else out,
                  flush=True)
            failed.append(where)
    return failed


STOP_SIGNALS = (signal.SIGTERM, signal.SIGINT, signal.SIGHUP)


def ignoring_signals(work):
    """The result of WORK, run with STOP_SIGNALS ignored, so a second signal (the terminal's, `ch`'s forward, and
    stop_merge_step's can all come) can't cut a clean-up short; the handlers before are back after it."""
    previous = {sig: signal.signal(sig, signal.SIG_IGN) for sig in STOP_SIGNALS}
    try:
        return work()
    finally:
        for sig, handler in previous.items():
            signal.signal(sig, handler)


def merge(root, run_gate):
    """The merge step of `./x merge`, run while `ch` holds MERGE_LOCK (merge_code): (exit code, one line). Brings
    `origin/main` into the branch (a conflict refuses and leaves the branch as it was), runs the gate, and pushes as a
    fast-forward exactly the commit the gate ran on, or nothing. Whatever ends it otherwise (a red gate, a refused push,
    an exception such as the SystemExit of a signal) puts the branch back at the HEAD it had before (restore), so no
    merge commit stays; only a HEAD someone else moved during the gate stays. Any git command that fails refuses: an
    empty HEAD would push `:refs/heads/main`, which deletes main."""
    def git(*args):
        try:
            return subprocess.run(["git", *args], cwd=root, stdin=subprocess.DEVNULL, capture_output=True, text=True,
                                  errors="replace", timeout=GIT_TIMEOUT)
        except subprocess.TimeoutExpired:
            return subprocess.CompletedProcess(args, 124, "", f"timeout after {GIT_TIMEOUT} s")

    def last_line(r):
        lines = (r.stderr or r.stdout).strip().splitlines()
        return lines[-1] if lines else f"exit {r.returncode}"

    def tree():
        """(HEAD, whether the tree is dirty), or (None, the refusal) when git cannot say."""
        if (r := git("status", "--porcelain", "--untracked-files=normal")).returncode:
            return None, f"merge refused: git status failed: {last_line(r)}"
        dirty = r.stdout.strip() != ""
        if (r := git("rev-parse", "HEAD")).returncode:
            return None, f"merge refused: git rev-parse failed: {last_line(r)}"
        head = r.stdout.strip()
        if not COMMIT_ID.fullmatch(head):
            return None, f"merge refused: HEAD is not a commit id: {head!r}"
        return head, dirty

    def bring_in_main():
        """None once origin/main is in HEAD, else the refusal; a merge that stops on a conflict is aborted."""
        if not (r := git("merge", "--no-edit", "origin/main")).returncode:
            return None
        if git("rev-parse", "--quiet", "--verify", "MERGE_HEAD").returncode:  # no merge in progress: nothing changed
            return f"merge refused: git merge failed: {last_line(r)}"
        if (a := git("merge", "--abort")).returncode:
            return f"merge refused: origin/main does not merge cleanly, and git merge --abort failed: {last_line(a)}"
        return f"merge refused: origin/main does not merge cleanly ({last_line(r)}); the branch is as it was"

    def rev(name):
        r = git("rev-parse", "--quiet", "--verify", f"{name}^{{commit}}")
        return r.stdout.strip() if not r.returncode else None

    def made_here(head, start, merged):
        """Whether HEAD is START or what bringing origin/main in made of it: MERGED, or, when an interrupt came before
        the step knew it, a merge commit on START or a fast-forward to origin/main."""
        if head in (start, merged):
            return True
        return merged is None and (rev(f"{head}^1") == start or head == rev("origin/main"))

    def restore(start, merged):
        """Back to START, the HEAD before origin/main came in: a merge in progress is aborted and the merge commit goes
        (`reset --keep`, which keeps an edit and refuses one it would lose). A HEAD the step didn't make (a commit
        someone made meanwhile) stays. None, else the failure."""
        if (head := rev("HEAD")) is None or not made_here(head, start, merged):
            return f"HEAD moved to {head} during the merge, and the branch keeps it"
        if rev("MERGE_HEAD") is not None and (r := git("merge", "--abort")).returncode:
            return f"git merge --abort failed: {last_line(r)}"
        if (r := git("reset", "--quiet", "--keep", start)).returncode:
            return f"git reset --keep failed: {last_line(r)}"
        return None

    if (r := git("fetch", "origin")).returncode:
        return 1, f"merge refused: fetch failed: {last_line(r)}"
    start, dirty = tree()
    if start is None:
        return 1, dirty
    if dirty:
        return 1, "merge refused: uncommitted changes or untracked files"
    kept, commit = False, None  # kept: pushed, or moved by someone else during the gate; commit: the merged HEAD
    try:
        if refusal := bring_in_main():
            return 1, refusal
        commit, dirty = tree()
        if commit is None:
            return 1, dirty
        if code := run_gate():
            return 1, f"merge refused: gate failed (exit {code}); nothing pushed"
        head, dirty = tree()
        if head is None:
            return 1, dirty
        if head != commit or dirty:
            kept = True
            return 1, "merge refused: HEAD moved or the tree went dirty during the gate; nothing pushed"
        if (r := git("push", "origin", f"{commit}:refs/heads/main")).returncode:
            return 1, f"merge refused: push failed: {last_line(r)}; ./x merge again"
        kept = True
        return 0, f"merged {commit}"
    finally:
        if not kept and (failure := ignoring_signals(lambda: restore(start, commit))):
            print(f"x merge: the branch is not back at {start}: {failure}", file=sys.stderr, flush=True)


MERGE_LOCK = "main-merge"  # the CodeHydra lock of every workspace's merge into main (R58)
MERGE_STEP = "merge-step"  # x's internal command: the merge itself, which merge_code runs under MERGE_LOCK
MERGE_LOCK_POLL = 5  # seconds between two tries while another workspace holds MERGE_LOCK (a `ch` call is cheap)
MERGE_LOCK_TIMEOUT = 3 * 3600  # seconds of waiting for MERGE_LOCK, about one milestone gate of each waiting workspace
LOCK_HELD = 5  # the exit code of `ch lock run --no-wait` while another workspace holds the lock
MERGE_STATUS = "SIM_MERGE_STATUS"  # the environment variable of the merge step's status file: its token of the lock
MERGE_STEP_STOP = 120  # seconds an interrupted merge step has to put the branch back


def merge_code(argv):
    """`./x merge MILESTONE_FILE`: the merge step (`x merge-step MILESTONE_FILE`, merge) under `ch lock run
    MERGE_LOCK`, so main can't move from bringing it in to the push. While another workspace holds the lock, a line on
    stderr names it and the holder, and the lock is tried again every MERGE_LOCK_POLL seconds up to MERGE_LOCK_TIMEOUT.
    Its exit code; a refusal before the step runs is one line on stdout (`merge refused: ...`), a wrong call one line
    on stderr."""
    if len(argv) != 1:
        print("x merge: usage: ./x merge MILESTONE_FILE", file=sys.stderr)
        return 1
    ch = shutil.which("ch")
    if ch is None:
        print(f"x merge: no `ch` on the host; ./x merge runs under the CodeHydra lock {MERGE_LOCK}", file=sys.stderr)
        return 1
    deadline, said = time.monotonic() + MERGE_LOCK_TIMEOUT, None
    while True:
        code, error = merge_locked_code(ch, argv[0])
        if error is None:
            return code
        if code != LOCK_HELD:
            print(f"merge refused: lock {MERGE_LOCK} not taken: {error}", flush=True)
            return 1
        if time.monotonic() + MERGE_LOCK_POLL > deadline:
            print(f"merge refused: lock {MERGE_LOCK} still held after {MERGE_LOCK_TIMEOUT} s: {error}", flush=True)
            return 1
        if error != said:
            print(f"x merge: waiting for lock {MERGE_LOCK}: {error}", file=sys.stderr, flush=True)
            said = error
        time.sleep(MERGE_LOCK_POLL)


def merge_locked_code(ch, milestone):
    """One try of the merge step under MERGE_LOCK: (its exit code, None) once it ran, else (ch's exit code, ch's error)
    when `ch` did not start it. `ch` runs the step itself, with the path of a fresh status file in MERGE_STATUS (the
    token without which the step refuses); the step writes its pid there when it starts and its exit code when it
    ends. When this process is interrupted, the step gets SIGTERM and its end is awaited (stop_merge_step) before `ch`
    is ended, so the lock is held until the branch is back."""
    try:
        (ROOT / "target").mkdir(exist_ok=True)
    except OSError as e:  # for example target/ is a file
        return 1, f"{e.filename}: {e.strerror or e}"
    with tempfile.TemporaryDirectory(dir=ROOT / "target", prefix="merge-") as tmp:
        status = pathlib.Path(tmp) / "status"
        relay = StartRelay(status)
        step = [sys.executable, str(ROOT / "x"), MERGE_STEP, milestone]
        env = {**os.environ, MERGE_STATUS: str(status)}
        try:
            code = run_container([ch, "lock", "run", MERGE_LOCK, f"merge {milestone}", "--no-wait", "--", *step], None,
                                 relay, stop=lambda: stop_merge_step(status), env=env)
        except StartTimeout:
            return 1, f"`ch lock run` did not start the merge within {LOCK_START_TIMEOUT} s"
        if not status.exists():
            return code, relay.ch_error()
        relay.flush()
        if len(words := status.read_text().split()) != 2:
            print("merge refused: the merge step ended without an exit status", flush=True)
            return 1, None
        return int(words[1]), None


def stop_merge_step(status):
    """SIGTERM to the merge step whose pid the file STATUS holds, then wait up to MERGE_STEP_STOP for its exit code
    there: the step puts the branch back before it ends (merge)."""
    words = status.read_text().split() if status.exists() else []
    if not words:
        return
    with contextlib.suppress(ProcessLookupError):  # gone already: nothing to stop
        os.kill(int(words[0]), signal.SIGTERM)
    deadline = time.monotonic() + MERGE_STEP_STOP
    while len(status.read_text().split()) < 2 and time.monotonic() < deadline:
        time.sleep(LOCK_START_POLL)


def merge_step_code(milestone):
    """`x merge-step MILESTONE_FILE`, the step merge_code runs under the lock: merge with the milestone gate, its line on
    stdout, its exit code. Without MERGE_STATUS (a direct call, which holds no lock) one line and exit 1; the variable
    only guards against calling the step by mistake, since anyone can set it. A signal ends it through SystemExit and
    ignores the signals after it, so merge puts the branch back; the status file gets the exit code however it ends."""
    if not (status := os.environ.get(MERGE_STATUS)):
        print(f"merge refused: ./x {MERGE_STEP} runs only under ./x merge, which holds the lock {MERGE_LOCK}")
        return 1
    status = pathlib.Path(status)
    write_status(status, f"{os.getpid()}\n")

    def on_signal(signum, _frame):
        for sig in STOP_SIGNALS:
            signal.signal(sig, signal.SIG_IGN)
        sys.exit(128 + signum)

    for sig in STOP_SIGNALS:
        signal.signal(sig, on_signal)
    code = 1
    try:
        code, line = merge(ROOT, lambda: gate_code(["--tier", "milestone", "--plan", milestone]))
        print(line, flush=True)
    except SystemExit as e:
        code = e.code if isinstance(e.code, int) else 1
        raise
    finally:
        ignoring_signals(lambda: write_status(status, f"{os.getpid()}\n{code}\n"))
    return code


def write_status(status, text):
    """TEXT into the status file STATUS in one step (a rename), so its reader never sees half of it."""
    temporary = status.with_name(status.name + ".tmp")
    temporary.write_text(text)
    os.replace(temporary, status)


PERF_OPTS = ["--security-opt", f"seccomp={ROOT / 'env/seccomp-perf.json'}", "--security-opt", "label=disable"]


def bench(rest):
    """Firmware build in the normal dev container; the benchmark itself in a container with a fixed memory
    limit, no CPU quota, and a seccomp profile that additionally allows perf_event_open (only here). SELinux
    labeling is disabled for this container: container_t may not open perf events."""
    env = [f"SIM_ENV_IMAGE={image()}"]
    if rest[:1] == ["--build"]:
        run_in_env(["python3", "-I", str(ROOT / "legacy/bench/build.py"), *rest[1:]], env=env)
    opts = ["--memory", BENCH_MEMORY, "--memory-swap", BENCH_MEMORY, *PERF_OPTS]
    run_in_env(["python3", "-I", str(ROOT / "legacy/tools/bench/bench.py"), *rest], env=env, opts=opts, share=False, low_priority=False)


def vectors_command(rest):
    """The argv of `./x vectors ARGS`: the L1 tool `l1` of `oracle-unicorn`, a crate of the legacy workspace, through
    its manifest, since the root has no Cargo.toml (the container mounts the repository at its own path)."""
    return ["cargo", "run", "-q", "--manifest-path", str(ROOT / "legacy/Cargo.toml"), "-p", "oracle-unicorn",
            "--bin", "l1", "--", *rest]


def perf_command(rest):
    """(argv, podman opts) of `./x perf ARGS`: perf in the perf-enabled container of `./x bench` (seccomp profile that
    allows perf_event_open, no SELinux label). A polite container; user-space events only (host
    perf_event_paranoid = 2)."""
    if not rest:
        sys.exit("usage: ./x perf stat|record|report|annotate|... ARGS (perf in the container; user-space events, e.g. -e instructions:u)")
    return ["perf", *rest], PERF_OPTS


def mutants_run(rest):
    """`./x mutants --base REF`: tools/gate/mutants.py in this process, with the native cargo-mutants of `./x tools`;
    its exit code."""
    import mutants  # noqa: E402 (loaded when used)
    return mutants.main(rest)


def perf_baseline_run():
    """`./x perf-baseline`: tools/gate/cgprofile.py's capture of the speed baseline, in this process."""
    import cgprofile  # noqa: E402 (loaded when used)
    cgprofile.main(["--write-baseline"])


def hook_code(rest):
    """`./x hook NAME`: tools/hooks/hooks.py in this process, the hook input on stdin (undecodable bytes replaced, so
    the hook fails open on them); its outputs, and its exit code."""
    sys.path.insert(0, str(ROOT / "tools/hooks"))
    import hooks  # noqa: E402 (loaded when used)
    code, out, err = hooks.run(rest, sys.stdin.buffer.read().decode(errors="replace"))
    write_quietly(sys.stderr, err)
    write_quietly(sys.stdout, out)
    return code


def write_quietly(stream, text):
    """Write TEXT to STREAM and flush it. A closed pipe ends the writing quietly: the null device takes the stream's
    file descriptor, so the flush at the exit succeeds (tooling guidelines)."""
    try:
        stream.write(text)
        stream.flush()
    except BrokenPipeError:
        devnull = os.open(os.devnull, os.O_WRONLY)
        os.dup2(devnull, stream.fileno())
        os.close(devnull)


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
        bin_dir = CACHE / "bin"
        version = unicorn_version(ROOT / "legacy/Cargo.lock")  # a missing source refuses before the first change
        src = unicorn_source(version)
        dl, native = CACHE / "dl", CACHE / "native"
        # every download is checked before the first change, so a bad one leaves the cache as it was; Vale's home
        # first, as install_vale_home runs first
        versions = ROOT / "env/versions.toml"
        for d in [*vale_home_downloads(versions), *native_tools(versions), *downloads(versions, NATIVE_BUILDS)]:
            checked_download(dl, d)
        install_vale_home(dl, CACHE / "vale")
        print(f"installed Vale's styles and dictionaries into {CACHE / 'vale'}")
        print(f"installed into {bin_dir}: {' '.join(install_tools(dl, bin_dir))}")
        build_unicorn(src, native / "unicorn", version)
        for install in (install_arm_toolchain, build_qemu, build_testfloat):
            install(dl, native, bin_dir)
        print(f"installed into {bin_dir}: arm-none-eabi-*, qemu-system-arm, testfloat_gen")
    elif cmd == "cargo":
        sys.exit(cargo_code(rest))
    elif cmd == "gate":
        sys.exit(gate_code(rest))
    elif cmd == "test-tools":
        sys.exit(test_tools_code(rest))
    elif cmd == "hook":
        sys.exit(hook_code(rest))
    elif cmd == "merge":
        sys.exit(merge_code(rest))
    elif cmd == MERGE_STEP and len(rest) == 1:
        sys.exit(merge_step_code(rest[0]))
    elif cmd == "mutants":
        sys.exit(mutants_run(rest))
    elif cmd == "corpus":
        run_in_env(["python3", "-I", str(ROOT / "corpus/build.py"), *rest], env=[f"SIM_ENV_IMAGE={image()}"])
    elif cmd == "vectors":
        run_in_env(vectors_command(rest))
    elif cmd == "bench":
        bench(rest)
    elif cmd == "perf":
        argv, opts = perf_command(rest)
        run_in_env(argv, opts=opts)
    elif cmd == "perf-baseline":
        perf_baseline_run()
    else:
        sys.exit(f"unknown command {cmd!r}; see ./x --help")


if __name__ == "__main__":
    main()
