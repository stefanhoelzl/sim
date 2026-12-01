import json,sys
S=sys.argv[1]; m=json.load(open(S+'/mix.json')); d=json.load(open(S+'/base.json'))
def best(v): return min(v,key=lambda x:x['cycles'])
rows=[]
for b in d:
    s,q=best(d[b]['base']),best(d[b]['qemu']); x=m[b]; n=x['insn']; g=s['guest']*n/x['cyc']
    rows.append((q['cycles']/s['cycles'],b,s['cycles']/g,q['cycles']/g,s['instr']/g,q['instr']/g,s['instr']/s['cycles'],q['instr']/q['cycles'],1000*s['brmiss']/g,1000*q['brmiss']/g,1000*s['stli']/g,n/x['blocks'],100*x.get('words',0)/n,100*(x.get('indirect',0)+x.get('indirect2',0))/n,100*(x.get('branch',0))/n,100*x.get('adc',0)/n,100*x.get('mull',0)/n,100*x.get('hi',0)/n))
print('ratio bench            c/i sim c/i q   i/i s  i/i q   ipc s ipc q  bm s bm q  stli | i/blk mem% ind% br% adc% mull% hi%')
for r in sorted(rows): print(f'{r[0]:5.2f} {r[1]:15}',*(f'{v:6.2f}' for v in r[2:8]),' ',*(f'{v:5.1f}' for v in r[8:11]),'|',*(f'{v:5.1f}' for v in r[11:]))
