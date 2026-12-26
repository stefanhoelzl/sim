import contextlib,io
with contextlib.redirect_stdout(io.StringIO()): exec(open(__import__("pathlib").Path(__file__).with_name("sim.py")).read())
D1=DM+32
run('full FIFO, arrival at the beat',[(0,'W',F0+4,10),(0,'W',F0,5)]+[(86,'W',DM+S,W+F0+8),(86,'W',DM+D,0x100),(86,'W',DM+N,2),(86,'W',DM+C,0x1501),(89,'R',F0+12),(90,'R',F0+12),(90,'M',0x100),(94,'M',0x104),(100,'R',F0+12)],{0x100:99})
# paced list that waits, level already high at the reload
desc={0x200:W+F0+8,0x204:0x100,0x208:2,0x20C:0x220,0x210:0x80000000,0x220:W+F0+8,0x224:0x108,0x228:2,0x22C:0x200,0x230:0}
run('paced list',[(0,'W',F0+4,10),(0,'W',F0,5),(0,'W',DM+NX,0x200),(0,'W',DM+C,0x1541),(14,'M',0x210),(24,'M',0x210),(60,'R',DM+N),(60,'R',DM+NX),(60,'R',DM+C),(60,'R',F0+12),(60,'S',0x230,0x80000000),(60,'W',DM+C,0x1541),(63,'R',DM+N),(64,'R',DM+N),(68,'M',0x230),(68,'M',0x10C)],{**desc,0x100:99})
run('two channels, one item',[(0,'W',F0+4,100),(0,'W',F0,5)]+start(0x1501,W+F0+8,0x100,2)+start(0x1501,W+F0+8,0x200,2,1)+[(104,'R',DM+N),(104,'R',D1+N),(104,'M',0x100),(104,'M',0x200),(204,'M',0x104),(204,'M',0x204)],{0x100:99,0x200:99})
run('held over wait',[(0,'W',C0+4,29),(0,'W',C0,1),(0,'W',DM+NX,0x200),(0,'W',DM+C,0x55C1),(34,'M',0x210),(59,'R',DM+ST),(89,'R',DM+ST),(90,'R',DM+ST),(100,'S',0x230,0x80000000),(100,'W',DM+C,0x55C1),(104,'M',0x108)],{**R4,0x200:0,0x204:0x100,0x208:1,0x20C:0x220,0x210:0x80000000,0x220:8,0x224:0x108,0x228:1,0x22C:0x200,0x230:0})
run('byte advance in window',start(0x189|0x100&0,0,W+PO+8,2)+[(4,'R',PO+8)],{0:0x2211})
run('byte advance in window DINC',start(0x189,0,W+PO+8,2)+[(4,'R',PO+8),(4,'R',DM+ST),(8,'R',DM+ST),(8,'R',DM+N),(8,'L')],{0:0x2211})
run('misaligned start',start(0x589,2,0x100,1)+[(3,'R',DM+ST),(4,'R',DM+ST),(4,'R',DM+N)])
run('list NEXT 0',[(0,'W',DM+C,0x5C1),(0,'R',DM+ST),(0,'R',DM+C)])
run('stopped list restart',[(0,'W',DM+NX,0x200),(0,'W',DM+C,0x5C1),(5,'W',DM+C,0x5C0),(5,'R',DM+N),(5,'R',DM+NX),(6,'W',DM+C,0x5C1),(10,'R',DM+S),(10,'M',0x210)],{**R4,0x200:0,0x204:0x100,0x208:2,0x20C:0x220,0x210:0x80000000,0x220:8,0x224:0x108,0x228:2,0x22C:0x200,0x230:0x80000000})
run('2d misaligned',[(0,'W',0xB000+0x11C,0x101),(0,'W',0xB108,0x10001),(0,'W',0xB100,0x401),(1,'R',0xB104),(2,'R',0xB104)])
run('565 to 8888',[(0,'W',0xB11C,0x100),(0,'W',0xB108,0x10001),(0,'W',0xB100,0x111),(0,'R',0xB104),(0,'R',0xB100)])
run('READY resets',[(0,'W',F0+4,100),(0,'W',F0+16,7),(0,'W',F1+4,100),(0,'W',F1,0xA),(100,'R',F1+12),(150,'W',F1,0x1A),(150,'W',F1,0xA),(150,'R',F1+12),(400,'R',F1+12)])
run('source kept by a rewrite',[(0,'W',F0+4,100),(0,'W',F0,1),(50,'W',F0,5),(100,'R',F0+12),(150,'W',F0,0),(250,'R',F0+12),(250,'W',F0,1),(250,'R',F0+8),(349,'R',F0+12),(350,'R',F0+12),(350,'R',F0+8)])
run('PERIOD keeps queued',[(0,'W',F0+4,100),(0,'W',F1+4,1000),(0,'W',F1,8),(0,'W',F0+16,1),(0,'W',F0+16,2),(0,'W',F0+4,10),(0,'W',F0+16,3),(199,'R',F1+12),(200,'R',F1+12),(209,'R',F1+12),(210,'R',F1+12)])
# the core and a channel at the instant at which a request rises: the core's access first, then the request is judged
run('the core takes the item',[(0,'W',F0+4,100),(0,'W',F0,5)]+start(0x1501,W+F0+8,0x100,2)+[(100,'R',F0+12),(100,'R',F0+8),(100,'R',F0+12),(104,'R',DM+N),(203,'R',DM+N),(204,'R',DM+N),(204,'M',0x100)],{0x100:99})
run('the core takes the place',[(0,'W',F0+4,100),(0,'W',F0,4),(0,'W',F1+4,1000),(0,'W',F1,8)]+start(0x3083,0,W+F0+16,12)+[(104,'R',F0+12),(104,'W',F0+16,0x55),(104,'R',F0+12),(108,'R',DM+N),(207,'R',DM+N),(208,'R',DM+N),(208,'R',F0+12)])
run('the core at a wrap',[(0,'W',C0+4,19),(0,'W',C0,1)]+start(0x5581,0,0x100,2)+start(0x5581,0,0x200,2,1)+[(20,'R',C0+12),(20,'R',C0+12),(20,'W',C0,0),(20,'W',D1+C,0x5580),(23,'R',DM+N),(24,'R',DM+N),(24,'R',D1+N)],R4)
run('DMAEN off at the arrival',[(0,'W',F0+4,100),(0,'W',F0,5)]+start(0x1501,W+F0+8,0x100,2)+[(100,'W',F0,1),(104,'R',DM+N),(150,'W',F0,5),(153,'R',DM+N),(154,'R',DM+N)])
# a status word that its target refuses by its state, at the block's end; the RAM's words are stored past the refusal
def put(ram):
    b=Board()
    for a,v in ram.items(): b.ram[a:a+4]=v.to_bytes(4,'little')
    return b
def run_on(name,b,ops):
    out=[]
    for t,k,*x in ops:
        b.advance(t)
        if k=='W': b.wr(*x)
        else: out.append((t,k,hex(b.rd(x[0]) if k=='R' else b.lines() if k=='L' else b.mem(x[0],4))))
    print(name,out)
run_on('refused status',put({**R4,0xE000:0,0xE004:0x100,0xE008:2,0xE00C:0x220,0xE010:0x80000000,0x220:8,0x224:0x108,0x228:2,0x22C:0,0x230:0x80000000}),[(0,'W',DM+NX,0xE000),(0,'W',DM+C,0x5CB),(7,'R',DM+ST),(8,'R',DM+ST),(8,'R',DM+C),(8,'L'),(8,'R',DM+N),(8,'R',DM+NX),(8,'M',0x104),(8,'M',0xE010),(20,'M',0x108)])
# the 2D step modulo 2^32
run('lines backwards',[(0,'W',U+0x11C,0x104),(0,'W',U+0x120,0xFFFFFFFE),(0,'W',U+0x108,0x10002),(0,'W',U+0x124,7),(0,'W',U+0x100,1),(2,'M',0x104),(3,'M',0x100),(4,'M',0x100),(4,'R',U+0x104)])
