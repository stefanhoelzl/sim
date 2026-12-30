"""compare.py BASE TAG...: per benchmark, the window's instructions of BASE and the changes of each TAG in percent; `*` where the generated code's moved."""
import json, pathlib, sys
here = pathlib.Path(__file__).resolve().parent
load = lambda t: json.loads((here/"json"/f"{t}.json").read_text())["benchmarks"]
base, tags = load(sys.argv[1]), sys.argv[2:]
got = {t: load(t) for t in tags}
w = lambda n: n["generated"] + n["rust"]
print(f"{'benchmark':28}{sys.argv[1]:>12}" + "".join(f"{t:>13}" for t in tags))
for b in base:
    print(f"{b:28}{w(base[b]):12}" + "".join(f"{100*(w(got[t][b])/w(base[b])-1):+12.2f}" + ("*" if got[t][b]["generated"] != base[b]["generated"] else " ") for t in tags))
s = lambda n: sum(w(x) for x in n.values())
print(f"{'all':28}{s(base):12}" + "".join(f"{100*(s(got[t])/s(base)-1):+12.2f} " for t in tags))
