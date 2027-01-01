"""calls.py BENCHMARK TAG...: per function of the access path, self instructions of the window, by tag, grouped"""
import re, subprocess, sys, pathlib, collections
here = pathlib.Path(__file__).resolve().parent
name, tags = sys.argv[1], sys.argv[2:]
rows = collections.defaultdict(dict)
def group(f):
    if re.match(r"0x|\?\?\?:0x", f): return "generated code"
    m = re.search(r"native::(read|write)_at::<.*?, (?:\d+, )sim_engine::native::To<(\d+)>", f)
    if m: return f"row {m[1]} target {m[2]}"
    m = re.search(r"native::(read|write)::<", f)
    if m: return f"helper {m[1]}"
    m = re.search(r"native::(\w+)", f)
    if m: return f"native::{m[1]}"
    if "BenchFlag" in f or "BenchCounter" in f or "Fifo" in f or "BenchPort" in f or "peripherals" in f: return "models, called"
    return "the rest"
for t in tags:
    out = subprocess.run(["callgrind_annotate","--auto=no","--threshold=100",str(here/"cg"/t/name/"callgrind.out")],capture_output=True,text=True).stdout
    for l in out.splitlines():
        m = re.match(r"\s*([\d,]+) \([ \d.]+%\)\s+(\S.*)", l)
        if m and "PROGRAM TOTALS" not in l:
            g = group(m[2].split(" [")[0].replace("???:","",1)); rows[g][t] = rows[g].get(t,0) + int(m[1].replace(",",""))
print(f"{name:30}" + "".join(f"{t:>14}" for t in tags))
for g, v in sorted(rows.items(), key=lambda x: -max(x[1].values())):
    print(f"{g:30}" + "".join(f"{v.get(t,0):>14}" for t in tags))
