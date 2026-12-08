import sys,re;sys.path.insert(0,'.')
from agg import load
for b in ['coremark','embench-statemate','embench-aha-mont64']:
    s,l,ci,cn=load(f'am/{b}.d.cg');y=re.search(r'step \((\d+), (\d+), (\d+)',open(f'am/{b}.d.txt').read());n=int(y.group(1));T=sum(s.values())
    print(b,'per compile',T//n,'instructions/version',int(y.group(3))/n)
    for f,v in s.most_common(16):print('      %6d %4.1f%% %s'%(v//n,100*v/T,f[:100]))
    for (a,c),v in sorted(ci.items(),key=lambda x:-x[1])[:14]:print('   incl %6d  %s -> %s'%(v//n,a[:50],c[:80]))
