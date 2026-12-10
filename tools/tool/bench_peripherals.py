"""The bench peripherals' C model as the library that Renode's peripheral calls through P/Invoke for
`./x bench-reference`, compiled with the host's cc into a directory keyed by the model's hash (qemu.library_dir), so a
worktree with another model builds its own beside it: `<cache>/native/bench-peripherals-<hash>/libbench_peripherals.so`.
"""
import pathlib, sys

TOOLS = str(pathlib.Path(__file__).resolve().parents[1])
if TOOLS not in sys.path:  # run as a script: tools/, for the package tool
    sys.path.insert(0, TOOLS)
from tool import install, qemu  # noqa: E402

LIBRARY = "libbench_peripherals.so"


def path(cache=None):
    """The library in the cache root `cache` (fetch.CACHE), built first where its VERSION doesn't hold the model's
    hash."""
    dest = qemu.library_dir(install.root(cache) / "native")
    want = qemu.files_hash(qemu.MODEL)
    if install.stamped(dest, want, LIBRARY):
        return dest / LIBRARY
    with install.dir_lock(dest, "bench-peripherals"):
        if install.stamped(dest, want, LIBRARY):
            return dest / LIBRARY
        log = install.build_log(dest)
        with install.scratch(dest, "new") as stage, open(log, "w") as out:
            install.run_step("bench-peripherals", "cc", ["cc", "-O2", "-std=c11", "-Wall", "-Wextra", "-Werror",
                                                         "-shared", "-fPIC", f"-I{qemu.PERIPHERALS}",
                                                         qemu.PERIPHERALS / qemu.MODEL[0], "-o", stage / LIBRARY],
                             out, log)
            (stage / "VERSION").write_text(f"{want}\n")
            install.replace_dir(stage, dest)
    return dest / LIBRARY


if __name__ == "__main__":
    install.main(path)
