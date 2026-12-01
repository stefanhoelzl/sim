"""guest mix of the gate build's window: per benchmark, guest instructions and classes from the block map and ELF."""
import sys, re, json, pathlib, collections, subprocess
sys.dont_write_bytecode=True
R=pathlib.Path('ROOT')
sys.path.insert(0,str(R/'specs/planned/vectors-and-speed/overhead'))
import overhead as o
prof=R/'target/profile'; elfs=next(pathlib.Path.home().glob('.cache/sim-dev/bench/e33c2fad7*'))
res={}
for elf in sorted(elfs.glob('*.elf')):
    b=elf.stem
    p=o.Profile(prof/f'{b}.window.cg'); m=o.BlockMap(prof/f'{b}.window.map')
    dis={}
    for l in o.run([o.ARM_OBJDUMP,'-d',elf]).splitlines():
        t=l.split('\t')
        if len(t)>=3 and re.match(r'\s*[0-9a-f]+:$',t[0]):
            dis[int(t[0].strip()[:-1],16)]=(len(t[1].replace(' ',''))//2,t[2].strip(),t[3] if len(t)>3 else '')
    c=collections.Counter(); blocks=0
    for s,e,pc,code in m.blocks:
        n=p.addr.get(s,0)
        if not n: continue
        blocks+=n
        a=pc
        for k in range(48):
            if a not in dis: break
            ln,mn,ops=dis[a]; mn=mn.split('.')[0]; ops=ops.split(';')[0].strip()
            c['insn']+=n
            kind='alu'
            if re.match(r'(ldr|str)',mn): kind='mem'; c['words']+=n*(2 if mn in('ldrd','strd') else 1)
            elif re.match(r'(ldm|stm|push|pop)',mn): 
                kind='multi'; regs=re.search(r'\{(.*)\}',ops)[1]; k2=0
                for r in regs.split(','):
                    r=r.strip()
                    if '-' in r:
                        f=lambda x:{'sl':10,'fp':11,'ip':12}.get(x) if x in('sl','fp','ip') else int(x[1:])
                        x,y=r.split('-'); k2+=f(y)-f(x)+1
                    else: k2+=1
                c['words']+=n*k2
            elif re.match(r'(umull|smull|umlal|smlal|umaal)',mn): kind='mull'
            elif re.match(r'(mul|mla|mls)',mn): kind='mul'
            elif mn in('bx',) : kind='indirect'
            elif re.match(r'(adc|sbc|rrx)',mn): kind='adc'
            elif re.match(r'(b|bl|cbz|cbnz)([a-z]{2})?$',mn) and mn not in('bic','bfi','bfc','bkpt','blx'): kind='branch'
            elif re.match('blx|tbb|tbh',mn): kind='indirect'
            if 'pc' in ops and kind in('mem','multi') and re.search(r'\{.*pc\}|^pc',ops): c['indirect2']+=n
            if re.search(r'\b(r8|r9|sl|fp|ip|r10|r11|r12)\b',ops): c['hi']+=n
            if re.match('it',mn): kind='it'
            c[kind]+=n
            a+=ln
            if kind in('branch','indirect') or (kind in('mem','multi') and re.search(r'\{.*pc\}|^pc',ops)): break
    c['blocks']=blocks; c['cyc']=m.window_cycles
    tot=sum(p.addr.get(a,0) for a in p.addr if m.blocks[0][0]<=a<m.blocks[-1][1]); c['gen']=tot
    res[b]=dict(c)
json.dump(res,open(sys.argv[1],'w'))
