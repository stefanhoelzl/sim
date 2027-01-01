"""versus.py: windows of the recommended patches (B2; B2-N with none listed) against L, N, and main's committed numbers."""
import json, subprocess, tomllib, pathlib
here = pathlib.Path(__file__).resolve().parent
of = {t: json.loads((here/"json"/f"{t}.json").read_text())["of"] for t in ("L","N","B2","B2-N")}
main = tomllib.loads(subprocess.run(["git","show","a2689f746:bench/numbers.toml"],capture_output=True,text=True).stdout)
now = tomllib.loads(pathlib.Path("bench/numbers.toml").read_text())
w = lambda v: v["generated"]+v["rust"]
print(f"{'benchmark':30}{'L':>12}{'five patches':>14}{'to L':>9}{'to main':>9}{'L to main':>10}{'none listed, to N':>19}  generated code equal: L, N")
for n in now["elfs"]:
    l, b = w(of["L"][n]), w(of["B2"][n]); m = main["benchmarks"].get(n)
    vs = lambda x: f"{100*(x/w(m)-1):+.2f}" + ("" if main["elfs"].get(n)==now["elfs"][n] else "*") if m else "-"
    print(f"{n:30}{l:>12}{b:>14}{100*(b/l-1):>+9.2f}{vs(b):>9}{vs(l):>10}{100*(w(of['B2-N'][n])/w(of['N'][n])-1):>+19.2f}  {of['L'][n]['generated']==of['B2'][n]['generated']}, {of['N'][n]['generated']==of['B2-N'][n]['generated']}")
