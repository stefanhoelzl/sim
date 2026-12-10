"""mold, the linker of the native Rust builds (tools/linker/cc-mold): `<cache>/bin/mold`, with `ld.mold` beside it,
which `cc -fuse-ld=mold` finds in that directory."""
import pathlib, sys

TOOLS = str(pathlib.Path(__file__).resolve().parents[1])
if TOOLS not in sys.path:  # run as a script: tools/, for the package tool
    sys.path.insert(0, TOOLS)
from tool import install  # noqa: E402

NAME = "mold"


def path(cache=None):
    """The program in the cache root `cache` (fetch.CACHE), installed first where needed (install.program)."""
    return install.program(NAME, cache, links=["ld.mold"])


def env(cache=None):
    """The PATH entries of mold, for `cc -fuse-ld=mold`."""
    return [str(path(cache).parent)]


if __name__ == "__main__":
    install.main(path)
