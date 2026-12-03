"""Where `./x tools` installs QEMU with the bench peripherals' device and the C model's library, which x's build_qemu and
build_bench_peripherals and the QEMU and Renode adapters (sims/qemu.py, sims/renode.py) share. The library's directory
is keyed by the model's hash, `native/bench-peripherals-<hash>` (library_dir). QEMU: a tree of its own per hash of the device and the C model, `native/qemu-<version>-bench-<hash>`,
beside the archive's plain `native/qemu-<version>`. So worktrees with another device, or none, keep their own QEMU in
the shared cache and never rebuild each other's (specs/planned/memory-access/bench-peripherals-competitors.md)."""
import hashlib, pathlib, tomllib

ROOT = pathlib.Path(__file__).resolve().parents[3]
PERIPHERALS = ROOT / "tools/bench/peripherals"
MODEL = ["bench_peripherals.c", "bench_peripherals.h"]
DEVICE = "qemu-bench-peripherals.c"
NATIVE = pathlib.Path.home() / ".cache/sim-dev/native"
PROGRAM = "bin/qemu-system-arm"


def files_hash(names, directory=PERIPHERALS):
    """The sha256 of the files NAMES of DIRECTORY, each with its name."""
    h = hashlib.sha256()
    for name in names:
        h.update(name.encode() + b"\0" + (directory / name).read_bytes() + b"\0")
    return h.hexdigest()


def version(root=ROOT):
    """QEMU's version, env/versions.toml's qemu-src."""
    downloads = tomllib.loads((root / "env/versions.toml").read_text())["download"]
    return next(d["version"] for d in downloads if d["name"] == "qemu-src")


def tree(native=NATIVE, qemu_version=None, directory=PERIPHERALS):
    """The install tree of QEMU with this checkout's device and model."""
    digest = files_hash([DEVICE, *MODEL], directory)
    return pathlib.Path(native) / f"qemu-{qemu_version or version()}-bench-{digest[:16]}"


def library_dir(native=NATIVE, directory=PERIPHERALS):
    """The directory of the C model's library, libbench_peripherals.so, built from this checkout's model."""
    return pathlib.Path(native) / f"bench-peripherals-{files_hash(MODEL, directory)[:16]}"


def stamp(qemu_version, directory=PERIPHERALS):
    """The tree's VERSION: the version and the full hash of the device and the model."""
    return f"{qemu_version} bench-peripherals {files_hash([DEVICE, *MODEL], directory)}"
