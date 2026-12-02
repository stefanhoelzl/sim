#!/usr/bin/env -S uv run --no-project --script
"""icount.py WT RUNNERS ELF_DIR OUT JOBS VARIANT...: `./x bench`'s counts (tools/bench/counts.py measure_all: callgrind
of the window, the self-check of each run) of RUNNERS/profile-<variant> on the gate's ELFs, without a build; the
variants whose state register is r15 (4, 4c, 4-port) get the count's pinned registers to match. OUT/<variant>.json."""
import json, os, pathlib, sys

wt, runners, elfs, out, jobs = (pathlib.Path(a) for a in sys.argv[1:5]) + (sys.argv[5],) if False else (
    pathlib.Path(sys.argv[1]), pathlib.Path(sys.argv[2]), pathlib.Path(sys.argv[3]), pathlib.Path(sys.argv[4]),
    sys.argv[5])
sys.dont_write_bytecode = True
sys.path.insert(0, str(wt / "tools/bench"))
os.environ["CARGO_BUILD_JOBS"] = jobs
import counts  # noqa: E402
counts.PINNED = {"state": os.environ.get("PINNED_STATE", "r14"), "context": "r15"}

if __name__ == "__main__":
  out.mkdir(parents=True, exist_ok=True)
  for v in sys.argv[6:]:
    os.environ["PINNED_STATE"] = "r15" if v.startswith("4") else "r14"
    counts.PINNED = {"state": os.environ["PINNED_STATE"], "context": "r15"}
    numbers = counts.measure_all(runners / f"profile-{v}", elfs, out / f"work-{v}")
    (out / f"{v}.json").write_text(json.dumps(numbers, indent=1))
    print(v, sum(n["generated"] for n in numbers.values()), sum(n["rust"] for n in numbers.values()), flush=True)
