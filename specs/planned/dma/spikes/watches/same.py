"""same.py A B LIST: whether each benchmark's block maps of two builds hold the same code: the same blocks, of the same bytes but
for the 8-byte immediates that hold a helper's host address (mov r64, imm64: 48 or 49, B8 to BF)."""
import sys, re
def blocks(path):
    out = []
    for line in open(path):
        f = line.split()
        if f[0] == "block": out.append((f[3], re.sub(rb"([\x48\x49][\xb8-\xbf]).{8}", rb"\1", bytes.fromhex(f[4]), flags=re.S)))
    return sorted(out)
same = total = 0
for name in open(sys.argv[3]).read().split():
    a, b = blocks(f"cg/{sys.argv[1]}/{name}/map"), blocks(f"cg/{sys.argv[2]}/{name}/map")
    total += 1
    if a == b: same += 1
    else: print(name, len(a), len(b), sum(x != y for x, y in zip(a, b)))
print(same, "of", total, "the same")
