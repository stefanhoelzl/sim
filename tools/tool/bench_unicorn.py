"""The bench Unicorn runner of `./x bench-reference`, tools/bench/unicorn/run.c, compiled with the host's cc against
the Unicorn of unicorn.py and the bench peripherals' C model into `<cache>/native/bench-unicorn/run`. Outside the Cargo
workspace, so the gate doesn't depend on it."""
import hashlib, pathlib, sys

TOOLS = str(pathlib.Path(__file__).resolve().parents[1])
if TOOLS not in sys.path:  # run as a script: tools/, for the package tool
    sys.path.insert(0, TOOLS)
from tool import install, qemu, unicorn  # noqa: E402

SOURCE = qemu.ROOT / "tools/bench/unicorn/run.c"


def stamp(source, unicorn_version):
    """The VERSION of the runner: the sha256 of its source, of the bench peripherals' C model it links, and the
    version of the Unicorn it links."""
    digest = hashlib.sha256(pathlib.Path(source).read_bytes()).hexdigest()
    return f"{digest} model {qemu.files_hash(qemu.MODEL)} unicorn {pathlib.Path(unicorn_version).read_text().strip()}"


def path(cache=None):
    """The runner in the cache root `cache` (fetch.CACHE), built first where its VERSION doesn't hold its stamp."""
    lib = unicorn.path(cache)
    dest = install.root(cache) / "native" / "bench-unicorn"
    want = stamp(SOURCE, lib / "VERSION")
    if install.stamped(dest, want, "run"):
        return dest / "run"
    with install.dir_lock(dest, "bench-unicorn"):
        if install.stamped(dest, want, "run"):
            return dest / "run"
        log = install.build_log(dest)
        with install.scratch(dest, "new") as stage, open(log, "w") as out:
            install.run_step("bench-unicorn", "cc", ["cc", "-O2", "-std=c11", "-Wall", "-Wextra", "-Werror",
                                                     f"-I{lib / 'include'}", f"-I{qemu.PERIPHERALS}", SOURCE,
                                                     qemu.PERIPHERALS / qemu.MODEL[0], lib / "lib/libunicorn.a",
                                                     "-lpthread", "-lm", "-o", stage / "run"], out, log)
            (stage / "VERSION").write_text(f"{want}\n")
            install.replace_dir(stage, dest)
    return dest / "run"


if __name__ == "__main__":
    install.main(path)
