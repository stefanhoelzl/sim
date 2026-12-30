"""measure.py TAG[,TAG...] [ELF...]: gen and rust per benchmark by tools/bench, percent against the first tag."""
import sys, pathlib, concurrent.futures, json
R = pathlib.Path(__file__).resolve().parents[2]
sys.dont_write_bytecode = True
sys.path[:0] = [str(R/"tools/bench"), str(R/"tools/gate"), str(R/"tools")]
import bench, build
from common import BENCHMARKS
S = R/"target/spike"; elfs = build.elf_dir()
tags = sys.argv[1].split(","); names = sys.argv[2:] or list(BENCHMARKS)
names = [b for b in BENCHMARKS if any(b == n or n.endswith("*") and b.startswith(n[:-1]) for n in names)]
cache = S/"results.json"; got = json.loads(cache.read_text()) if cache.exists() else {}
def one(t, b):
    k = f"{t} {b}"
    if k not in got:
        n = bench.measure_one(S/"bin"/t, elfs/f"{b}.elf", S/"cg"/t); got[k] = [n["generated"], n["rust"]]
    return got[k]
with concurrent.futures.ThreadPoolExecutor(12) as p:
    list(p.map(lambda x: one(*x), [(t, b) for t in tags for b in names]))
cache.write_text(json.dumps(got))
print(f"{'':28}" + "".join(f"{t:>14}" for t in tags))
for b in names:
    r = [one(t, b) for t in tags]; w = [sum(x) for x in r]
    print(f"{b:28}{w[0]:>14}" + "".join(f"{100*(x/w[0]-1):+13.3f}%" for x in w[1:]) + ("" if all(x[0] == r[0][0] for x in r) else "  GENERATED DIFFERS"))
