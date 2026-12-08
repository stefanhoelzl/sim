import subprocess,os,sys,statistics
D=sys.argv[1]
B=['coremark','embench-aha-mont64','embench-statemate','embench-wikisort']
def run(b,n,k,m):
    o=subprocess.run(['target/native/release/examples/steps',f'{D}/{b}.elf',str(n),str(k)],env={**os.environ,'SIM_STEP':str(m)},capture_output=True,text=True,timeout=60).stdout
    return int([l for l in o.splitlines() if l.startswith('ns ')][0][3:])
for b in B:
    r={}
    for i in range(15):
        for m in (0,1,2): r.setdefault(m,[]).append(run(b,100,50000,m))
        r.setdefault('run',[]).append(run(b,5000000,1,0)/50000)
    print(b,{k:(round(statistics.median(v)),round(min(v))) for k,v in r.items()},'(median,min) ns per 100 cycles; run = no stops')
