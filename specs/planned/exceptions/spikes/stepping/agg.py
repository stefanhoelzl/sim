import re,sys,collections
def load(p):
    names={};files={}
    def nm(d,s):
        m=re.match(r'\((\d+)\)(?: (.*))?$',s)
        if m.group(2) is not None:d[m.group(1)]=m.group(2)
        return d[m.group(1)]
    selfc=collections.Counter();line=collections.Counter();callinc=collections.Counter();calln=collections.Counter()
    fn=None;f=None;cfn=None;incall=False;last=[0,0]
    for l in open(p,errors='replace'):
        l=l.rstrip('\n')
        if l.startswith('fn='):fn=nm(names,l[3:]);
        elif l.startswith('fl=')or l.startswith('fi=')or l.startswith('fe='):f=nm(files,l[3:])
        elif l.startswith('cfn='):cfn=nm(names,l[4:])
        elif l.startswith(('cfi=','cfl=')):nm(files,l[4:])
        elif l.startswith('ob=') or l.startswith('cob='):pass
        elif l.startswith('calls='):incall=True;cnt=int(l[6:].split()[0])
        elif l and (l[0] in '+-*0123456789'):
            t=l.split()
            pos=[]
            for i in range(2):
                x=t[i]
                if x=='*':v=last[i]
                elif x[0]in'+-':v=last[i]+int(x,0) if not x[1:].startswith('0x') else last[i]+(1 if x[0]=='+' else -1)*int(x[1:],16)
                else:v=int(x,0)
                pos.append(v)
            last=pos
            c=int(t[2]) if len(t)>2 else 0
            if incall:
                callinc[fn,cfn]+=c;calln[fn,cfn]+=cnt;incall=False
            else:
                selfc[fn]+=c;line[fn,f,pos[1]]+=c
    return selfc,line,callinc,calln
if __name__=='__main__':
    p=sys.argv[1];k=int(re.search(r'stops (\d+)',open(p.replace('.cg','.txt')).read()).group(1))
    s,line,ci,cn=load(p)
    def grp(f):
        if f.startswith('0x'):return 'generated'
        # On b5103efb3 the access is the engine's helpers and what they call of the bus and the models; the runner's
        # window and the translator's fetch are no access.
        if re.search(r'sim_engine::native::(read|write|read_unaligned|write_cold|wiped|read_changed|split_read|split_write|instant|edge|faulted|entered|patch_exit)\b',f) or re.search(r'sim::memory::(read|write)\b|sim_model_bench::memory|Bus<.*>::(read|write)|memory::Described',f): return 'access'
        return f
    memh=sum(v for (a,b),v in ci.items() if 'memcpy' in b and grp(a)=='access'); mem=sum(v for f,v in s.items() if 'memcpy' in f)
    g=collections.Counter()
    for f,v in s.items():g[grp(f) if 'memcpy' not in f else 'memcpy']+=v
    g['memcpy']=mem-memh;g['access']+=memh
    rest=sum(v for f,v in g.items() if f not in('generated','access'))
    print(p,'stops',k,'generated/stop',g['generated']//k,'access/stop',g['access']//k,'REST/stop',round(rest/k))
    for f,v in g.most_common(16):
        if f not in('generated','access'):print('   %7.1f'%(v/k),f[:120])
    if len(sys.argv)>2:
        for (fn,fl,ln),v in sorted(line.items(),key=lambda x:-x[1]):
            if grp(fn) not in('generated','access') and 'memcpy' not in fn and v/k>6:print('      %6.1f %s:%d  in %s'%(v/k,fl[-45:],ln,fn[:60]))
        for (a,b),v in cn.items():
            if grp(a) not in('access',) and v/k>.2 and not b.startswith('0x'):print('  calls/stop %.2f  %s -> %s'%(v/k,a[:50],b[:70]))
        for (a,b),v in ci.items():
            if 'memcpy' in b:print('  memcpy incl/stop %.1f from %s n=%.2f'%(v/k,a[:80],cn[a,b]/k))
