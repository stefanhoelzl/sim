"""KiCad for the capture boards (`./x board`, hardware/boards/lib): the tree its lite AppImage holds, the one
without the 3D models, unpacked into `<cache>/native/kicad-<version>/`. The boards' library takes from it
`bin/kicad-cli`, KiCad's Python with pcbnew (`bin/python3.11`), its ngspice library (`shared/lib/libngspice.so`), and
its footprints and symbols (`share/kicad/`). The AppImage unpacks itself (`--appimage-extract`), which needs no FUSE."""
import pathlib, sys

TOOLS = str(pathlib.Path(__file__).resolve().parents[1])
if TOOLS not in sys.path:  # run as a script: tools/, for the package tool
    sys.path.insert(0, TOOLS)
from tool import fetch, install  # noqa: E402
from tool.install import ToolError  # noqa: E402

NAME = "kicad"
PROGRAM = "bin/kicad-cli"
UNPACKED = "squashfs-root"  # where an AppImage unpacks itself: the tree, or as KiCad's a link to it beside it


def path(cache=None):
    """The tree of KiCad in the cache root `cache` (fetch.CACHE), unpacked first when its VERSION is missing or names
    another version; the new tree replaces the old whole."""
    version = fetch.pin(NAME)["version"]
    dest = install.root(cache) / "native" / f"kicad-{version}"
    if install.stamped(dest, version, PROGRAM):
        return dest
    with install.dir_lock(dest, "KiCad"):
        if not install.stamped(dest, version, PROGRAM):
            archive = fetch.fetch(NAME, cache)
            image = archive.name.removesuffix(".tar")
            log = install.build_log(dest)
            install.say(f"unpacking KiCad {version} into {dest}; the output: {log}")
            with install.scratch(dest, "new") as work, open(log, "w") as out:
                (work / image).write_bytes(install.member(image, archive))
                (work / image).chmod(0o755)
                install.run_step("KiCad", "unpacking", [work / image, "--appimage-extract"], out, log, cwd=work)
                top = (work / UNPACKED).resolve()
                if top.parent != work.resolve() or not (top / PROGRAM).exists():
                    raise ToolError(f"KiCad: {archive} holds no {PROGRAM}")
                (top / "VERSION").write_text(f"{version}\n")
                install.replace_dir(top, dest)
    return dest


if __name__ == "__main__":
    install.main(path)
