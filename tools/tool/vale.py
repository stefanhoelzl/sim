"""Vale, the prose linter of the gate (tools/gate/docs.py): the program `<cache>/bin/vale`, and its home `<cache>/vale`
with the Google style package in `styles/Google/` and the en_US dictionary in `dictionaries/`."""
import pathlib, shutil, sys, zipfile

TOOLS = str(pathlib.Path(__file__).resolve().parents[1])
if TOOLS not in sys.path:  # run as a script: tools/, for the package tool
    sys.path.insert(0, TOOLS)
from tool import fetch, install  # noqa: E402
from tool.install import ToolError  # noqa: E402

NAME = "vale"
HOME_DOWNLOADS = ["vale-google", "hunspell-en-us-dic", "hunspell-en-us-aff"]
GOOGLE = "Google"  # the directory of the style package's zip archive that becomes styles/Google/


def path(cache=None):
    """The program in the cache root `cache` (fetch.CACHE), installed first where needed (install.program)."""
    return install.program(NAME, cache)



def home(cache=None):
    """Vale's home in the cache root `cache`, with its stamp `vale.version` beside it naming the versions of
    HOME_DOWNLOADS; installed under its lock when the stamp is missing or names others. The new home is built next to
    the old and replaces it whole, so a file of an earlier install that the archive lacks goes."""
    dest = install.root(cache) / "vale"
    version = " ".join(f"{n} {fetch.pin(n)['version']}" for n in HOME_DOWNLOADS)
    stamp = dest.with_name("vale.version")
    if install.current(stamp, version) and (dest / "styles" / GOOGLE).is_dir():
        return dest
    with install.dir_lock(dest, "Vale's home"):
        if not (install.current(stamp, version) and (dest / "styles" / GOOGLE).is_dir()):
            google, dic, aff = (fetch.fetch(n, cache) for n in HOME_DOWNLOADS)
            rules = style_files(google)
            with install.scratch(dest, "new") as stage:
                (stage / "styles" / GOOGLE).mkdir(parents=True)
                for rel, data in rules:
                    (stage / "styles" / GOOGLE / rel).parent.mkdir(parents=True, exist_ok=True)
                    (stage / "styles" / GOOGLE / rel).write_bytes(data)
                (stage / "dictionaries").mkdir()
                shutil.copyfile(dic, stage / "dictionaries/en_US.dic")
                shutil.copyfile(aff, stage / "dictionaries/en_US.aff")
                install.replace_dir(stage, dest)
            install.replace_file(stamp, lambda tmp: tmp.write_text(f"{version}\n"))
            install.say(f"installed Vale's styles and dictionaries into {dest}")
    return dest


def style_files(archive):
    """[(path below Google/, bytes)] of the files of the zip archive's Google/ directory; an archive that can't be
    read, holds none, or names a path that leaves the directory raises ToolError."""
    try:
        with zipfile.ZipFile(archive) as z:
            out = []
            for info in z.infolist():
                parts = pathlib.PurePosixPath(info.filename).parts
                if info.is_dir() or parts[:1] != (GOOGLE,):
                    continue
                if ".." in parts or len(parts) < 2:
                    raise ToolError(f"vale-google: {archive} names {info.filename}, outside {GOOGLE}/")
                out.append((pathlib.PurePosixPath(*parts[1:]), z.read(info)))
    except (OSError, zipfile.BadZipFile) as e:
        raise ToolError(f"vale-google: {archive}: {e}") from None
    if not out:
        raise ToolError(f"vale-google: {archive} holds no file under {GOOGLE}/")
    return out


if __name__ == "__main__":
    install.main(lambda: (home(), path())[1])
