"""diff.py BENCHMARK TAG TAG: the functions whose self instructions differ most between two runners, percent of the first's window"""
import re, subprocess, sys, pathlib, collections
here = pathlib.Path(__file__).resolve().parent; name, a, b = sys.argv[1:4]; got = {}
for t in (a, b):
    c = collections.Counter()
    for l in subprocess.run(["callgrind_annotate","--auto=no","--threshold=100",str(here/"cg"/t/name/"callgrind.out")],capture_output=True,text=True).stdout.splitlines():
        m = re.match(r"\s*([\d,]+) \([ \d.]+%\)\s+(\S.*)", l)
        if m and "PROGRAM TOTALS" not in l:
            f = re.sub(r"sim_\w+::|sim::|machine::|\?\?\?:|native::Armv8m, ", "", m[2].split(" [")[0]); f = re.sub(r"<.*?\{closure#0\}>", "<..>", f); c[f[:90]] += int(m[1].replace(",",""))
    got[t] = c
w = sum(got[a].values()); print(name, a, w, b, sum(got[b].values()))
for f in sorted(set(got[a])|set(got[b]), key=lambda f: -abs(got[b][f]-got[a][f]))[:int(sys.argv[4]) if len(sys.argv)>4 else 9]:
    print(f"{100*(got[b][f]-got[a][f])/w:+7.2f}  {got[a][f]:>10} {got[b][f]:>10}  {f}")
