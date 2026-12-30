"""The steps the tool modules share to install a tool into the cache on first use: the lock of a tool, its stamp, a
program from its archive, the unpacking, the build steps and their log, and the replacement of a tree in one rename.
A failure raises fetch.ToolError, `<tool>: <reason>`. Progress goes to stderr: a shell caller reads the path on stdout.
"""
import contextlib, fcntl, os, pathlib, shutil, subprocess, sys, tarfile, tempfile, zipfile

from tool import fetch
from tool.fetch import ToolError  # noqa: F401  (the error of every tool module)


def root(cache):
    """The cache root `cache` as an absolute path (configure's prefix, the links, and the pkg-config file name it),
    else fetch.CACHE."""
    return pathlib.Path(cache).absolute() if cache else fetch.CACHE


def say(text):
    print(text, file=sys.stderr, flush=True)


def jobs():
    """The jobs of a build: every core of the host."""
    return str(os.cpu_count() or 1)


@contextlib.contextmanager
def dir_lock(dest, what):
    """Holds the lock `<dest>.lock` next to `dest` (created with its parent), so that a second install of the tool, of
    another worktree too, waits for this one before it looks at `dest` again. Every install runs inside it: an OSError
    there, the lock's own too, raises ToolError naming `what`, one line."""
    dest = pathlib.Path(dest)
    try:
        dest.parent.mkdir(parents=True, exist_ok=True)
        with open(dest.with_name(f"{dest.name}.lock"), "a") as lock:  # the kernel releases it however this ends
            fcntl.flock(lock, fcntl.LOCK_EX)
            yield
    except OSError as e:
        raise ToolError(f"{what}: {e.filename or dest}: {e.strerror or e}") from None


def current(stamp, version):
    """Whether the stamp file `stamp` holds `version` and a newline."""
    try:
        return pathlib.Path(stamp).read_text() == f"{version}\n"
    except OSError:  # none, or one that can't be read: the install under the lock says why
        return False


def stamped(dest, stamp, program):
    """Whether the tree `dest` holds `program` and its VERSION holds `stamp` and a newline."""
    return current(dest / "VERSION", stamp) and (dest / program).exists()


def program(name, cache=None, links=()):
    """The program `name` of the download `name` (its archive holds one file of that name) in `<cache>/bin`, with the
    stamp `<program>.version` of its pinned version; installed under the program's lock when the stamp is missing or
    names another version. `links`: names besides the program in `bin`, each a symbolic link to it."""
    version = fetch.pin(name)["version"]
    dest = root(cache) / "bin" / name
    stamp = dest.with_name(f"{name}.version")
    if current(stamp, version) and dest.exists():
        return dest
    with dir_lock(dest, name):
        if not (current(stamp, version) and dest.exists()):
            data = member(name, fetch.fetch(name, cache))
            replace_file(dest, lambda tmp: (tmp.write_bytes(data), tmp.chmod(0o755)))
            for link in links:
                replace_file(dest.with_name(link), lambda tmp: tmp.symlink_to(name))
            replace_file(stamp, lambda tmp: tmp.write_text(f"{version}\n"))
            say(f"installed {name} {version} into {dest.parent}")
    return dest


def member(name, archive):
    """The bytes of the one regular file `name` in the tar archive, wherever in the archive it lies."""
    try:
        with tarfile.open(archive) as tar:
            members = [m for m in tar.getmembers() if m.isfile() and pathlib.PurePosixPath(m.name).name == name]
            if len(members) != 1:
                raise ToolError(f"{name}: {archive} holds {len(members)} files named {name}, not one")
            return tar.extractfile(members[0]).read()
    except (OSError, tarfile.TarError) as e:
        raise ToolError(f"{name}: {archive}: {first_line(e)}") from None


def replace_file(path, make):
    """Puts what `make` creates at a temporary path in place of `path`, in one rename."""
    tmp = path.with_name(f".{path.name}.{os.getpid()}.tmp")
    tmp.unlink(missing_ok=True)
    make(tmp)
    os.replace(tmp, path)


def build_log(dest):
    """The log file of the build of `dest`, next to it."""
    return dest.with_name(f"{dest.name}-build.log")


@contextlib.contextmanager
def scratch(dest, kind):
    """A new temporary directory next to `dest` (the same file system, so a rename moves it into place), removed
    with what is left in it at the end."""
    dest.parent.mkdir(parents=True, exist_ok=True)
    path = pathlib.Path(tempfile.mkdtemp(dir=dest.parent, prefix=f".{dest.name}-{kind}-"))
    try:
        yield path
    finally:
        shutil.rmtree(path, ignore_errors=True)


def run_step(what, step, argv, out, log, cwd=None, env=None):
    """`argv` in `cwd` with the environment `env` (this one's by default), its output into the open file `out` (the
    file `log`); a failure raises ToolError naming `what`, the step, and the log."""
    out.flush()
    try:
        code = subprocess.run(list(map(str, argv)), cwd=cwd, env=env, stdin=subprocess.DEVNULL, stdout=out,
                              stderr=subprocess.STDOUT).returncode
    except OSError as e:
        raise ToolError(f"{what}: {step}: {e.strerror or e}") from None
    if code:
        raise ToolError(f"{what}: {step} failed with exit code {code}, see {log}")


def unpack_tar(what, archive, into):
    """The one top directory of the tar `archive`, unpacked below `into` through unpack_filter. An archive that can't
    be unpacked (a member the filter refuses included) or has another number of top directories raises ToolError
    naming `what`."""
    try:
        with tarfile.open(archive) as tar:
            tar.extractall(into, filter=unpack_filter)
    except (OSError, tarfile.TarError) as e:
        raise ToolError(f"{what}: {archive}: {first_line(e)}") from None
    return top_dir(what, archive, into)


def unpack_zip(what, archive, into):
    """As unpack_tar, of the zip `archive`: zipfile drops a member's `..` and leading `/`, and writes a symbolic link as
    a file."""
    try:
        with zipfile.ZipFile(archive) as z:
            z.extractall(into)
    except (OSError, zipfile.BadZipFile, RuntimeError) as e:  # RuntimeError: an encrypted member
        raise ToolError(f"{what}: {archive}: {first_line(e)}") from None
    return top_dir(what, archive, into)


def top_dir(what, archive, into):
    """The one directory that `archive` left in `into`; anything else there raises ToolError naming `what`."""
    tops = list(pathlib.Path(into).iterdir())
    if len(tops) != 1 or not tops[0].is_dir() or tops[0].is_symlink():
        raise ToolError(f"{what}: {archive} holds {len(tops)} top entries, not one directory")
    return tops[0]


def unpack_filter(member, dest):
    """tarfile's `data` filter (it refuses a member, hard link, or symbolic link that leaves `dest`, an absolute
    name, and device files and FIFOs), except that a symbolic link to an absolute path is skipped: QEMU's source holds
    one (roms/edk2/EmulatorPkg/Unix/Host/X11IncludeHack, to /opt/X11/include) in a part the build doesn't use."""
    if member.issym() and member.linkname.startswith("/"):
        return None
    return tarfile.data_filter(member, dest)


def first_line(error):
    """The first line of the message of `error` (tarfile's open error lists every method it tried, one per line)."""
    return (str(error).splitlines() or [type(error).__name__])[0]


def link_programs(bin_dir, programs):
    """A symbolic link in `bin_dir` (created with its parents) to each of `programs`, named like it; a link or file of
    that name is replaced."""
    bin_dir = pathlib.Path(bin_dir)
    bin_dir.mkdir(parents=True, exist_ok=True)
    for target in programs:
        replace_file(bin_dir / target.name, lambda tmp, target=target: tmp.symlink_to(target))


def replace_dir(new, path):
    """Puts the directory `new` in place of `path`: the old one moves aside, the new one in, and the old one goes. A
    rename that fails puts the old one back and raises ToolError. The caller holds the dir_lock of `path`, so no other
    install renames there at the same time."""
    old = path.with_name(f".{path.name}-old")
    shutil.rmtree(old, ignore_errors=True)
    try:
        if path.exists():
            os.rename(path, old)
        try:
            os.rename(new, path)
        except OSError:
            if old.exists():
                os.rename(old, path)
            raise
    except OSError as e:
        raise ToolError(f"replacing {path}: {e.strerror or e}") from None
    shutil.rmtree(old, ignore_errors=True)


def main(path):
    """`uv run --no-project tools/tool/<name>.py`: prints path(), installing the tool first where needed; a failure is
    one line, `tool: <tool>: <reason>`, and exit 1."""
    try:
        print(path())
    except ToolError as e:
        sys.exit(f"tool: {e}")
