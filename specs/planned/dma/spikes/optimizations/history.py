"""history.py: the windows (generated + rust) of the committed bench/numbers.toml at each feature's commit, for the benchmarks named."""
import subprocess, sys, tomllib
marks = [("main","a2689f746"),("3a","14204768b"),("3b","0f777c49b"),("4b","3ed21a613"),("8","0e1799ab5"),("9","e1b357611"),("10","67ceb2512"),("11","49de735d2")]
extra = subprocess.run(["git","log","--format=%h %s","a2689f746..HEAD","--","bench/numbers.toml"],capture_output=True,text=True).stdout
print(extra)
if len(sys.argv)>1:
    marks=[tuple(m.split("=")) for m in sys.argv[1].split(",")]
rows={}
for tag,ref in marks:
    t=tomllib.loads(subprocess.run(["git","show",f"{ref}:bench/numbers.toml"],capture_output=True,text=True).stdout)
    b=t["numbers"] if "numbers" in t else t
    if tag==marks[0][0]: print(t.keys())
    rows[tag]=t
names=sys.argv[2:]
key=[k for k in rows[marks[-1][0]] if isinstance(rows[marks[-1][0]][k],dict) and "coremark" in rows[marks[-1][0]][k] and isinstance(rows[marks[-1][0]][k]["coremark"],dict)][0]
print(f"{'':32}"+"".join(f"{m:>15}" for m,_ in marks))
for n in names or rows[marks[-1][0]][key]:
    out=f"{n:32}"
    for m,_ in marks:
        v=rows[m].get(key,{}).get(n)
        out+=f"{(v['generated']+v['rust']) if v else 0:>15}"
    print(out)
