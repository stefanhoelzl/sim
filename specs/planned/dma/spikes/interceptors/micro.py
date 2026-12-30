"""micro.py TAG...: host instructions of one access by the helper, per case: (bin/TAG-micro's window) / 40 000, the loop's own share
included; the same in every build. A case with `+` runs with every target's ranges set again (spike_set_ranges)."""
import pathlib, re, subprocess, sys, concurrent.futures
here = pathlib.Path(__file__).resolve().parent
cases = [f"{a}-{d}{c}" for c in ("", "+") for d in ("read", "write") for a in ("whole", "first", "last", "plain", "between", "sram")]
def one(tag, case):
    out = here/"cg"/f"micro-{tag}-{case}"
    r = subprocess.run(["valgrind", "-q", "--tool=callgrind", "--smc-check=all", "--toggle-collect=*spike::window*", f"--callgrind-out-file={out}",
        here/"bin"/f"{tag}-micro", case.rstrip("+"), *(["changed"] if "+" in case else [])], capture_output=True, text=True, timeout=600)
    if r.returncode: raise SystemExit(f"{tag} {case}: {r.stderr[-500:]}")
    return int(re.search(r"^(?:totals|summary): (\d+)", out.read_text(), re.M)[1]) / 40000, r.stdout.strip()
tags = sys.argv[1:]
with concurrent.futures.ThreadPoolExecutor(6) as pool:
    got = {(t, c): pool.submit(one, t, c) for t in tags for c in cases}
print(f"{'case':16}" + "".join(f"{t:>14}" for t in tags))
for c in cases:
    r = [got[t, c].result() for t in tags]
    print(f"{c:16}" + "".join(f"{x[0]:14.1f}" for x in r) + ("" if len({x[1] for x in r}) == 1 else "  OUTPUTS DIFFER"))
