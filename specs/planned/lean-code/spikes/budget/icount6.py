#!/usr/bin/env -S uv run --no-project --script
"""icount6.py WT RUNNERS ELF_DIR OUT JOBS VARIANT...: icount.py for variant 6, whose context register is rsp: `./x
bench`'s counts (tools/bench/counts.py measure_all) of RUNNERS/profile-<variant> on the gate's ELFs, without a build,
the count's pinned registers r14 and rsp, rsp's accesses known to it as r14's and r15's are. OUT/<variant>.json."""
import json, os, pathlib, re, sys

wt, runners, elfs, out = (pathlib.Path(a) for a in sys.argv[1:5])
jobs = sys.argv[5]
sys.dont_write_bytecode = True
sys.path.insert(0, str(wt / "tools/bench"))
os.environ["CARGO_BUILD_JOBS"] = jobs
import counts  # noqa: E402

counts.PINNED = {"state": "r14", "context": "rsp"}
counts.MEMORY = re.compile(r"(?:(\w+) PTR )?\[(r14|r15|rsp)([^\]]*)\]")

if __name__ == "__main__":
    out.mkdir(parents=True, exist_ok=True)
    for v in sys.argv[6:]:
        numbers = counts.measure_all(runners / f"profile-{v}", elfs, out / f"work-{v}")
        (out / f"{v}.json").write_text(json.dumps(numbers, indent=1))
        print(v, sum(n["generated"] for n in numbers.values()), sum(n["rust"] for n in numbers.values()), flush=True)
