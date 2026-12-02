#!/usr/bin/env -S uv run --no-project --script
"""ctx.py WT WORK BASE: the context accesses of the generated code, by their displacement's size, in the block maps and
callgrind files of icount's work directory WORK (one directory per benchmark): the instructions whose memory operand has
the base register BASE (r15 today, rsp in variant 6), `lea` left out, and in variant 6 a stage's words (a DWORD at
[rsp + d], d < 64, no index) too. Each is counted in the code (static) and as executed in the window (callgrind). The
displacement's size is the ModRM byte's mod (Intel SDM vol. 2, §2.1.5): 1 an 8-bit one, 2 a 32-bit one."""
import pathlib, re, subprocess, sys
from collections import Counter

wt, work, base = pathlib.Path(sys.argv[1]), pathlib.Path(sys.argv[2]), sys.argv[3]
sys.dont_write_bytecode = True
sys.path.insert(0, str(wt / "tools/bench"))
import counts  # noqa: E402

counts.PINNED = {"state": "r14", "context": base}
OPERAND = re.compile(r"(\w+) PTR \[" + base + r"([^\]]*)\]")


def mod(code):
    """The mod of the ModRM byte of the instruction CODE (bytes): past the prefixes, REX, and the opcode."""
    k = 0
    while code[k] in (0x66, 0xF2, 0xF3) or 0x40 <= code[k] <= 0x4F:
        k += 1
    if code[k] == 0x0F:
        k += 3 if code[k + 1] in (0x38, 0x3A) else 2
    else:
        k += 1
    return code[k] >> 6


def disassembly(code):
    """[(offset, bytes, text)] of CODE by objdump."""
    path = work / "ctx.bin"
    path.write_bytes(code)
    text = subprocess.run(["objdump", "-D", "-b", "binary", "-mi386:x86-64", "-M", "intel", "--insn-width=16", path],
                          capture_output=True, text=True, timeout=600, check=True).stdout
    for line in text.splitlines():
        parts = line.split("\t")
        if len(parts) >= 3 and parts[0].strip().endswith(":"):
            yield int(parts[0].strip()[:-1], 16), bytes.fromhex(parts[1].replace(" ", "")), parts[2].strip()


static, executed = Counter(), Counter()
for bench in sorted(d for d in work.iterdir() if (d / "map").exists()):
    count, _, _ = counts.parse_callgrind((bench / "callgrind.out").read_text())
    for start, code in counts.parse_map((bench / "map").read_text()):
        for offset, raw, text in disassembly(code):
            m = OPERAND.search(text)
            if not m or text.split()[0] == "lea":
                continue
            size, rest = m.groups()
            if base == "rsp" and size == "DWORD" and "*" not in rest and int(rest or "0", 0) < 64:
                continue  # a stage's word
            kind = {1: "8-bit", 2: "32-bit"}.get(mod(raw), "none")
            static[kind] += 1
            executed[kind] += count.get(start + offset, 0)
for kind in ("8-bit", "32-bit", "none"):
    print(f"{kind}: {static[kind]:,} in the code, {executed[kind]:,} executed")
