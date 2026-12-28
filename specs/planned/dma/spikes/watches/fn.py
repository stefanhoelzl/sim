"""fn.py CG NAME...: for each function whose name holds NAME: calls into it and its inclusive cost, from a callgrind file."""
import re, sys, collections
names = {}
def name(s):
    m = re.match(r'\((\d+)\)(?: (.*))?$', s)
    if m.group(2): names[m.group(1)] = m.group(2)
    return names.get(m.group(1), m.group(1))
self_, calls, incl = collections.Counter(), collections.Counter(), collections.Counter()
fn = callee = None; pending = 0
for line in open(sys.argv[1]):
    line = line.rstrip()
    if line.startswith('fn='): fn = name(line[3:])
    elif line.startswith('cfn='): callee = name(line[4:])
    elif line.startswith('calls='): pending = int(line[6:].split()[0])
    elif line[:1].isdigit() or line[:1] in '+-*':
        cost = int(line.split()[1]) if len(line.split()) > 1 else 0
        if pending:
            calls[callee] += pending
            if callee != fn: incl[callee] += cost
            pending = 0
        elif fn: self_[fn] += cost
for n in sys.argv[2:]:
    for f in {**calls, **self_}:
        if n in f: print(f"{f[:110]:110} calls {calls[f]:9} inclusive {incl[f]:12} self {self_[f]:12}")
