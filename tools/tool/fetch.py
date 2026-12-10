"""The download of a pinned `[[download]]` of env/versions.toml into the tool cache (cache.py), which the tool modules and the image
build (env/fetch.py) share: `<cache>/dl/<name>-<version>/<file>`, its sha256 checked, written by a rename. Standard
library only; nothing here runs what it downloads."""
import contextlib, functools, hashlib, os, pathlib, sys, tomllib, urllib.error, urllib.request

from tool import cache as tool_cache

ROOT = pathlib.Path(__file__).resolve().parents[2]
VERSIONS = ROOT / "env/versions.toml"
CACHE = tool_cache.root()
NETWORK_TIMEOUT = 60  # seconds, of the connection and of each read


class ToolError(Exception):
    """A tool that can't be installed: `<tool>: <reason>`, one line."""


@functools.cache
def downloads():
    """The `[[download]]` entries of env/versions.toml, in its order; read once per process."""
    return tomllib.loads(VERSIONS.read_text())["download"]


def pin(name):
    """The `[[download]]` entry `name`."""
    found = [d for d in downloads() if d["name"] == name]
    if not found:
        raise ToolError(f"{name}: {VERSIONS.relative_to(ROOT)} has no download of it")
    return found[0]


def sha256(path):
    h = hashlib.sha256()
    with open(path, "rb") as f:
        for chunk in iter(lambda: f.read(1 << 20), b""):
            h.update(chunk)
    return h.hexdigest()


def fetch(name, cache=None):
    """The path of the download `name` in the cache root `cache` (CACHE), downloaded unless its file is there with the
    pinned sha256. A download that fails or has another sha256 raises ToolError and leaves nothing behind."""
    d = pin(name)
    dest = pathlib.Path(cache or CACHE) / "dl" / f"{name}-{d['version']}" / d["url"].rsplit("/", 1)[1]
    try:
        if dest.exists() and sha256(dest) == d["sha256"]:
            return dest
        dest.parent.mkdir(parents=True, exist_ok=True)
    except OSError as e:
        raise ToolError(f"{name}: {e.filename or dest}: {e.strerror or e}") from None
    part = dest.with_name(f".{dest.name}.{os.getpid()}.part")
    print(f"fetch {name} {d['version']}", file=sys.stderr, flush=True)
    try:
        request = urllib.request.Request(d["url"], headers={"User-Agent": "sim-dev-fetch"})
        with urllib.request.urlopen(request, timeout=NETWORK_TIMEOUT) as r, open(part, "wb") as f:
            while chunk := r.read(1 << 20):
                f.write(chunk)
        if (got := sha256(part)) != d["sha256"]:
            raise ToolError(f"{name}: {d['url']} has sha256 {got}, pinned {d['sha256']}")
        os.replace(part, dest)
    except (OSError, urllib.error.URLError) as e:
        where = e.filename or d["url"]  # a local file's error names it, a network error the URL
        raise ToolError(f"{name}: {where}: {getattr(e, 'reason', None) or e.strerror or e}") from None
    finally:
        with contextlib.suppress(OSError):
            part.unlink(missing_ok=True)
    return dest
