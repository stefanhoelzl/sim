# /// script
# requires-python = ">=3.13"
# ///
"""`./x vectors ARGS`: the ISA vectors on tests/vectors. `inputs`, `expect`, and `list` run the binary `sim-vectors`
natively by the cargo stage in the release profile in the repository's root; `record [--class C] [--all] [--verify]`
runs vectors-oracle on the board by the env stage's `./x hw`, its self-test first; `gen [--class C]` runs inputs,
record, then expect. `programs CMD` does each for the board's programs in tests/vectors/programs, with groups
(`--group G`) for classes: its record assembles every program in the container first (assemble.sh). Its exit code, the
first that isn't 0."""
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


# The images of the board's programs, which assemble.sh makes anew before each record.
IMAGES = ROOT / "target/vectors-programs"


def programs_command(args):
    """The shell command `./x hw` runs for vectors-oracle programs ARGS: every program assembled, then the host binary run
    from hardware/fw on tests/vectors/programs; no runner."""
    root = str(ROOT / "tests/vectors/programs")
    assemble = [str(ROOT / "tools/vectors/assemble.sh"), root, str(IMAGES)]
    run = ["cargo", "run", "--release", "--quiet", "--locked", "-p", "vectors-oracle", "--", "programs", *args,
           "--root", root, "--images", str(IMAGES)]
    return ["bash", "-c", f"{shlex.join(assemble)} && cd {shlex.quote(str(ROOT / 'hardware/fw'))} && {shlex.join(run)}"]


def vectors_code(rest):
    """`./x vectors ARGS` (the module's docstring)."""
    os.chdir(ROOT)
    native = ["run", "--release", "--quiet", "--locked", "-p", "sim-vectors", "--bin", "sim-vectors", "--"]
    command, option = hw_command, "--class"
    if rest[:1] == ["programs"]:
        native, rest, command, option = [*native, "programs"], rest[1:], programs_command, "--group"
    cmd, args = (rest[0], rest[1:]) if rest else ("", [])
    if cmd == "record":
        return hw_code(command(["record", *args]))
    if cmd != "gen":
        return cargo_code([*native, *rest], "vectors")
    at = args.index(option) + 1 if option in args else None
    if at == len(args):
        sys.exit(f"x vectors gen: {option} needs a value")
    chosen = args[at] if at else "all"
    steps = [lambda: cargo_code([*native, "inputs", option, chosen], "vectors"),
             lambda: hw_code(command(["record", *args])),
             lambda: cargo_code([*native, "expect", option, chosen], "vectors")]
    for step in steps:
        if code := step():
            return code
    return 0


if __name__ == "__main__":
    for sig in (signal.SIGINT, signal.SIGHUP):  # as SIGTERM, until the env stage's run_container takes them
        signal.signal(sig, signal.SIG_DFL)
    sys.exit(vectors_code(sys.argv[2:]))
