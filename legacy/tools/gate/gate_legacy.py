"""The legacy parts of the gate's statements (tools/gate/gate.py), moved out with the tools they ran: the Embench and L4
runs of statement 3, the generators of statement 6 (`./x regs`, the test firmware generator, `./x docs-gen`), the
hidden-seams check and the model trait's ban of statement 7, and the model API's doc build and the legacy docs checks
of statement 9. Each takes the gate's log file, as the statement that ran it did; the paths are the legacy tree's."""
import pathlib, subprocess, sys

HERE = pathlib.Path(__file__).resolve().parent
ROOT = HERE.parents[1]  # the legacy tree
REPO = HERE.parents[2]  # the repository: legacy/bench/
sys.path.insert(0, str(HERE.parents[2] / "tools/gate"))  # the gate
sys.path.insert(0, str(HERE.parents[1] / "tools/bench"))
import bench, docs_legacy, invariants_legacy, l4_legacy, matrix, regsgen, seams  # noqa: E402
import cgprofile, change  # noqa: E402
from gate import COMMAND_TIMEOUT, TARGET, checked, combine, commands, first_failure, git  # noqa: E402
import l4  # noqa: E402

MAIN = change.MAIN
PROFILE = "gate"  # the release-like Cargo profile of the Embench and L4 boards


# ---------------------------------------------------------------- statement 3

def corpus_dirs():
    """suite -> corpus cache dir of the repository (`corpus/build.py --keys`; needs SIM_ENV_IMAGE, set by ./x). The
    rebuilt tree's firmware check keys its corpus itself (tools/gate/checks/firmware.py)."""
    out = subprocess.run([sys.executable, "-I", REPO / "corpus/build.py", "--keys"], cwd=REPO, capture_output=True,
                         text=True, check=True, timeout=120).stdout
    return dict(line.split("\t") for line in out.splitlines())


def embench_verify(log):
    """All Embench kernels of benchmark S5 run on the CPU-only machine at the benchmark's workload size and pass their
    own verify_benchmark. The firmware build is the benchmark's (bench/build.py, cached by content)."""
    r = subprocess.run([sys.executable, "-I", REPO / "legacy/bench/build.py"], cwd=REPO, capture_output=True, text=True,
                       timeout=COMMAND_TIMEOUT)
    if r.returncode:
        return False, cgprofile.first_error_line(r.stderr) or f"legacy/bench/build.py: exit {r.returncode}", r.stderr
    ok, detail = commands(log, ["cargo", "build", "-q", "--profile", PROFILE, "-p", "sim-board-stm32u585", "--bin", "u585-cpu-only"])
    if not ok:
        return False, detail, ""
    failures = bench.verify_ours(r.stdout.strip().splitlines()[-1], TARGET / PROFILE / "u585-cpu-only",
                                 matrix.GROUPS["S5-embench"])
    lines = [f"{kernel}: {why}" for kernel, why in failures.items()]
    return not lines, first_failure(lines), "\n".join(lines) or f"{len(matrix.GROUPS['S5-embench'])} Embench kernels pass"


def l4_run(log):
    """The corpus images of l4_legacy.CASES run on their boards and meet what their manifests and examples require."""
    ok, detail = commands(log, ["cargo", "build", "-q", "--profile", PROFILE, "-p", "sim-board-stm32u585", "--bin", "u585-full",
                                "-p", "sim-board-armcm33", "--bin", "armcm33"])
    if not ok:
        return False, detail, ""
    failures, costs = l4.run_cases(TARGET / PROFILE, corpus_dirs(), l4_legacy.CASES)
    return not failures, first_failure(failures), "\n".join([*failures, *costs])



def firmware_runs(log):
    """The legacy parts of statement 3: the Embench kernels and the L4 cases."""
    return combine(checked(log, embench_verify(log)), checked(log, l4_run(log)))


# ---------------------------------------------------------------- statement 6

def drift(log, argvs, outs, generator):
    """Run ARGVS, which regenerate OUTS in place; a change git shows in OUTS is a drift. The files stay in the tree."""
    ok, detail = commands(log, *argvs)
    if not ok:
        return False, detail
    status = git("status", "--porcelain", "--", *outs).splitlines()
    return not status, f"{len(status)} generated files differ ({generator}): {status[0].strip()}" if status else ""


def regs_drift(log):
    """Regenerate the register files as `./x regs` does."""
    script, outs = regsgen.regen_script(ROOT)
    return drift(log, [["bash", "-c", script]], outs, "./x regs")


# The generated test firmware: the generator assembles the `firmware.s` of each of FIRMWARE_DIRS with the pinned
# toolchain into the image (and its label addresses) of the `firmware.rs` beside it; `--check` compares, writing nothing.
FIRMWARE_GENERATOR = "crates/sim-machine/tests/firmware.py"
FIRMWARE_DIRS = ["crates/sim-machine/tests/machine", "crates/sim-machine/tests/model"]


def firmware_drift(log):
    """Check the test firmware of each of FIRMWARE_DIRS against its generator."""
    return commands(log, *[[sys.executable, "-I", "-B", ROOT / FIRMWARE_GENERATOR, "--check", ROOT / d]
                           for d in FIRMWARE_DIRS])


def generated(log, _paths):
    return combine(regs_drift(log), firmware_drift(log),
                   commands(log, [sys.executable, "-I", "-B", ROOT / "tools/docs/gen.py", "--check"]))



# ---------------------------------------------------------------- statements 7 and 9

def lints(log):
    """The legacy parts of statement 7: the scanner with the model trait's ban, and the users of the hidden seams."""
    return combine(checked(log, invariants_legacy.check(ROOT)), checked(log, seams.check(ROOT)))


def doc_checks(log):
    """The legacy parts of statement 9: the model API's doc build and the docs checks with the legacy ones."""
    return combine(checked(log, docs_legacy.doc_build_check(ROOT)), checked(log, docs_legacy.docs_check(str(ROOT), MAIN)))
