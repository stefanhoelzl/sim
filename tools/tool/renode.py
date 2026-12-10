"""Renode's portable release, its .NET runtime bundled, for `./x bench-reference`: the tree below its archive's top
directory in `<cache>/native/renode-<version>/`."""
import pathlib, sys

TOOLS = str(pathlib.Path(__file__).resolve().parents[1])
if TOOLS not in sys.path:  # run as a script: tools/, for the package tool
    sys.path.insert(0, TOOLS)
from tool import fetch, install  # noqa: E402
from tool.install import ToolError  # noqa: E402

NAME = "renode-portable"
PROGRAM = "renode"


def path(cache=None):
    """`renode` of the tree in the cache root `cache` (fetch.CACHE), unpacked first when its VERSION is missing or
    names another version; the new tree replaces the old whole."""
    version = fetch.pin(NAME)["version"]
    dest = install.root(cache) / "native" / f"renode-{version}"
    if install.stamped(dest, version, PROGRAM):
        return dest / PROGRAM
    with install.dir_lock(dest, "Renode"):
        if not install.stamped(dest, version, PROGRAM):
            archive = fetch.fetch(NAME, cache)
            install.say(f"unpacking Renode {version} into {dest}")
            with install.scratch(dest, "new") as work:
                top = install.unpack_tar(NAME, archive, work / "unpacked")
                if not (top / PROGRAM).is_file():
                    raise ToolError(f"Renode: {archive} holds no {PROGRAM}")
                (top / "VERSION").write_text(f"{version}\n")
                install.replace_dir(top, dest)
    return dest / PROGRAM


if __name__ == "__main__":
    install.main(path)
