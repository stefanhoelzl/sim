"""run-model.py ROOT OUT PAR VARIANT... : the placement spike's run-model.py with the runners in ROOT/target/block-alignment/runners: spikes/nsichneu/cg.py on the gate's 20 ELFs, each VARIANT's runner
runners/profile-<variant> at the shifts 0, 16, 32, 48 (SIM_SHIFT); PAR benchmarks at a time (cg.py runs 4 each). Per
benchmark OUT/<bench>/log.txt holds cg.py's lines, OUT/<bench>/<variant>_<shift>.json its numbers. A benchmark whose
log already holds a line of each run is skipped. A VARIANT is `label[=runner[:align]][@shifts]`: the runner
runners/profile-<runner> (default the label) with SIM_ALIGN=align, at the comma-separated shifts (default all four)."""
import concurrent.futures, pathlib, subprocess, sys

ROOT, OUT, PAR = pathlib.Path(sys.argv[1]), pathlib.Path(sys.argv[2]), int(sys.argv[3])
S = ROOT / 'target/block-alignment'
sys.path.insert(0, str(ROOT / "tools/bench")); sys.dont_write_bytecode = True
import build, common  # noqa: E402

ELFS = build.elf_dir()
CG = ROOT / "specs/planned/lean-code/spikes/nsichneu/cg.py"
specs = []
for v in sys.argv[4:]:  # label[=runner[:align]][@shifts]
    v, _, shifts = v.partition("@")
    name, _, rest = v.partition("=")
    runner, _, align = (rest or name).partition(":")
    for s in (shifts.split(",") if shifts else ("0", "16", "32", "48")):
        specs.append(f"{name}_{s}={S / 'runners' / ('profile-' + runner)}:{s}" + (f":{align}" if align else ""))


def one(b):
    out = OUT / b
    out.mkdir(parents=True, exist_ok=True)
    log = out / "log.txt"
    have = {l.split()[0] for l in log.read_text().splitlines()} if log.exists() else set()
    todo = [s for s in specs if s.split("=")[0] not in have]
    if not todo:
        return b, "kept"
    r = subprocess.run(["uv", "run", "--no-project", "python", "-I", str(CG), str(ROOT), str(out), str(ELFS / f"{b}.elf"),
                        *todo], capture_output=True, text=True, timeout=7200)
    if r.returncode:
        return b, "FAILED " + r.stderr[-800:]
    with log.open("a") as f:
        f.write(r.stdout)
    return b, "done"


with concurrent.futures.ThreadPoolExecutor(PAR) as pool:
    for b, what in pool.map(one, common.BENCHMARKS):
        print(b, what, flush=True)
