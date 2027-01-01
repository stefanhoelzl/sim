"""QEMU's `qemu-system-arm` with the bench device, for `./x bench-reference`, built from its source archive: DEVICE
over the bench board's C model (MODEL; specs/architecture/bench-competitors.md, "The hosts"). Its tree is keyed by the
hash of the device and the model, `<cache>/native/qemu-<version>-bench-<hash>` (tree), beside the archive's plain
`native/qemu-<version>`, so worktrees with another device, or none, keep their own QEMU in the shared cache and never
rebuild each other's. The model's library (bench_peripherals.py) is keyed by the model's hash the same way,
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
DEVICE = "qemu-bench-peripherals.c"
# The files of the bench board's C model, the one list that QEMU's build, the library's, Renode's key, and the C tests
# take; the .c files are its sources (sources).
MODEL = ["bench_board.h", "bench_board_internal.h", "bench_board.c", "bench_clocks.c", "flag.c", "counter.c", "fifo.c",
         "port.c", "timer.c", "converter.c", "clock_block.c", "dma.c", "dma_2d.c", "uart.c",
         "gpio.c"]
NATIVE = fetch.CACHE / "native"
BIN = fetch.CACHE / "bin"
PROGRAM = "bin/qemu-system-arm"
NAME = "qemu-src"
# The configure flags: Arm system emulation (`./x bench-reference` on mps2-an505), TCG plugins, no docs, and no
# -Werror for a newer host compiler.
FLAGS = ["--target-list=arm-softmmu", "--enable-plugins", "--disable-docs", "--disable-werror"]


def sources(directory=PERIPHERALS):
    """The C model's sources."""
    return [directory / name for name in MODEL if name.endswith(".c")]


def files_hash(names, directory=PERIPHERALS):
    """The sha256 of the files NAMES of DIRECTORY, each with its name."""
    h = hashlib.sha256()
    for name in names:
        h.update(name.encode() + b"\0" + (directory / name).read_bytes() + b"\0")
    return h.hexdigest()


def version():
    """QEMU's version, env/versions.toml's qemu-src."""
    return fetch.pin(NAME)["version"]


def tree(native=None, qemu_version=None, directory=PERIPHERALS):
    """The install tree of QEMU with this checkout's device and model, in `native` (NATIVE)."""
    digest = files_hash([DEVICE, *MODEL], directory)
    return pathlib.Path(native or NATIVE) / f"qemu-{qemu_version or version()}-bench-{digest[:16]}"


def library_stamp(directory=PERIPHERALS):
    """The library's VERSION: the hash of the model."""
    return files_hash(MODEL, directory)


def library_dir(native=None, directory=PERIPHERALS):
    """The directory of the C model's library, libbench_peripherals.so, built from this checkout's model."""
    return pathlib.Path(native or NATIVE) / f"bench-peripherals-{library_stamp(directory)[:16]}"


def stamp(qemu_version, directory=PERIPHERALS):
    """The tree's VERSION: the version and the full hash of the device and the model."""
    return f"{qemu_version} bench-peripherals {files_hash([DEVICE, *MODEL], directory)}"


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
    """QEMU's source tree `src` with the bench device and the board's C model in hw/misc/, listed in its
    meson.build: `-device bench-peripherals` adds the device to any machine, and without it QEMU is the archive's."""
    misc = src / "hw/misc"
    for name in [DEVICE, *MODEL]:
        shutil.copy2(PERIPHERALS / name, misc / name)
    with open(misc / "meson.build", "a") as f:
        files = ", ".join(f"'{name}'" for name in [DEVICE, *(path.name for path in sources())])
        f.write(f"system_ss.add(files({files}))\n")


if __name__ == "__main__":
    install.main(path)
