import subprocess,os,sys,statistics
# w.py ELF_DIR [BASE_RUNNER]: wall time per stop; with BASE_RUNNER also the unmodified product's runner, as 'base'.
D=sys.argv[1]
BASE=sys.argv[2] if len(sys.argv)>2 else None
B=['coremark','embench-aha-mont64','embench-statemate','embench-wikisort']
def run(b,n,k,m):
    r=BASE if m=='base' else 'target/native/release/examples/steps'
    o=subprocess.run([r,f'{D}/{b}.elf',str(n),str(k)],env={**os.environ,'SIM_STEP':str(0 if m=='base' else m)},capture_output=True,text=True,timeout=60).stdout
    return int([l for l in o.splitlines() if l.startswith('ns ')][0][3:])
for b in B:
    r={}
    for i in range(15):
        for m in (['base'] if BASE else [])+[0,1,2]: r.setdefault(m,[]).append(run(b,100,50000,m))
        r.setdefault('run',[]).append(run(b,5000000,1,0)/50000)
    print(b,{k:(round(statistics.median(v)),round(min(v))) for k,v in r.items()},'(median,min) ns per 100 cycles; run = no stops')
