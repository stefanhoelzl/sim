"""hot.py TAG BENCHMARK SYMBOL-SUBSTRING [MIN]: the listing of a function of bin/TAG with the executions of each instruction in the window
(callgrind --dump-instr of ./x bench); instructions under MIN executions are left out."""
import pathlib, re, subprocess, sys
here = pathlib.Path(__file__).resolve().parent
tag, name, want = sys.argv[1:4]; low = int(sys.argv[4]) if len(sys.argv) > 4 else 1
binary = here/"bin"/tag
def counts(path):
    """Self instructions by address in the object file."""
    out, addr, ob, names, skip = {}, 0, "", {}, False
    base = None
    for line in open(path):
        line = line.rstrip("\n")
        if line.startswith("ob="):
            m = re.match(r"ob=\((\d+)\)(?: (.*))?", line); 
            if m[2]: names[m[1]] = m[2]
            ob = names[m[1]]; continue
        if line.startswith("cob="):
            m = re.match(r"cob=\((\d+)\)(?: (.*))?", line)
            if m[2]: names[m[1]] = m[2]
            continue
        if line.startswith("calls="): skip = True; continue
        if line and (line[0] in "+-*0123456789"):
            f = line.split()
            a = f[0]
            addr = addr if a == "*" else addr + int(a[1:], 0) if a[0] == "+" else addr - int(a[1:], 0) if a[0] == "-" else int(a, 0)
            if skip: skip = False; continue
            if len(f) > 2 and ob.endswith(str(binary)): out[addr] = out.get(addr, 0) + int(f[2])
    return out
c = counts(here/"cg"/tag/name/"callgrind.out")
syms = [l.split(None, 2) for l in subprocess.run(["nm","-C","-n",str(binary)],capture_output=True,text=True).stdout.splitlines() if len(l.split(None,2))==3]
k = max((i for i,s in enumerate(syms) if want in s[2]), key=lambda i: sum(v for a,v in c.items() if int(syms[i][0],16) <= a < int(syms[i+1][0],16)))
s, e = int(syms[k][0],16), int(syms[k+1][0],16)
print(syms[k][2], "total", sum(v for a,v in c.items() if s<=a<e))
for l in subprocess.run(["objdump","-d","-C","--no-show-raw-insn",f"--start-address={s}",f"--stop-address={e}",str(binary)],capture_output=True,text=True).stdout.splitlines():
    m = re.match(r"\s+([0-9a-f]+):\s+(.*)", l)
    if m and c.get(int(m[1],16),0) >= low: print(f"{c[int(m[1],16)]:>10} {m[1]} {re.sub(r'<.*?([+]0x[0-9a-f]+)?>$', lambda x: x[0][-90:], m[2])}")
