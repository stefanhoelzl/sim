import contextlib,io,random
with contextlib.redirect_stdout(io.StringIO()): exec(open(__import__("pathlib").Path(__file__).with_name("sim.py")).read())
def nxt_arr(b,fi,m,n):
    """no later than the m-th arrival (m>=1) at FIFO fi after n, INF where none can come without a write"""
    f=b.f[fi]
    if f.ctrl&16: return INF
    if f.ctrl&8:
        s=f.other; A=sorted(a for a,_ in s.tx if a>n)
        if m<=len(A): return A[m-1]
        if s.ctrl&16: return INF
        if not any(c.r[0]&1 for c in b.d): return INF
        return (A[-1] if A else n+1)+s.P()*(m-len(A))
    return f.src+f.P()*(m-1) if f.src<INF else INF
def nxt_free(b,fi,m,first,n):
    f=b.f[fi]; A=sorted(a for a,_ in f.tx if a>n)
    return A[m-1] if m<=len(A) else (A[-1] if A else first)+f.P()*(m-len(A))
def reach(b,c,L,n):
    q=c.r[0]>>12&15; B=(c.r[0]>>16&15)+1
    if c.wait: return INF
    base=c.at+4*(L-1) if c.at<INF else INF
    if q==0: return base
    first=c.at if c.at<INF else n+1
    lo=first+4*(L-1)
    if q<=2:
        if c.at>=INF and not b.f[q-1].ctrl&4: return INF
        if B>1: return lo if c.at<INF else nxt_arr(b,q-1,1,n)+4*L
        m=L-max(len(b.f[q-1].q),1 if c.at<INF else 0)
        if m<=0: return lo
        a=nxt_arr(b,q-1,m,n); return INF if a>=INF else max(lo,a+4)
    if q<=4:
        if c.at>=INF and not b.f[q-3].ctrl&4: return INF
        if B>1: return lo
        m=L-max(8-b.f[q-3].held(n),1 if c.at<INF else 0)
        return lo if m<=0 else max(lo,nxt_free(b,q-3,m,first,n)+4)
    k=b.c[q-5]; inflight=c.left+c.latch*B; m=L-inflight
    if m<=0: return lo
    if not k.ctrl&1: return INF
    R1=k.rel+1; w=k.w+((n-k.w)//R1+1)*R1; j=-(-m//B)
    return max(lo,w+(j-1)*R1+4*(m-(j-1)*B))
def bound(b):
    """The host asks inside cycle b.t, before its requests are judged: the bound takes them as they stand now, and a
    further access of the core at b.t asks again."""
    keep=[(c.at,c.latch,c.left) for c in b.d]; b.requests(); x=bound_judged(b)
    for c,(c.at,c.latch,c.left) in zip(b.d,keep): pass
    return x
def bound_judged(b):
    n=b.t; out=INF
    for i,c in enumerate(b.d):
        r=c.r
        if not r[0]&1: continue
        # a beat that writes a register which sets a pace, and a list's load, are events of the host
        if W<=r[8]<W+0x20000 and (r[8]&0xFFF) in PACE.get((r[8]-W)>>12,()): out=min(out,reach(b,c,1,n))
        if r[0]&0x40: out=min(out,reach(b,c,r[12],n))
        if b.lines()>>i&1: continue
        Ls=[]
        if r[0]&2: Ls.append(r[12])
        if r[0]&4: h=r[12]-c.n//2; Ls.append(h if h>0 else r[12]+(1 if r[0]&0x40 else c.n-c.n//2 if r[0]&0x20 else 10**9))
        if r[0]&16 and r[24]: h=r[24]-c.moved; Ls.append(h if h>0 else r[12]+(1 if r[0]&0x40 else r[24] if r[0]&0x20 else 10**9))
        if r[0]&8:
            sz=1<<(r[0]>>9&3)
            for k in range(r[12]):
                if not(b.ok(r[4]+(k*sz if r[0]&0x80 else 0),sz) and b.ok(r[8]+(k*sz if r[0]&0x100 else 0),sz)): Ls.append(k+1); break
        for L in Ls:
            if L<10**9: out=min(out,reach(b,c,L,n))
    f=b.f[1]
    if f.ctrl&2 and not f.idle and not f.ctrl&16:
        out=min(out,f.idle_at); 
        if True:
            a=nxt_arr(b,1,1,n); out=min(out,INF if a>=INF else a+2*f.P())
    u=b.u
    if u[0x100]&1 and u[0x100]&6 and not b.lines()>>8&1: out=min(out,b.px+[2,4,6,4][u[0x100]>>4&3]*((u[0x108]>>16)*(u[0x108]&0xFFFF)-b.k-1))
    return out
PACE={1:(0,4),13:(0,4),14:(0,4),2:(0,4),12:(0,4)}
def setup(R):
    b=Board()
    for a in range(0,0x800,4): b.mem(a,4,R.randrange(1<<32))
    def w(o,v): b.wr(o,v)
    P=[R.choice([1,3,4,5,10,64,100]) for _ in range(5)]
    w(F0+4,P[0]); w(F1+4,P[1])
    mode=R.choice(["wire","src"]); w(F1,(8 if mode=="wire" else 1)|R.choice([0,2,2])|4); w(F0,4|R.choice([0,0,1]))
    for k,p in zip((0x1000,0xD000,0xE000),P[2:]): w(k+4,p*R.choice([1,5])); w(k,1)
    for ch in R.sample(range(8),R.choice([1,2,3,5])):
        q=DM+32*ch; req=R.choice([0,1,2,2,3,3,3,5,6]); en=R.choice([0,2,4,6,8,10,16,18,22,30]); n=R.choice([1,2,3,7,8,9,16,33,60,404 if req else 20])
        burst=R.choice([0,0,0,3]); mark=R.choice([0,1,2,n])
        w(q+MK,mark); src,dst,c=0x400,0x2000+0x800*ch,0x480
        if req in(1,2): src=W+(F0 if req==1 else F1)+8; c=0x500
        if req in(3,4): dst=W+(F0 if req==3 else F1)+16
        if req in(5,6): dst=W+PO+0x40
        if R.random()<.08: dst=W+R.choice([F0,F1,0x1000])+4; b.mem(0x400,4,7); c=0x400
        if R.random()<.15 and c&0x100: dst=R.choice([0xFFF0,0xFFFF,0x3002])
        ctrl=1|en|c|req<<12|burst<<16
        if R.random()<.25 and n<40:
            for i in range(4):
                a=0x300+32*i+0x1000+0x100*ch
                for o,v in zip(range(0,20,4),(src,dst,R.choice([n,1,2]),0x1300+0x100*ch+32*((i+1)%4) if i<3 or R.random()<.5 else 0,R.choice([1<<31,1<<31,0]) if i else 1<<31)): b.mem(a+o,4,v)
            w(q+NX,0x1300+0x100*ch); w(q+C,ctrl|0x40)
        else:
            w(q+S,src); w(q+D,dst); w(q+N,n); w(q+C,ctrl|R.choice([0,0,0x20]))
    if R.random()<.3: w(0xB11C,0x8000); w(0xB108,R.choice([1,5])<<16|R.choice([1,4])); w(0xB100,0x403)
    return b
import sys
seed=int(sys.argv[1]) if len(sys.argv)>1 else 8
R=random.Random(seed); CORE=random.Random(seed+100); core=0; late=notafter=rises=evals=cyc=0; naive_late=0; ex=None
for cfg in range(3000):
    b=setup(R); T=1500; pend=[]; prev=b.lines()
    hist=[]
    for t in range(T):
        x=bound(b); notafter+=x<=b.t; hist.append((b.t,x))
        b.advance(b.t+1); l=b.lines()
        if l&~prev:
            rises+=1
            for (n,y) in hist:
                if y>b.t:
                    late+=1
                    if ex is None: ex=(cfg,n,y,b.t,bin(l&~prev))
            hist=[]
        elif hist and len(hist)>3000: hist=[]
        prev=l
        if R.random()<.02: # a handler: clear what is up
            for ch in range(8): b.wr(DM+32*ch+16,31)
            b.wr(F1+12,14); prev=b.lines(); hist=[]
        if CORE.random()<.05: # the core at a peripheral, often in the cycle of a request
            f=CORE.choice((F0,F1)); core+=1
            CORE.choice((lambda:b.rd(f+8),lambda:b.wr(f+16,1),lambda:b.rd(C0+12),lambda:b.wr(f,b.rd(f)^4)))()
            prev=b.lines(); hist=[]
    # host that jumps
    cyc+=T
print("seed",seed,"configs 3000, accesses of the core",core,"rises",rises,"| bounds later than the next rise:",late,"| bounds not after now:",notafter,ex)
# cost: evaluations of a jumping host, and the first bounds of the coordinator's lengths
for n in (1,8,9,60,404):
    b=Board(); b.wr(F0+4,64); b.wr(F0,4); b.wr(F1+4,64); b.wr(F1,8)
    for t,k,o,v in start(0x3083|0,0,W+F0+16,n): b.wr(o,v)
    x0=bound(b); ev=0
    while not b.lines()&1:
        x=bound(b); b.advance(x); ev+=1
    print("send",n,"beats at PERIOD 64: first bound",x0,"DONE at",b.t,"host events",ev,"| max(4L, P(L-8))",max(4*n,64*(n-8)))
for n in (1,8,60,404):
    b=Board(); b.wr(F0+4,64); b.wr(F0,1|4)
    for t,k,o,v in start(0x1503,W+F0+8,0x100,n): b.wr(o,v)
    x0=bound(b); ev=0
    while not b.lines()&1: x=bound(b); b.advance(x); ev+=1
    print("receive",n,"from the source: first bound",x0,"DONE at",b.t,"host events",ev)
for n in (60,404): # an exchange over the wire
    b=Board(); b.wr(F0+4,64); b.wr(F0,4); b.wr(F1+4,64); b.wr(F1,0xC)
    for o in start(0x1103 if 0 else 0x2103,W+F1+8,0x4000,n,1): b.wr(o[2],o[3])
    for o in start(0x3083,0,W+F0+16,n): b.wr(o[2],o[3])
    ev=0; seen=[]
    while b.lines()&3!=3:
        x=bound(b)
        if x>=INF: break
        b.advance(x); ev+=1
        if b.lines() and (not seen or seen[-1][1]!=b.lines()): seen.append((b.t,b.lines()))
    print("exchange",n,seen,"host events",ev)
b=Board(); b.wr(F0+4,64); b.wr(F0,4); b.wr(F1+4,64); b.wr(F1,0xE)
for o in start(0x2121|0x100,W+F1+8,0x4000,256,1): b.wr(o[2],o[3])
for o in start(0x3081,0,W+F0+16,64): b.wr(o[2],o[3])
ev=0
while not b.lines()&512: x=bound(b); b.advance(x); ev+=1
print("idle after 64 items of a silent sender at",b.t,"host events",ev)
# the formula taken from now, in mid-transfer
b=Board(); b.wr(F0+4,64); b.wr(F0,4)
for o in start(0x3083,0,W+F0+16,60): b.wr(o[2],o[3])
bad=[]
while not b.lines()&1:
    L=b.d[0].r[12]; free=8-b.f[0].held(b.t); bad.append((b.t,b.t+max(4*L,64*(L-free)))); b.advance(b.t+1)
print("now + max(4L, P(L-free)): later than DONE at",b.t,"in",sum(y>b.t for _,y in bad),"of",len(bad),"cycles, by up to",max(y for _,y in bad)-b.t)
