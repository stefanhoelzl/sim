"""The Arm GNU toolchain, the compiler of the benchmark ELFs (tools/bench/build.py) and the nm and GDB of
`./x bench-reference`: the tree below its archive's top directory in `<cache>/native/arm-gnu-toolchain-<version>/`,
each program of its bin/ linked from `<cache>/bin`."""
import pathlib, sys

TOOLS = str(pathlib.Path(__file__).resolve().parents[1])
if TOOLS not in sys.path:  # run as a script: tools/, for the package tool
    sys.path.insert(0, TOOLS)
from tool import fetch, install  # noqa: E402

NAME = "arm-gnu-toolchain"


def path(cache=None):
    """The tree in the cache root `cache` (fetch.CACHE), unpacked first when its VERSION is missing or names another
    version; the new tree replaces the old whole."""
    version = fetch.pin(NAME)["version"]
    root = install.root(cache)
    dest = root / "native" / f"{NAME}-{version}"
    if install.stamped(dest, version, "bin"):
        return dest
    with install.dir_lock(dest, "Arm toolchain"):
        if not install.stamped(dest, version, "bin"):
            archive = fetch.fetch(NAME, cache)
            install.say(f"unpacking the Arm GNU toolchain {version} into {dest}")
            with install.scratch(dest, "new") as work:
                top = install.unpack_tar(NAME, archive, work / "unpacked")
                (top / "VERSION").write_text(f"{version}\n")
                install.replace_dir(top, dest)
            install.link_programs(root / "bin", sorted((dest / "bin").iterdir()))
    return dest


if __name__ == "__main__":
    install.main(path)
