# /// script
# requires-python = ">=3.13"
# ///
"""`./x perf ARGS`: the host's perf, natively; user-space events only (perf_event_paranoid 2). Ubuntu's `perf` is a
script that refuses a kernel without tools of its version, as in a toolbox on another distribution's kernel; the perf
of another version counts there too, so the newest one installed runs instead."""
import os, pathlib, re, subprocess, sys

VERSION_TIMEOUT = 10  # seconds, of `perf --version`


def candidates():
    """`perf` on PATH, then the perf of each installed linux-tools package, the newest first."""
    installed = pathlib.Path("/usr/lib").glob("linux-tools-*/perf")
    return ["perf", *map(str, sorted(installed, key=lambda p: [int(n) for n in re.findall(r"\d+", str(p))], reverse=True))]


def works(perf):
    try:
        return subprocess.run([perf, "--version"], stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL,
                              stderr=subprocess.DEVNULL, timeout=VERSION_TIMEOUT).returncode == 0
    except (OSError, subprocess.TimeoutExpired):
        return False


def main(rest):
    if not rest:
        sys.exit("usage: ./x perf stat|record|report|annotate|... ARGS (user-space events, e.g. -e instructions:u)")
    if (perf := next(filter(works, candidates()), None)) is None:
        sys.exit("x perf: no working perf on this host (Fedora: perf; Ubuntu: linux-tools-generic)")
    os.execvp(perf, [perf, *rest])


if __name__ == "__main__":
    main(sys.argv[2:])
