"""What the build takes from the tool cache, through the repository's tool modules (`tools/tool/`): each installs
its download, pinned in `env/versions.toml`, on first use and checks its sha256. The one place that knows where KiCad
lies.
"""

import pathlib
import sys

sys.path.append(str(pathlib.Path(__file__).parents[4] / "tools"))  # for the package tool, behind the build's own

from tool import fetch, kicad  # the path first

KICAD = pathlib.Path(kicad.path())  # KiCad's unpacked tree: bin/, shared/, share/kicad/


def download(name: str) -> pathlib.Path:
    """The file of a pinned download."""
    return pathlib.Path(fetch.fetch(name))
