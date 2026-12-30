# /// script
# requires-python = ">=3.13"
# ///
"""`./x cargo ARGS` and `./x fuzz SECONDS`: native cargo with mold, with the pinned tool of a cargo subcommand
(SUBCOMMANDS), and for one that runs the tests (TESTS) with TestFloat first on PATH, each installed on first use. A tool that can't be installed is one line,
`x <command>: <tool>: <reason>`, and exit 1."""
import os, pathlib, signal, subprocess, sys

ROOT = pathlib.Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "tools"))
from tool import deny, gamma, llvm_cov, machete, mold, nextest, testfloat  # noqa: E402
from tool.install import ToolError  # noqa: E402

# The cargo subcommands that are pinned tools, which cargo finds by name on PATH.
SUBCOMMANDS = {"nextest": nextest, "llvm-cov": llvm_cov, "deny": deny, "machete": machete, "gamma": gamma}
# Those that run the unit tests, some of which start TestFloat's generator.
TESTS = {"test", "t", "nextest", "llvm-cov", "gamma"}


def env(argv, base):
    """A copy of the environment `base` with mold, the tool of the subcommand of `argv` (cargo's first argument that
    isn't an option), and TestFloat where it runs the tests, first on PATH."""
    sub = next((a for a in argv if not a.startswith("-")), None)
    tools = [mold, *([SUBCOMMANDS[sub]] if sub in SUBCOMMANDS else []), *([testfloat] if sub in TESTS else [])]
    return {**base, "PATH": os.pathsep.join([*(e for t in tools for e in t.env()), *filter(None, [base.get("PATH")])])}


def cargo_code(argv, what="cargo"):
    """The exit code of native `cargo argv` (env); `what`: the command its error line names."""
    try:
        environment = env(argv, os.environ)
    except ToolError as e:
        print(f"x {what}: {e}", file=sys.stderr)
        return 1
    try:
        code = subprocess.run(["cargo", *argv], env=environment).returncode
    except OSError as e:  # no cargo
        print(f"x {what}: cargo: {e.strerror or e}", file=sys.stderr)
        return 1
    return 128 - code if code < 0 else code


def fuzz_code(rest):
    """`./x fuzz SECONDS`: the fuzzer of the translator's cut properties, the example `fuzz` of sim-engine, built and
    run by native cargo in the fuzz profile; its exit code. The fuzzer checks the arguments."""
    os.chdir(ROOT)
    return cargo_code(["run", "--profile", "fuzz", "--quiet", "--locked", "-p", "sim-engine", "--example", "fuzz",
                       "--", *rest], "fuzz")


if __name__ == "__main__":
    for sig in (signal.SIGINT, signal.SIGHUP):  # as SIGTERM: this process ends, its group gets the signal too
        signal.signal(sig, signal.SIG_DFL)
    cmd, rest = sys.argv[1], sys.argv[2:]
    sys.exit(fuzz_code(rest) if cmd == "fuzz" else cargo_code(rest))
