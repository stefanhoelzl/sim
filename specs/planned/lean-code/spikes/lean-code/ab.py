"""ab.py OUT NAME=RUNNER... [--bench] [--rounds]: pinned A/B; accepts only runs with little SMT contention."""
import sys
sys.argv0=sys.argv[:]
src=open('SCRATCH/pc.py').read()
src=src.rsplit('main()',1)[0]
exec(src)
EV.clear(); EV.update(cycles=(0,0),instr=(0,1),smt=(4,0x1000001A0|0x6000),fe=(4,0x1000001A0|0x0100),brmiss=(0,5),stli=(4,0x0224))
LIM=10.0
def sib(c): return [x for x in core.thread_siblings(c) if x!=c][0]
def quietest():
    a=core.cpu_ticks(); time.sleep(0.1); b=core.cpu_ticks()
    return min(sorted({min(core.thread_siblings(c)) for c in os.sched_getaffinity(0)})[1:], key=lambda c:(b[c]-a[c])+(b[sib(c)]-a[sib(c)]))
def go(argv,d):
    best=None
    for t in range(6):
        r=one(argv,d,[quietest()]); r['smtp']=100*r['smt']/(6*r['cycles'])
        if best is None or r['smtp']<best['smtp']: best=r
        if r['smtp']<LIM: return r
    return best
a=sys.argv[1:]; out=pathlib.Path(a.pop(0)); benches=BENCHMARKS; rounds=5; runners=[]
while a:
    x=a.pop(0)
    if x=='--bench': benches=a.pop(0).split(',')
    elif x=='--rounds': rounds=int(a.pop(0))
    else: runners.append(x.split('=',1))
elfs=build.elf_dir('cpu-only'); res={}
import statistics
names=[n for n,_ in runners]; tot={n:0 for n in names}; toti={n:0 for n in names}
for b in benches:
    for k in range(rounds):
        for n,r in runners[k%len(runners):]+runners[:k%len(runners)]:
            res.setdefault(b,{}).setdefault(n,[]).append(go([r,elfs/f'{b}.elf'],out.parent/'runab'))
    med={n:min(x['cycles'] for x in res[b][n]) for n in names}
    ins={n:min(x['instr'] for x in res[b][n]) for n in names}
    for n in names: tot[n]+=med[n]; toti[n]+=ins[n]
    z=names[0]
    print(f"{b:15} {med[z]/1e6:7.0f}M ipc {ins[z]/med[z]:.2f}",*(f"| {n} cyc {100*(med[n]/med[z]-1):+6.1f}% ins {100*(ins[n]/ins[z]-1):+6.1f}%" for n in names[1:]), f"smt {statistics.median(x['smtp'] for n in names for x in res[b][n]):.0f}%",flush=True)
z=names[0]; print('all',*(f"| {n} cyc {100*(tot[n]/tot[z]-1):+6.2f}% ins {100*(toti[n]/toti[z]-1):+6.2f}%" for n in names[1:]))
out.write_text(json.dumps(res))
