# /// script
# requires-python = ">=3.13"
# ///
"""`./x vectors ARGS`: the ISA vectors on tests/vectors. `inputs`, `expect`, and `list` run the binary `sim-vectors`
natively by the cargo stage in the release profile in the repository's root; `record [--class C] [--all] [--verify]`
runs vectors-oracle on the board by the env stage's `./x hw`, its self-test first; `gen [--class C]` runs inputs,
record, then expect. Its exit code, the first that isn't 0."""
import os, pathlib, shlex, signal, sys

ROOT = pathlib.Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "tools/cargo"))
sys.path.insert(0, str(ROOT / "tools/env"))
from cargo import cargo_code  # noqa: E402
from env import TARGET, hw_code  # noqa: E402

# The vectors' board side (hardware/fw): the runner's target and the host binary vectors-oracle, built and run in the
# dev container under ./x hw.
RUNNER_TARGET = "thumbv8m.main-none-eabihf"
RUNNER = f"{TARGET}/{RUNNER_TARGET}/release/vectors-runner"


def hw_command(args):
    """The shell command `./x hw` runs for vectors-oracle ARGS: the runner built for its target and the host binary run
    from hardware/fw, on tests/vectors."""
    build = ["cargo", "build", "--release", "--quiet", "--locked", "-p", "vectors-runner", "--target", RUNNER_TARGET]
    run = ["cargo", "run", "--release", "--quiet", "--locked", "-p", "vectors-oracle", "--", *args, "--root",
           str(ROOT / "tests/vectors"), "--runner", RUNNER]
    return ["bash", "-c", f"cd {shlex.quote(str(ROOT / 'hardware/fw'))} && {shlex.join(build)} && {shlex.join(run)}"]


def vectors_code(rest):
    """`./x vectors ARGS` (the module's docstring)."""
    os.chdir(ROOT)
    native = ["run", "--release", "--quiet", "--locked", "-p", "sim-vectors", "--bin", "sim-vectors", "--"]
    cmd, args = (rest[0], rest[1:]) if rest else ("", [])
    if cmd == "record":
        return hw_code(hw_command(["record", *args]))
    if cmd != "gen":
        return cargo_code([*native, *rest], "vectors")
    at = args.index("--class") + 1 if "--class" in args else None
    if at == len(args):
        sys.exit("x vectors gen: --class needs a class")
    classes = args[at] if at else "all"
    steps = [lambda: cargo_code([*native, "inputs", "--class", classes], "vectors"),
             lambda: hw_code(hw_command(["record", *args])),
             lambda: cargo_code([*native, "expect", "--class", classes], "vectors")]
    for step in steps:
        if code := step():
            return code
    return 0


if __name__ == "__main__":
    for sig in (signal.SIGINT, signal.SIGHUP):  # as SIGTERM, until the env stage's run_container takes them
        signal.signal(sig, signal.SIG_DFL)
    sys.exit(vectors_code(sys.argv[2:]))
