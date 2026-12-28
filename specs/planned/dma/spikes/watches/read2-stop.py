import sys
p=sys.argv[1]
s=open(p).read()
def r(a,b):
    global s
    assert s.count(a)==1,(a,s.count(a)); s=s.replace(a,b)
# M's first access is a write to L that stops it, when bit 11 is set
r("t.addr = if v & 64 != 0","t.addr = if v & 2048 != 0 { L } else if v & 64 != 0")
r("wake: |t, _, _| { t.reading = true; Some(Step::Read(word(t.addr))) }","wake: |t, _, _| { if t.addr == L { return Some(Step::Write(word(L), u32::MAX)); } t.reading = true; Some(Step::Read(word(t.addr))) }")
r("4 | 5 => (M, next(&mut r) & 0x7FF & if next(&mut r) % 2 == 0 { 0xFF } else { 0x7FF }),","4 | 5 => (M, next(&mut r) & 0xFFF & if next(&mut r) % 2 == 0 { 0xFF } else { 0xFFF }),")
open(p,"w").write(s)
