"""cargo-nextest, the test runner of the gate's unit tests and of `./x mutants`: `<cache>/bin/cargo-nextest`."""
import pathlib, sys

TOOLS = str(pathlib.Path(__file__).resolve().parents[1])
if TOOLS not in sys.path:  # run as a script: tools/, for the package tool
    sys.path.insert(0, TOOLS)
from tool import install  # noqa: E402

NAME = "cargo-nextest"


def path(cache=None):
    """The program in the cache root `cache` (fetch.CACHE), installed first where needed (install.program)."""
    return install.program(NAME, cache)


def env(cache=None):
    """The PATH entries cargo finds `cargo nextest` by."""
    return [str(path(cache).parent)]


if __name__ == "__main__":
    install.main(path)
