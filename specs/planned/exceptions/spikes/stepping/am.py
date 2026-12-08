import re
def tot(p):return int(re.search(r'^(?:summary|totals): (\d+)',open(p).read(),re.M).group(1))
for b in 'coremark embench-aha-mont64 embench-statemate embench-wikisort embench-picojpeg embench-nsichneu'.split():
    t=open(f'am/{b}.c.txt').read();n=int(re.search(r'step \((\d+)',t).group(1))
    print(b,'compiles',n,'per compile',tot(f'am/{b}.c.cg')//max(n,1))
    for k in(5,50,500,1000):
        x=open(f'am/{b}.{k}.m2.txt').read();c=re.search(r'step \((\d+)',x).group(1)
        a,d=tot(f'am/{b}.{k}.m0.cg'),tot(f'am/{b}.{k}.m2.cg')
        print('  stops',2*k,'stepping blocks',c,'B minus patching per stop',(d-a)//(2*k))
