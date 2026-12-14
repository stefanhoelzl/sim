"""One-off: the listing check of the spike. Per benchmark, the blocks of two block maps (ARGV[1], ARGV[2] directories of
`./x bench`'s counts): each block's pc and code bytes, an 8-byte host address that differs between the two runners
masked where the bytes before it are a `mov reg, imm64` (REX.W B8+r). Prints the benchmarks whose listings differ."""
import pathlib
import sys

def listing(path):
    blocks = []
    for line in path.read_text().splitlines():
        words = line.split()
        if words[:1] != ["block"]:
            continue
        code = bytearray(bytes.fromhex(words[4]) if len(words) > 4 else b"")
        k = 0
        while k + 10 <= len(code):
            if code[k] in (0x48, 0x49) and 0xB8 <= code[k + 1] <= 0xBF:
                code[k + 2:k + 10] = b"\0" * 8
                k += 10
            else:
                k += 1
        blocks.append((int(words[3], 16), bytes(code)))
    return sorted(blocks)

a, b = pathlib.Path(sys.argv[1]), pathlib.Path(sys.argv[2])
same = differ = 0
for bench in sorted(p.name for p in a.iterdir() if (p / "map").exists()):
    if listing(a / bench / "map") == listing(b / bench / "map"):
        same += 1
    else:
        differ += 1
        print("differs:", bench)
print(f"{same} identical, {differ} differ")
