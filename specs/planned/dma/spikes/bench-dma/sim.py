"""A stepping model of bench-dma.md's rules, cycle by cycle, to check its hand-worked cases."""
import struct
INF=1<<62
def d255(x): return x//255
def up(p): r,g,b=p>>11,(p>>5)&63,p&31; return (r<<3)|(r>>2),(g<<2)|(g>>4),(b<<3)|(b>>2)
def dn(r,g,b): return (r>>3)<<11|(g>>2)<<5|(b>>3)
class Fifo:
    def __init__(s): s.ctrl=0;s.per=0;s.q=[];s.ovr=s.idle=s.txovr=0;s.seq=0;s.src=INF;s.tx=[];s.idle_at=INF;s.other=None;s.ready=0
    def P(s): return max(1,s.per)
    def held(s,t): return sum(a>t for a,_ in s.tx)
    def arrive(s,v,t):
        if len(s.q)==8: s.ovr=1
        else: s.q.append(v)
        s.idle_at=t+2*s.P()
    def fire(s,t):
        for a,v in s.tx:
            if a==t and s.other.ctrl&0x18==0x8: s.other.arrive(v,t)
        if s.src==t: s.arrive(s.seq,t); s.seq+=1; s.src=t+s.P()
    def idles(s,t):
        if s.idle_at==t: s.idle=1; s.idle_at=INF
    def rd(s,r,t):
        if r==0: return s.ctrl
        if r==4: return s.per
        rdy=s.ctrl&16
        if r==8:
            if rdy: s.ready+=1; return s.ready-1
            return s.q.pop(0) if s.q else 0
        if r==12: return 0x101 if rdy else (len(s.q)>0)|s.ovr<<1|s.idle<<2|s.txovr<<3|len(s.q)<<8|s.held(t)<<12
        return 0
    def wr(s,r,v,t):
        if r==0:
            v&=31
            if v&16: s.q=[];s.tx=[];s.idle_at=INF;s.ovr=s.idle=s.txovr=0
            on=v&0x19==1; was=s.ctrl&0x19==1; s.ctrl=v
            if on and not was: s.seq=0; s.src=t+s.P()
            if not on: s.src=INF
        if r==4: s.per=v
        if r==12: s.ovr&=~(v>>1)&1; s.idle&=~(v>>2)&1; s.txovr&=~(v>>3)&1
        if r==16 and not s.ctrl&16:
            if s.held(t)>=8: s.txovr=1
            else: s.tx.append((max(t,s.tx[-1][0] if s.tx else 0)+s.P(),v))
class Ctr:
    def __init__(s): s.ctrl=0;s.rel=0;s.w=0;s.flag=0
    def wrap(s,t): return s.ctrl&1 and t>s.w and (t-s.w)%(s.rel+1)==0
    def rd(s,r,t):
        if r!=12: return 0
        f=s.flag; s.flag=0; return f
    def wr(s,r,v,t):
        if r==4: s.rel=v;s.w=t;s.flag=0
        if r==0:
            if v&1 and not s.ctrl&1: s.w=t;s.flag=0
            s.ctrl=v&3
class Port:
    def __init__(s): s.cfg=[0]*6;s.ix=0
    def rd(s,r,t): return s.cfg[(r-8)//4] if 8<=r<=0x1C else s.ix if r==0x44 else 0
    def wr(s,r,v,t):
        if 8<=r<=0x1C: s.cfg[(r-8)//4]=v
        if r==0x40: s.cfg[s.ix]=v; s.ix=(s.ix+1)%4
        if r==0x44: s.ix=v&3
class Ch:
    def __init__(s): s.r=dict.fromkeys(range(0,0x20,4),0); s.req=INF; s.left=0; s.at=INF; s.latch=0; s.wait=0; s.num=0
class Board:
    def __init__(b):
        b.ram=bytearray(0x10000);b.f=[Fifo(),Fifo()];b.f[0].other,b.f[1].other=b.f[1],b.f[0];b.c=[Ctr(),Ctr(),Ctr()];b.p=[Port(),Port()];b.d=[Ch() for _ in range(8)];b.t=0
        b.u=dict.fromkeys(range(0x100,0x12C,4),0);b.u[0x128]=0xFF;b.px=INF;b.k=0
    SL={1:('c',0),2:('f',0),3:('p',0),4:('p',1),12:('f',1),13:('c',1),14:('c',2)}
    def slot(b,off):
        s=b.SL.get(off>>12); return getattr(b,s[0])[s[1]] if s else None
    def mem(b,a,n,v=None,x=False):
        if a>=0x40400000:
            s=None if x else b.slot(a-0x40400000)
            if not s or a&3: return None
            if v is None: return s.rd(a&0xFFF,b.t)&((1<<8*n)-1)
            s.wr(a&0xFFF,v,b.t); return 0
        if a+n>len(b.ram): return None
        if v is None: return int.from_bytes(b.ram[a:a+n],'little')
        if 0xE000<=a<0xF000: return None  # refuses a write by its state: ok() doesn't know
        b.ram[a:a+n]=v.to_bytes(n,'little'); return 0
    def bad(b,c):
        r=c.r; return r[12]==0 or r[0]>>9&3==3 or (r[0]>>12&15)>7
    def ok(b,a,n):
        if W<=a<W+0x20000: return a&3==0 and b.slot(a-W) is not None
        return a&(n-1)==0 and a+n<=len(b.ram)
    def fail(b,c): c.r[0]&=~1; c.r[16]|=4; c.at=INF; c.latch=0; c.left=0; c.wait=0
    def begin(b,c):
        if b.bad(c): return b.fail(c)
        c.base=(c.r[4],c.r[8],c.r[12]); c.n=c.r[12]; c.moved=0; c.at=INF; c.left=0
        if c.r[0]>>12&15==0: c.at=b.t+4
    def load(b,c):
        a=c.r[20]
        if a==0 or a>=W or a&3 or a+20>len(b.ram): return b.fail(c)
        w=[b.mem(a+4*i,4) for i in range(5)]
        if not w[4]>>31: c.wait=1; return
        c.wait=0; c.desc=a; c.r[4],c.r[8],c.r[12],c.r[20]=w[:4]; b.begin(c)
    def level(b,c):
        q=c.r[0]>>12&15
        if q in(1,2): f=b.f[q-1]; return f.ctrl&4 and not f.ctrl&16 and len(f.q)>0
        if q in(3,4): f=b.f[q-3]; return f.ctrl&4 and not f.ctrl&16 and f.held(b.t)<8
        return False
    def beat(b,c):
        r=c.r; n=1<<(r[0]>>9&3)
        if not(b.ok(r[4],n) and b.ok(r[8],n)): return b.fail(c)
        v=b.mem(r[4],n); r[12]-=1  # the read: its effect, SRC, and COUNT stay, whatever the write does
        if r[0]&0x80: r[4]+=n
        if b.mem(r[8],n,v) is None: return b.fail(c)
        if r[0]&0x100: r[8]+=n
        c.moved+=1; c.left-=1
        if c.moved==r[24]: r[16]|=8
        if r[12]==c.n//2: r[16]|=2
        c.at=b.t+4 if r[0]>>12&15==0 or c.left>0 else INF
        if r[12]==0:
            c.at=INF; c.left=0
            if r[0]&0x40 and b.mem(c.desc+16,4,1|(c.num&0xFFFF)<<8) is None: return b.fail(c)  # refused by state: no DONE
            r[16]|=1
            if r[0]&0x40:
                c.num+=1
                if r[20]==0: r[0]&=~1; c.latch=0
                else: b.load(c)
            elif r[0]&0x20: r[4],r[8],r[12]=c.base; b.begin(c)
            else: r[0]&=~1; c.latch=0
    def pixel(b):
        u=b.u; m=u[0x100]>>4&3; pl,nl=u[0x108]>>16,u[0x108]&0xFFFF; y,x=divmod(b.k,pl); sz=[4,2]
        fmt=[u[0x100]>>i&1 for i in(8,9,10)]
        ad=lambda base,off,f: u[base]+(y*(pl+u[off])+x)*sz[f]&0xFFFFFFFF
        use=[(0x11C,0x120,fmt[2])]+([(0x10C,0x110,fmt[0])] if m in(1,2) else [])+([(0x114,0x118,fmt[1])] if m>1 else [])
        if any(not(ad(*q)&(sz[q[2]]-1)==0 and ad(*q)+sz[q[2]]<=len(b.ram)) for q in use): return b.err2()
        def argb(p,f): return p if not f else 0xFF<<24|up(p)[0]<<16|up(p)[1]<<8|up(p)[2]
        if m==0: v=u[0x124]&(0xFFFF if fmt[2] else 0xFFFFFFFF)
        else:
            p=b.mem(ad(0x10C,0x110,fmt[0]),sz[fmt[0]],x=True) if m<3 else 0xFF000000|u[0x124]&0xFFFFFF
            if m==3: fmt[0]=0
            if p is None: return b.err2()
            if m==1 and fmt[0]==fmt[2]: v=p
            else:
                q=argb(p,fmt[0]); al=q>>24; ch=(q>>16&255,q>>8&255,q&255)
                if m>=2:
                    g=b.mem(ad(0x114,0x118,fmt[1]),sz[fmt[1]],x=True)
                    if g is None: return b.err2()
                    a=d255(al*u[0x128]); w=argb(g,fmt[1]); w=(w>>16&255,w>>8&255,w&255); ch=tuple(d255(i*a+j*(255-a)) for i,j in zip(ch,w)); al=255
                v=dn(*ch) if fmt[2] else al<<24|ch[0]<<16|ch[1]<<8|ch[2]
        if b.mem(ad(0x11C,0x120,fmt[2]),sz[fmt[2]],v,x=True) is None: return b.err2()
        b.k+=1
        if b.k==pl*nl: u[0x104]|=1; u[0x100]&=~1; b.px=INF
        else: b.px=b.t+[2,4,6,4][m]
    def err2(b): b.u[0x104]|=2; b.u[0x100]&=~1; b.px=INF
    def advance(b,t):
        while b.t<t:
            b.requests()  # those of b.t, after every access at b.t: only now is the last one known
            b.t+=1
            for f in b.f: f.fire(b.t)
            for f in b.f: f.idles(b.t)
            for i,k in enumerate(b.c):
                if k.wrap(b.t):
                    k.flag=1
                    for c in b.d:
                        if c.r[0]&1 and c.r[0]>>12&15==5+i:
                            if c.latch: c.r[16]|=16
                            c.latch=1
            for c in b.d:
                if c.at==b.t: b.beat(c)
            if b.px==b.t: b.pixel()
    def requests(b):
        """Judges the requests of cycle b.t. The model calls it when it leaves the cycle."""
        for c in b.d:
            if c.r[0]&1 and not c.wait and c.at==INF and c.r[0]>>12&15:
                if c.latch or b.level(c): c.latch=0; c.left=min((c.r[0]>>16&15)+1,c.r[12]); c.at=b.t+4
    def rd(b,off):
        if off>>12==0xB:
            o=off&0xFFF
            if o<0x100:
                c=b.d[o>>5]; r=o&31; return c.r[r]
            return b.u.get(o,0)
        return b.slot(off).rd(off&0xFFF,b.t)
    def wr(b,off,v):
        if off>>12!=0xB: return b.slot(off).wr(off&0xFFF,v,b.t)
        o=off&0xFFF
        if o>=0x100:
            if o==0x104: b.u[o]&=~v
            elif not b.u[0x100]&1:
                b.u[o]=v
                if o==0x100 and v&1:
                    b.k=0; m=v>>4&3
                    in565=(m in(1,2) and v>>8&1)or(m>1 and v>>9&1)
                    if not b.u[0x108]>>16 or not b.u[0x108]&0xFFFF or(in565 and not v>>10&1): b.err2()
                    else: b.px=b.t+[2,4,6,4][m]
            return
        c=b.d[o>>5]; r=o&31
        if r==16: c.r[16]&=~v
        elif r==0:
            if c.r[0]&1:
                if not v&1: c.r[0]&=~1; c.at=INF; c.wait=0; c.latch=0; c.left=0
                c.r[0]=c.r[0]&~0x1E|v&0x1E
                if v&1 and c.wait: b.load(c)
            else:
                c.r[0]=v&0xFF7FF
                if v&1: c.num=0; c.latch=0; c.wait=0; b.load(c) if v&0x40 else b.begin(c)
        elif not c.r[0]&1: c.r[r]=v
    def lines(b):
        w=0
        for i,c in enumerate(b.d):
            s,e=c.r[16],c.r[0]
            if (s&1 and e&2)or(s&2 and e&4)or(s&4 and e&8)or(s&8 and e&16): w|=1<<i
        u=b.u
        if (u[0x104]&1 and u[0x100]&2)or(u[0x104]&2 and u[0x100]&4): w|=1<<8
        if b.f[1].idle and b.f[1].ctrl&2: w|=1<<9
        return w
DM=0xB000; F0,F1=0x2000,0xC000; C0=0x1000; PO=0x3000
W=0x40400000
def run(name,ops,ram=None):
    b=Board()
    for a,v in (ram or {}).items(): b.mem(a,4,v)
    out=[]
    for op in ops:
        t,k,*x=op; b.advance(t)
        if k=='W': b.wr(*x)
        elif k=='R': out.append((t,hex(b.rd(x[0]))))
        elif k=='L': out.append((t,'lines',hex(b.lines())))
        elif k=='M': out.append((t,'M%x'%x[0],hex(b.mem(x[0],x[1] if len(x)>1 else 4))))
        elif k=='S': b.mem(x[0],4,x[1])
    print(name,out)
C,S,D,N,ST,NX,MK=0,4,8,12,16,20,24
def start(ctrl,src,dst,n,ch=0,t=0): q=DM+32*ch; return [(t,'W',q+S,src),(t,'W',q+D,dst),(t,'W',q+N,n),(t,'W',q+C,ctrl)]
R4={0:1,4:2,8:3,12:4}
run('block',start(0x583,0,0x100,4)+[(7,'R',DM+ST),(8,'R',DM+ST),(15,'R',DM+N),(15,'M',0x10C),(15,'L'),(16,'R',DM+N),(16,'R',DM+ST),(16,'M',0x10C),(16,'L'),(16,'R',DM+C),(16,'W',DM+ST,1),(16,'L'),(16,'R',DM+ST)],R4)
run('odd half',start(0x581,0,0x100,5)+[(11,'R',DM+ST),(12,'R',DM+ST)])
run('bytes',start(0x181,1,0x102,2)+[(8,'M',0x100)],{0:0x44332211})
run('stop',start(0x583,0,0x100,4)+[(9,'W',DM+C,0x582),(20,'R',DM+N),(20,'R',DM+S),(20,'R',DM+D),(20,'W',DM+C,0x583),(23,'M',0x108),(24,'M',0x108),(28,'R',DM+ST)],R4)
run('mark',[(0,'W',DM+MK,1)]+start(0x591,0,0x100,3)+[(3,'R',DM+ST),(4,'R',DM+ST),(4,'L')],R4)
run('err',start(0x589,0,0x20000000,2)+[(4,'R',DM+ST),(4,'R',DM+N),(4,'R',DM+C),(4,'L')],R4)
run('err start',start(0x583,0,0x100,0)+[(0,'R',DM+ST),(0,'R',DM+C)])
run('two at one',start(0x401,0,0x100,1,0)+start(0x401,4,0x100,1,1)+[(4,'M',0x100)],R4)
run('circ',[(0,'W',F0+4,100),(0,'W',F0,5)]+start(0x1527,W+F0+8,0x100,4)+[(103,'R',DM+N),(104,'R',DM+N),(204,'L'),(404,'R',DM+N),(404,'R',DM+ST),(404,'M',0x10C),(504,'M',0x100)])
run('burst',[(0,'W',C0+4,99),(0,'W',C0,1)]+start(0x35483,0x0,W+PO+0x40,8)+[(115,'R',PO+0x14),(116,'R',PO+0x14),(116,'R',DM+N),(203,'R',PO+8),(204,'R',PO+8),(216,'L')],{i*4:i+1 for i in range(8)})
run('lost',[(0,'W',C0+4,19),(0,'W',C0,1)]+start(0xF5581,0,0x100,64)+[(59,'R',DM+ST),(60,'R',DM+ST),(84,'R',DM+N),(88,'R',DM+N)])
run('list',[(0,'W',DM+NX,0x200),(0,'W',DM+C,0x5C3),(7,'M',0x210),(8,'M',0x210),(8,'R',DM+ST),(8,'L'),(100,'W',DM+ST,3),(100,'S',0x230,0x80000000),(100,'W',DM+C,0x5C3),(100,'R',DM+ST),(108,'M',0x230),(108,'M',0x10C),(108,'R',DM+ST)],{**R4,0x200:0,0x204:0x100,0x208:2,0x20C:0x220,0x210:0x80000000,0x220:8,0x224:0x108,0x228:2,0x22C:0x200,0x230:0})
run('list end',[(0,'W',DM+NX,0x200),(0,'W',DM+C,0x5C3),(4,'M',0x210),(4,'R',DM+C),(4,'R',DM+ST)],{**R4,0x204:0x100,0x208:1,0x20C:0,0x210:0x80000000})
run('tx chan',[(0,'W',F0+4,100),(0,'W',F0,4),(0,'W',F1+4,100),(0,'W',F1,8)]+start(0x3083,0,W+F0+16,12)+[(32,'R',DM+N),(32,'R',F0+12),(107,'R',DM+N),(108,'R',DM+N),(104,'R',F1+12) if 0 else (108,'R',F1+12),(408,'R',DM+ST)],{0:0x03020100})
run('source',[(0,'W',F0+4,100),(0,'W',F0,1),(99,'R',F0+12),(100,'R',F0+12),(200,'R',F0+12),(200,'R',F0+8),(200,'R',F0+8),(200,'R',F0+8),(200,'R',F0+12)])
run('fifo ovr',[(0,'W',F0+4,10),(0,'W',F0,1),(80,'R',F0+12),(89,'R',F0+12),(90,'R',F0+12),(90,'W',F0+12,2),(90,'R',F0+12)])
run('wire idle',[(0,'W',F0+4,100),(0,'W',F1+4,100),(0,'W',F1,0xA),(0,'W',F0+16,7),(99,'R',F1+12),(100,'R',F1+12),(299,'R',F1+12),(300,'R',F1+12),(300,'L'),(300,'W',F1+12,4),(300,'L'),(900,'R',F1+12)])
run('idle moved',[(0,'W',F0+4,100),(0,'W',F1+4,100),(0,'W',F1,0xA),(0,'W',F0+16,7),(200,'W',F0+16,8),(300,'R',F1+12),(499,'R',F1+12),(500,'R',F1+12)])
run('tx full',[(0,'W',F0+4,100)]+[(0,'W',F0+16,i) for i in range(9)]+[(0,'R',F0+12),(100,'R',F0+12),(800,'R',F0+12)])
run('ready',[(0,'W',F0,0x10),(0,'W',F0+16,7),(0,'R',F0+12),(0,'R',F0+8),(0,'R',F0+8),(0,'W',F0,0),(0,'R',F0+12)])
run('port ix',[(0,'W',PO+0x40,1),(0,'W',PO+0x40,2),(0,'R',PO+0x44),(0,'W',PO+0x44,0),(0,'W',PO+0x40,3),(0,'R',PO+8),(0,'R',PO+12),(0,'R',PO+0x40)])
U=DM+0
run('fill',[(0,'W',U+0x11C,0x100),(0,'W',U+0x120,1),(0,'W',U+0x108,0x20002),(0,'W',U+0x124,0xF800),(0,'W',U+0x100,0x403),(7,'R',U+0x100),(7,'M',0x108,2),(8,'R',U+0x100),(8,'R',U+0x104),(8,'L')]+[(8,'M',a,2) for a in(0x100,0x102,0x104,0x106,0x108)])
run('copy',[(0,'W',U+0x10C,0),(0,'W',U+0x11C,0x100),(0,'W',U+0x108,0x10001),(0,'W',U+0x100,0x411),(3,'R',U+0x100),(4,'M',0x100)],{0:0xFF123456})
run('copy back',[(0,'W',U+0x10C,0),(0,'W',U+0x11C,0x100),(0,'W',U+0x108,0x10001),(0,'W',U+0x100,0x111),(4,'M',0x100)],{0:0xABCD})
for al,fg,bg in((0xFF,0x80FF0000,0x1F),(0x80,0x80FF8040,0x7E0),(0xFF,0x00123456,0xABCD)):
    run('blend',[(0,'W',U+0x10C,0),(0,'W',U+0x114,0x100),(0,'W',U+0x11C,0x100),(0,'W',U+0x128,al),(0,'W',U+0x108,0x10001),(0,'W',U+0x100,0x621),(5,'M',0x100),(6,'M',0x100)],{0:fg,0x100:bg})
run('2d err',[(0,'W',U+0x11C,0xFFFE),(0,'W',U+0x108,0x20001),(0,'W',U+0x100,0x405),(2,'R',U+0x104),(4,'R',U+0x104),(4,'L')])

print('--- new')
for al,fg,bg in((0xFF,0x80FF0000,0xFFFF),(0x81,0x81FF8040,0x7E0)):
    run('blend',[(0,'W',U+0x10C,0),(0,'W',U+0x114,0x100),(0,'W',U+0x11C,0x100),(0,'W',U+0x128,al),(0,'W',U+0x108,0x10001),(0,'W',U+0x100,0x621),(6,'M',0x100)],{0:fg,0x100:bg})
run('const',[(0,'W',U+0x114,0x100),(0,'W',U+0x11C,0x100),(0,'W',U+0x118,1),(0,'W',U+0x120,1),(0,'W',U+0x124,0x00FF8040),(0,'W',U+0x128,0x80),(0,'W',U+0x108,0x10002),(0,'W',U+0x100,0x633),(3,'M',0x100,2),(4,'M',0x100,2),(7,'M',0x104,2),(8,'M',0x104,2),(8,'M',0x102,2),(8,'R',U+0x100),(8,'R',U+0x104),(8,'L')],{0x100:0x123407E0,0x104:0xFFFF})
run('in place new',[(0,'W',U+0x10C,0),(0,'W',U+0x114,0x100),(0,'W',U+0x11C,0x100),(0,'W',U+0x108,0x10001),(0,'W',U+0x100,0x621),(5,'M',0x100,2),(6,'M',0x100,2)],{0:0x80336699,0x100:0xC25C})
run('refused write from the FIFO',[(0,'W',F0+4,100),(0,'W',F0,5)]+start(0x1509,W+F0+8,0xE000,2)+[(103,'R',F0+12),(104,'R',F0+12),(104,'R',DM+ST),(104,'R',DM+N),(104,'R',DM+D),(104,'R',DM+C),(104,'L'),(204,'R',F0+12)])
run('refused write from RAM',start(0x589,0,0xE000,2)+[(4,'R',DM+ST),(4,'R',DM+N),(4,'R',DM+S),(4,'R',DM+D),(8,'R',DM+N)],R4)
