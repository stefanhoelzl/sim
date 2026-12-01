import json,collections,sys
def vecs(f):
    t=open("tests/vectors/thumb/"+f).read()
    try: d=json.loads(t); return d["tests"]
    except json.JSONDecodeError:
        out=[]
        for l in t.splitlines():
            l=l.strip().rstrip(",")
            if l.startswith("{\"name") or '"insn"' in l[:80]:
                try: out.append(json.loads(l))
                except Exception: pass
        return out
E={0:"0",1:"1",0x7fffffff:"max",0x80000000:"min",0xffffffff:"-1"}
def passed(x):
    it=((x>>25)&3)|(((x>>10)&0x3f)<<2)
    if it==0: return True
    c=it>>4; n,z,cf,v=(x>>31)&1,(x>>30)&1,(x>>29)&1,(x>>28)&1
    b=[z,cf,n,v,cf and not z,n==v,n==v and not z,1][c>>1]
    return True if c>>1==7 else bool(b)!=bool(c&1)
for f,(nsh,msh) in {"sdiv.json":(16,0),"udiv.json":(16,0),"mul.json":None,"add-register.json":None,"sub-register.json":None,"adc-register.json":None}.items() if False else {"sdiv.json":(16,0),"udiv.json":(16,0),"smull.json":(16,0),"umull.json":(16,0),"smmul-smmulr.json":(16,0),"qadd.json":(16,0),"qsub.json":(16,0)}.items():
    try: V=vecs(f)
    except FileNotFoundError: print(f,"-"); continue
    seen=collections.Counter(); ex=0
    for v in V:
        ins=v["insn"]; w=int(ins.replace(" ",""),16); st=v["initial"]; r=st["regs"]
        if not passed(st["xpsr"]): continue
        ex+=1; a,b=r[(w>>16)&15],r[w&15]
        if a in E and b in E: seen[E[a],E[b]]+=1
    miss=[(x,y) for x in E.values() for y in E.values() if (x,y) not in seen]
    print(f,"vectors",len(V),"executed",ex,"edge pairs of 25 covered",25-len(miss),"min/-1:",seen.get(("min","-1"),0))
