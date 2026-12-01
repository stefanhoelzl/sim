import json,glob,zlib,lzma
raw=n=delta=used=mem=outc=0; alld=[];allr=[];allu=[]
for f in sorted(glob.glob("tests/vectors/thumb/*.json")):
    t=open(f).read()
    try: d=json.loads(t)
    except Exception: continue
    if d.get("format")!=3: continue
    raw+=len(t); allr.append(t); lines=[]; lu=[]
    for v in d["tests"]:
        n+=1; i=v["initial"]; o=v["outcome"]; 
        key=["regs","xpsr","msp","psp","primask","faultmask","basepri","control"]
        ini=" ".join("%x"%r for r in i["regs"])+"|"+" ".join("%x"%i.get(k,0) for k in key[1:])
        m="".join("%x:%s "%(b["addr"],b["data"] if isinstance(b["data"],str) else bytes(b["data"]).hex()) for b in i.get("mem",[])) 
        ex=json.dumps(i.get("exclusive")) if i.get("exclusive") else ""
        if "final" in o:
            q=o["final"]; ch=[]
            for r in range(15):
                if q["regs"][r]!=i["regs"][r]: ch.append("r%d=%x"%(r,q["regs"][r]))
            if q["regs"][15]!=i["regs"][15]+len(v["insn"].replace(" ",""))//2: ch.append("pc=%x"%q["regs"][15])
            for k in key[1:]:
                if q.get(k)!=i.get(k): ch.append("%s=%x"%(k,q.get(k,0)))
            if q.get("writes"): ch.append("w="+"".join("%x:%s "%(b["addr"],b["data"] if isinstance(b["data"],str) else bytes(b["data"]).hex()) for b in q["writes"]))
            out=" ".join(ch)
        else: out=json.dumps(o)
        extra=json.dumps({k:v[k] for k in v if k not in("name","encoding","insn","initial","outcome")}) if len(v)>5 else ""
        lines.append("|".join([v["encoding"],v["insn"].replace(" ",""),ini,m,ex,out,extra]))
        lu.append("|".join([v["insn"].replace(" ",""),out,extra]))
    alld.append("\n".join(lines)); allu.append("\n".join(lu))
for name,x in (("JSON today",allr),("text, hex, only changes",alld),("outcome only (inputs recomputed)",allu)):
    b="\n".join(x).encode(); print(name,"%.2f MB"%(len(b)/1e6),"%d B/vector"%(len(b)/n),"| zlib %.2f MB"%(len(zlib.compress(b,9))/1e6),"| xz %.2f MB"%(len(lzma.compress(b))/1e6))
print(n,"vectors; size-pack of the repo:")
