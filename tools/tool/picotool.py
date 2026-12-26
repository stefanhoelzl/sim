"""picotool, which flashes the driver-module firmware (tools/hw/hw.py): `<cache>/bin/picotool`, the release binary, which
loads the host's libusb."""
import pathlib, sys

TOOLS = str(pathlib.Path(__file__).resolve().parents[1])
if TOOLS not in sys.path:  # run as a script: tools/, for the package tool
    sys.path.insert(0, TOOLS)
from tool import install  # noqa: E402

NAME = "picotool"


def path(cache=None):
    """The program in the cache root `cache` (fetch.CACHE), installed first where needed (install.program)."""
    return install.program(NAME, cache)


if __name__ == "__main__":
    install.main(path)
