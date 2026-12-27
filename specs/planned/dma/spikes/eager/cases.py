"""The hand-worked cases and seeded traces of bench-dma.md's stepping model, as text for the replay on the Rust prototype."""
import contextlib,io,pathlib,random,sys
sp=pathlib.Path(sys.argv[1]); seeds=int(sys.argv[2])
B=0x20000000
src=(sp/'sim.py').read_text()
src=src.replace("if a+n>len(b.ram): return None","a-=0x20000000\n        if a<0 or a+n>len(b.ram): return None")
src=src.replace("if 0xE000<=a<0xF000: return None","if 0: return None")
src=src.replace("return a&(n-1)==0 and a+n<=len(b.ram)","return a&(n-1)==0 and 0<=a-0x20000000 and a-0x20000000+n<=len(b.ram)")
src=src.replace("a==0 or a>=W or a&3 or a+20>len(b.ram)","a==0 or a>=W or a&3 or a<0x20000000 or a-0x20000000+20>len(b.ram)")
src=src.replace("and ad(*q)+sz[q[2]]<=len(b.ram)","and 0<=ad(*q)-0x20000000 and ad(*q)-0x20000000+sz[q[2]]<=len(b.ram)")
src=src.replace("b.ram=bytearray(0x10000)","b.ram=bytearray(0xC0000)")
head=src[:src.index("DM=0xB000")]
g={}; exec(head+"\nW=0x40400000\n",g); Board=g['Board']
out=[]
DM,F0,F1,C0,C1,C2,PO=0xB000,0x2000,0xC000,0x1000,0xD000,0xE000,0x3000
W=0x40400000
class T:
    def __init__(s,name,ram): 
        out.append('trace '+name); s.b=Board(); s.t=0
        for a,v in ram.items(): s.b.mem(B+a,4,v); out.append('S %x %x'%(B+a,v))
    def at(s,t): s.b.advance(t); s.t=t
    def w(s,off,v): s.b.wr(off,v&0xFFFFFFFF); out.append('W %d %x %x'%(s.t,off,v&0xFFFFFFFF))
    def r(s,off): out.append('R %d %x %x'%(s.t,off,s.b.rd(off)&0xFFFFFFFF))
    def m(s,a): out.append('M %d %x %x'%(s.t,B+a,s.b.mem(B+a,4)))
    def c(s,a,v): s.b.mem(B+a,4,v); out.append('C %d %x %x'%(s.t,B+a,v))
    def l(s): out.append('L %d %x'%(s.t,s.b.lines()))
def seeded(seed,kinds):
    R=random.Random(seed); ram={4*i:R.getrandbits(32) for i in range(64)}
    lists=[]
    # descriptor rings of 3 at 0x800 per channel
    ch=R.sample(range(8),R.randint(1,4)); setup=[]
    for c in ch:
        q=DM+32*c; req=R.choice(kinds); size=R.choice([0,1,2]); n=R.choice([1,2,3,5,8,13,20])
        dst,srcA=B+0x400+0x80*c,B+4*R.randint(0,16)
        sinc,dinc=0x80,0x100
        if req in(1,2): srcA=W+[F0,F1][req-1]+8; sinc=0
        elif req in(3,4): dst=W+[F0,F1][req-3]+16; dinc=0
        elif req>4 and R.random()<.5: dst=W+PO+0x40; dinc=0; size=2
        if R.random()<.06: dst=0x30000000; dinc=0x100
        if R.random()<.06: srcA|=1
        ctrl=1|R.getrandbits(4)<<1|size<<9|req<<12|R.choice([0,0,0,3,7])<<16|sinc|dinc
        mode=R.random()
        if mode<.3: ctrl|=0x20
        elif mode<.6:
            ctrl|=0x40; k=3
            for i in range(k):
                d=0x800+0x100*c+0x20*i
                own=0x80000000 if R.random()<.8 else 0
                nx=B+0x800+0x100*c+0x20*((i+1)%k) if R.random()<.9 else 0
                for j,v in enumerate((srcA,dst,R.choice([1,2,4,7]),nx,own)): ram[d+4*j]=v
            setup.append([(q+20,B+0x800+0x100*c),(q+24,R.randint(0,3)),(q,ctrl)]); continue
        setup.append([(q+4,srcA),(q+8,dst),(q+12,n),(q+24,R.randint(0,4)),(q,ctrl)])
    t=T('seed %d'%seed,ram)
    for f in(F0,F1): t.w(f+4,R.choice([1,3,7,20,64])); t.w(f,4|R.choice([1,8,8])|R.choice([0,2]))
    for c in(C0,C1,C2): t.w(c+4,R.choice([3,10,29,60,99])); t.w(c,1)
    if 'u' in kinds[-1:] : pass
    for s in setup:
        for a in s: t.w(*a)
        if R.random()<.5: t.at(t.t+R.randint(0,30))
    for _ in range(80):
        t.at(t.t+R.choice([0,1,2,3,4,R.randint(0,40),R.randint(0,300)]))
        c=R.choice(ch); q=DM+32*c; k=R.random()
        if k<.3:  # the core in the cycle of an arrival, a freed place, or a wrap
            i=R.randint(0,1); f=t.b.f[i]; o=t.b.f[1-i]; n=R.randint(0,2); w=t.b.c[n]
            due=[a for a in (f.src,*(x for x,_ in o.tx),*(x for x,_ in f.tx)) if t.t<a<1<<60]
            wrap=R.random()<.3 and w.ctrl&1
            if wrap: t.at(w.w+((t.t-w.w)//(w.rel+1)+1)*(w.rel+1))
            elif due: t.at(min(due))
            FI,CN=[F0,F1][i],[C0,C1,C2][n]
            for _ in range(R.randint(1,2)):
                x=R.randint(0,9)
                if wrap: [lambda:t.r(CN+12),lambda:t.w(CN,0),lambda:t.w(CN,1),lambda:t.w(CN+4,R.choice([5,33])),lambda:t.w(q,t.b.d[c].r[0]&~1),lambda:t.w(q,t.b.d[c].r[0]|1)][x%6]()
                else: [lambda:t.r(FI+8),lambda:t.w(FI+16,R.getrandbits(8)),lambda:t.w(FI,f.ctrl&~4),lambda:t.w(FI,f.ctrl|4),lambda:t.w(FI,f.ctrl|16),lambda:t.w(FI,f.ctrl&~16),lambda:t.r(FI+12),lambda:t.r(FI+8),lambda:t.w(q,t.b.d[c].r[0]&~1),lambda:t.w(q,t.b.d[c].r[0]|1)][x]()
            continue
        if k<.35: t.r(q+R.choice([0,4,8,12,16,20]))
        elif k<.5: t.m(4*R.randint(0,0x400))
        elif k<.6: t.l()
        elif k<.7: t.w(q+16,R.getrandbits(5))
        elif k<.76: t.w(R.choice([F0,F1])+16,R.getrandbits(8))
        elif k<.82: t.r(R.choice([F0,F1])+R.choice([8,12,12]))
        elif k<.86: t.w(R.choice([F0,F1])+12,R.getrandbits(4))
        elif k<.89: t.w(R.choice([C0,C1,C2])+4,R.choice([5,33]))
        elif k<.92: t.w(R.choice([F0,F1])+4,R.choice([2,9,40]))
        elif k<.94: t.w(q,t.b.d[c].r[0]&~1)
        elif k<.97: t.w(q,t.b.d[c].r[0]|1)
        else:
            d=0x800+0x100*c+0x20*R.randint(0,2)+16; t.c(d,0x80000000)
    t.at(t.t+500)
    for a in range(0,0x1000,4): 
        if a>=0x400: t.m(a)
    for c in ch: [t.r(DM+32*c+o) for o in(0,4,8,12,16,20)]
def unit(seed):
    R=random.Random(seed); t=T('unit %d'%seed,{4*i:R.getrandbits(32) for i in range(256)}); U=DM+0x100
    m=R.randint(0,3); f=[R.randint(0,1) for _ in range(3)]
    if (m in(1,2) and f[0])or(m>1 and f[1]): f[2]=1
    if m>1: f[1]=1; f[2]=1
    pl,nl=R.randint(1,6),R.randint(1,4)
    for o,v in((8,pl<<16|nl),(12,B+4*R.randint(0,8)),(16,R.randint(-3,3)&0xFFFFFFFF),(20,B+0x200),(24,R.randint(-3,3)&0xFFFFFFFF),(28,B+R.choice([0x200,0x300,0x300,0xBFFFC,0x302 if f[2] else 0x300])),(32,R.randint(-3,3)&0xFFFFFFFF),(36,R.getrandbits(32)),(40,R.choice([255,128,R.randint(0,255)]))): t.w(U+o,v)
    t.w(U,1|R.getrandbits(2)<<1|m<<4|f[0]<<8|f[1]<<9|f[2]<<10)
    for _ in range(12): t.at(t.t+R.randint(0,14)); t.r(U); t.m(0x200+4*R.randint(0,0x7F)); t.l(); t.r(U+4)
    t.at(t.t+300)
    for a in range(0x200,0x500,4): t.m(a)
    t.r(U); t.r(U+4)
# the cases of sim.py and cases2.py, their RAM at SRAM's base; those that need the refusing range are left out
def moved(v): return v if v>=W else 0x30000000 if v==0x20000000 else v+B if v<0xFFF0 else v-0xFFFE+0x200BFFFE
def run(name,ops,ram=None):
    ram=dict(ram or {})
    if any(x[1]=='W' and x[-1]==0xE000 for x in ops): return
    lists={x[-1] for x in ops if x[1]=='W' and x[2]&0xFF1F==DM+20}
    for _ in range(3): lists|={ram[a+12] for a in lists if ram.get(a+12)}
    for a in lists:
        for o in(0,4,12):
            v=ram.get(a+o,0)
            if o!=12 or v: ram[a+o]=moved(v)
    t=T(name.replace(' ','-'),ram)
    for op in ops:
        tt,k,*x=op; t.at(tt)
        if k=='W':
            o,v=x; dma=o>>12==0xB
            if dma and (o&0xFFF<0x100 and o&31 in(4,8,20) or o&0xFFF in(0x10C,0x114,0x11C)): v=moved(v)
            t.w(o,v)
        elif k=='R': t.r(x[0])
        elif k=='L': t.l()
        elif k=='M': t.m(x[0]&~3)
        elif k=='S': t.c(x[0],x[1])
G={'run':run,'W':W}
body=src[src.index("DM=0xB000"):]; body=body[:body.index("def run(")]+body[body.index("C,S,D,N,ST,NX,MK="):]
with contextlib.redirect_stdout(io.StringIO()):
    exec(body,G); two=(sp/'cases2.py').read_text().splitlines()
    # the case on a refusing range runs a board of its own: left out
    skip=[i for i,l in enumerate(two) if l.startswith(('def put(','run_on('))]
    if skip: del two[skip[0]:skip[-1]+1]
    exec('\n'.join(l for l in two if 'exec(open' not in l and not l.startswith('import')),G)
cases=len([l for l in out if l.startswith('trace')])
for s in range(seeds): seeded(s,[0,1,2,3,4,5,6,7])
for s in range(seeds): unit(s)
print(cases,'cases',file=sys.stderr); print('\n'.join(out))
