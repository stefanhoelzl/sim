"""QEMU's `qemu-system-arm` with the bench device, for `./x bench-reference`, built from its source archive. One
device, DEVICE, over two models: membench's bench peripherals (MODEL) and sigbench's bench blocks (SIG_MODEL,
specs/planned/connections/sigbench-competitors.md), whose model includes K5's edge list SIG_EDGES from the firmware's
directory. Its tree is keyed by the hash of the device and both models, `<cache>/native/qemu-<version>-bench-<hash>`
(tree), beside the archive's plain `native/qemu-<version>`, so worktrees with another device, or none, keep their own
QEMU in the shared cache and never rebuild each other's (specs/planned/memory-access/bench-peripherals-competitors.md).
The C models' library (bench_peripherals.py) is keyed by both models' hash the same way,
`native/bench-peripherals-<hash>` (library_dir). Without `-device bench-peripherals` every such binary is the
archive's; this build is the only QEMU, the container has none."""
import hashlib, pathlib, shutil, sys

TOOLS = str(pathlib.Path(__file__).resolve().parents[1])
if TOOLS not in sys.path:  # run as a script: tools/, for the package tool
    sys.path.insert(0, TOOLS)
from tool import fetch, install  # noqa: E402
from tool.install import ToolError  # noqa: E402

ROOT = pathlib.Path(__file__).resolve().parents[2]
PERIPHERALS = ROOT / "tools/bench/peripherals"
FIRMWARE = ROOT / "bench/firmware/sigbench"
MODEL = ["bench_peripherals.c", "bench_peripherals.h"]
DEVICE = "qemu-bench-peripherals.c"
SIG_MODEL = ["sig_peripherals.c", "sig_peripherals.h"]
SIG_EDGES = "sig_edges.h"  # in FIRMWARE: chain.c and sig_peripherals.c include it
NATIVE = fetch.CACHE / "native"
BIN = fetch.CACHE / "bin"
PROGRAM = "bin/qemu-system-arm"
NAME = "qemu-src"
# The configure flags: Arm system emulation (`./x bench-reference` on mps2-an505), TCG plugins, no docs, and no
# -Werror for a newer host compiler.
FLAGS = ["--target-list=arm-softmmu", "--enable-plugins", "--disable-docs", "--disable-werror"]


def files_hash(names, directory=PERIPHERALS):
    """The sha256 of the files NAMES of DIRECTORY, each with its name."""
    h = hashlib.sha256()
    for name in names:
        h.update(name.encode() + b"\0" + (directory / name).read_bytes() + b"\0")
    return h.hexdigest()


def sources_hash(names, directory=PERIPHERALS, firmware=FIRMWARE):
    """The sha256 of the files NAMES of DIRECTORY and of the edge list SIG_EDGES of FIRMWARE."""
    return hashlib.sha256(f"{files_hash(names, directory)} {files_hash([SIG_EDGES], firmware)}".encode()).hexdigest()


def version():
    """QEMU's version, env/versions.toml's qemu-src."""
    return fetch.pin(NAME)["version"]


def tree(native=None, qemu_version=None, directory=PERIPHERALS, firmware=FIRMWARE):
    """The install tree of QEMU with this checkout's device and models, in `native` (NATIVE)."""
    digest = sources_hash([DEVICE, *MODEL, *SIG_MODEL], directory, firmware)
    return pathlib.Path(native or NATIVE) / f"qemu-{qemu_version or version()}-bench-{digest[:16]}"


def library_stamp(directory=PERIPHERALS, firmware=FIRMWARE):
    """The library's VERSION: the hash of both models and the edge list."""
    return sources_hash([*MODEL, *SIG_MODEL], directory, firmware)


def library_dir(native=None, directory=PERIPHERALS, firmware=FIRMWARE):
    """The directory of the C models' library, libbench_peripherals.so, built from this checkout's models."""
    return pathlib.Path(native or NATIVE) / f"bench-peripherals-{library_stamp(directory, firmware)[:16]}"


def stamp(qemu_version, directory=PERIPHERALS, firmware=FIRMWARE):
    """The tree's VERSION: the version and the full hash of the device and the models."""
    return f"{qemu_version} bench-peripherals {sources_hash([DEVICE, *MODEL, *SIG_MODEL], directory, firmware)}"


def path(cache=None):
    """`qemu-system-arm` of this checkout's tree in the cache root `cache` (NATIVE and BIN), built first where its
    VERSION is missing or names another stamp (build)."""
    native, bin_dir = (NATIVE, BIN) if cache is None else (install.root(cache) / "native", install.root(cache) / "bin")
    dest = tree(native)
    if not install.stamped(dest, stamp(version()), PROGRAM):
        build(native, bin_dir)
    return dest / PROGRAM


def build(native, bin_dir):
    """QEMU with the bench device (add_bench_device) into this checkout's tree in `native`, linked from `bin_dir`;
    nothing when its VERSION holds the stamp. configure's prefix is the destination and `make install` writes below a
    DESTDIR, so the build replaces the destination only once complete; the tools' output goes to a log file next to
    it."""
    qemu_version = version()
    dest, want = tree(native, qemu_version), stamp(qemu_version)
    with install.dir_lock(dest, "QEMU"):
        if not install.stamped(dest, want, PROGRAM):
            archive = fetch.fetch(NAME, pathlib.Path(native).parent)
            log = install.build_log(dest)
            with install.scratch(dest, "build") as work, open(log, "w") as out:
                install.say(f"building QEMU {qemu_version} into {dest} (takes a while); the build's output: {log}")
                src, staged = install.unpack_tar(NAME, archive, work / "src"), work / "install"
                add_bench_device(src)
                install.run_step("QEMU", "configure", ["./configure", f"--prefix={dest}", *FLAGS], out, log, cwd=src)
                install.run_step("QEMU", "make", ["make", f"-j{install.jobs()}"], out, log, cwd=src)
                install.run_step("QEMU", "make install", ["make", "install", f"DESTDIR={staged}"], out, log, cwd=src)
                built = staged / dest.relative_to(dest.anchor)
                if not (built / PROGRAM).is_file():
                    raise ToolError(f"QEMU: make install wrote no {PROGRAM}, see {log}")
                (built / "VERSION").write_text(f"{want}\n")
                install.replace_dir(built, dest)
        install.link_programs(bin_dir, [dest / PROGRAM])


def add_bench_device(src):
    """QEMU's source tree `src` with the bench device, both C models (membench's and sigbench's), and K5's edge list in
    hw/misc/, the device and models listed in its meson.build: `-device bench-peripherals` adds them to any machine,
    and without it QEMU is the archive's."""
    misc = src / "hw/misc"
    for name in [DEVICE, *MODEL, *SIG_MODEL]:
        shutil.copy2(PERIPHERALS / name, misc / name)
    shutil.copy2(FIRMWARE / SIG_EDGES, misc / SIG_EDGES)
    with open(misc / "meson.build", "a") as f:
        f.write(f"system_ss.add(files('{DEVICE}', '{MODEL[0]}', '{SIG_MODEL[0]}'))\n")


if __name__ == "__main__":
    install.main(path)
