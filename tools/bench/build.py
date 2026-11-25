#!/usr/bin/env python3
"""The benchmark ELFs of the CPU-only machine (specs/planned/cortex-m-core/benchmarks.md), taken from
legacy/bench/build.py: CoreMark and the 19 kernels of Embench-IoT 1.0, built natively with the pinned
arm-none-eabi-gcc that `./x tools` installs.

  tools/bench/build.py

CoreMark and Embench are fetched at the commits of sources/manifest.toml (coremark-git, embench-iot-git) into the
source cache ~/.cache/sim-dev/cache/src-aside/<name>-<commit> (the container's /cache/src-aside); only the compiler
and the linker run on them. The ELFs go to ~/.cache/sim-dev/bench/<key>/<benchmark>.elf with a manifest.json; the key
is the sha256 of bench/firmware/, this script, both commits, and the compiler's version, so a cached key is never
rebuilt. It prints the directory; the gate and its speed check import this file and call `elf_dir()`. A failure is one
line on stderr (BuildError for an importer), the failed command's output in
target/bench-build.log, and exit 1.
"""
import hashlib, json, pathlib, shutil, subprocess, sys, tomllib, uuid

ROOT = pathlib.Path(__file__).resolve().parents[2]
FW = ROOT / "bench/firmware"
CACHE = pathlib.Path.home() / ".cache" / "sim-dev"
SOURCES = CACHE / "cache" / "src-aside"
OUT = CACHE / "bench"
GCC = CACHE / "bin" / "arm-none-eabi-gcc"
LOG = ROOT / "target" / "bench-build.log"
TARGET = "cpu-only"  # the platform layer, bench/firmware/targets/<TARGET>/
CFLAGS = ["-mcpu=cortex-m33", "-mthumb", "-mfloat-abi=soft", "-O2", "-g", "-std=gnu11", "-Wall", "-Wextra",
          "-Werror", "-ffreestanding", "-fno-common"]
LDFLAGS = ["-nostartfiles", "--specs=nano.specs", "-Wl,--gc-sections", "-Wl,--no-warn-rwx-segments"]
COREMARK_FILES = ["core_list_join.c", "core_main.c", "core_matrix.c", "core_state.c", "core_util.c"]
COREMARK_ITERATIONS = 10
# Embench's CPU_MHZ: 1, a workload, never a score (the note); WARMUP_HEAT is Embench's default.
EMBENCH_DEFINES = {"CPU_MHZ": 1, "WARMUP_HEAT": 1}
EMBENCH_KERNELS = ["aha-mont64", "crc32", "cubic", "edn", "huffbench", "matmult-int", "minver", "nbody",
                   "nettle-aes", "nettle-sha256", "nsichneu", "picojpeg", "qrduino", "sglib-combined", "slre", "st",
                   "statemate", "ud", "wikisort"]
COMMAND_TIMEOUT = 600  # seconds, of each command


class BuildError(Exception):
    """A failed step: its one line."""


def pin(source_id):
    """(url, commit) of the source SOURCE_ID of sources/manifest.toml."""
    sources = tomllib.loads((ROOT / "sources/manifest.toml").read_text())["source"]
    entry = next(s for s in sources if s["id"] == source_id)
    return entry["url"], entry["revision"].split()[0]


def run(cmd, cwd=None):
    """The stdout of CMD; a failure writes its output to LOG and raises a BuildError."""
    cmd = [str(c) for c in cmd]
    try:
        r = subprocess.run(cmd, cwd=cwd, stdin=subprocess.DEVNULL, capture_output=True, text=True,
                           timeout=COMMAND_TIMEOUT)
    except (OSError, subprocess.TimeoutExpired) as e:
        raise BuildError(f"{cmd[0]}: {e}") from None
    if r.returncode:
        LOG.parent.mkdir(exist_ok=True)
        LOG.write_text(f"$ {' '.join(cmd)}\n{r.stdout}{r.stderr}")
        raise BuildError(f"{pathlib.Path(cmd[0]).name} exit {r.returncode} (output in {LOG.relative_to(ROOT)})")
    return r.stdout


def hash_tree(d):
    h = hashlib.sha256()
    for p in sorted(x for x in d.rglob("*") if x.is_file()):
        h.update(str(p.relative_to(d)).encode() + b"\0" + p.read_bytes() + b"\0")
    return h.hexdigest()


def cache_key(coremark, embench, gcc):
    blob = json.dumps({"firmware": hash_tree(FW), "build": hashlib.sha256(pathlib.Path(__file__).read_bytes()).hexdigest(),
                       "coremark": coremark, "embench": embench, "gcc": gcc}, sort_keys=True)
    return hashlib.sha256(blob.encode()).hexdigest()


def fetch_git(name, url, commit):
    """The source at COMMIT, fetched aside and moved into the source cache in one rename, so an entry that is there
    is whole (legacy/bench/build.py, corpus/build.py)."""
    dest = SOURCES / f"{name}-{commit}"
    if dest.exists():
        return dest
    tmp = dest.with_name(f".tmp-{dest.name}-{uuid.uuid4().hex[:8]}")
    tmp.mkdir(parents=True)
    try:
        run(["git", "init", "-q"], cwd=tmp)
        run(["git", "remote", "add", "origin", url], cwd=tmp)
        run(["git", "fetch", "-q", "--depth", "1", "origin", commit], cwd=tmp)
        run(["git", "checkout", "-q", "--detach", "FETCH_HEAD"], cwd=tmp)
        try:
            tmp.rename(dest)
        except OSError:
            if not (dest / ".git").exists():
                raise
    finally:
        shutil.rmtree(tmp, ignore_errors=True)
    return dest


def link(elf, srcs, objs, incs, defs, libs=()):
    """ELF from our sources SRCS (with our warnings) and the objects OBJS, on the platform layer TARGET."""
    run([GCC, *CFLAGS, *defs, *(f"-I{i}" for i in incs), *srcs, *objs, *LDFLAGS, f"-L{FW / 'common'}",
         "-T", FW / "targets" / TARGET / "memory.ld", f"-Wl,-Map={elf.with_suffix('.map')}", "-o", elf, *libs])


def compile_upstream(srcs, defs, incs, objdir):
    """Objects of third-party sources, compiled unmodified and without our warnings (their warnings are upstream's)."""
    objdir.mkdir(parents=True, exist_ok=True)
    flags = [f for f in CFLAGS if f not in ("-Wall", "-Wextra", "-Werror")]
    objs = []
    for src in srcs:
        obj = objdir / f"{src.stem}.o"
        run([GCC, *flags, "-w", *defs, *(f"-I{i}" for i in incs), "-c", src, "-o", obj])
        objs.append(obj)
    return objs


def build(stage, coremark, embench):
    """Every ELF into STAGE: coremark.elf and <kernel>.elf."""
    common = [FW / "common/startup.c", FW / "common/bench.c"]
    defs = [f"-DITERATIONS={COREMARK_ITERATIONS}", f'-DCOMPILER_FLAGS="{" ".join(CFLAGS)}"']
    link(stage / "coremark.elf", [*common, FW / "coremark-port/core_portme.c", *(coremark / f for f in COREMARK_FILES)],
         [], [FW / "coremark-port", coremark, FW / "common"], defs)
    defs = [f"-D{k}={v}" for k, v in EMBENCH_DEFINES.items()]
    for kernel in EMBENCH_KERNELS:
        kdir = embench / "src" / kernel
        incs = [kdir, embench / "support", FW / "common"]
        objs = compile_upstream([*sorted(kdir.glob("*.c")), embench / "support/beebsc.c"], defs, incs,
                                stage / "obj" / kernel)
        link(stage / f"{kernel}.elf", [*common, FW / "embench-port/port.c"], objs, incs, defs, ["-lm"])
    shutil.rmtree(stage / "obj")


def elf_dir():
    """The directory of the ELFs, built unless their key is cached. Raises BuildError or OSError."""
    if not GCC.exists():
        raise BuildError(f"no {GCC}; ./x tools installs it")
    gcc = run([GCC, "--version"]).splitlines()[0]
    (url, commit), (embench_url, embench_commit) = pin("coremark-git"), pin("embench-iot-git")
    key = cache_key(commit, embench_commit, gcc)
    dest = OUT / key
    if not (dest / "manifest.json").exists():
        coremark = fetch_git("coremark", url, commit)
        embench = fetch_git("embench-iot", embench_url, embench_commit)
        stage = OUT / f".tmp-{key}-{uuid.uuid4().hex[:8]}"
        stage.mkdir(parents=True)
        try:
            build(stage, coremark, embench)
            manifest = {"key": key, "gcc": gcc, "cflags": CFLAGS, "ldflags": LDFLAGS,
                        "coremark": {"repo": url, "commit": commit, "iterations": COREMARK_ITERATIONS},
                        "embench": {"repo": embench_url, "commit": embench_commit, "defines": EMBENCH_DEFINES},
                        "elfs": {p.stem: hashlib.sha256(p.read_bytes()).hexdigest() for p in sorted(stage.glob("*.elf"))}}
            (stage / "manifest.json").write_text(json.dumps(manifest, indent=1) + "\n")
            try:
                stage.rename(dest)
            except OSError:
                if not (dest / "manifest.json").exists():  # another build of this key moved in first: keep it
                    raise
        finally:
            shutil.rmtree(stage, ignore_errors=True)
    return dest


if __name__ == "__main__":
    sys.dont_write_bytecode = True
    try:
        print(elf_dir(), flush=True)
    except (BuildError, OSError) as e:
        sys.exit(f"bench build: {e}")
