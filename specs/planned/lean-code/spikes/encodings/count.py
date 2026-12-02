"""count.py: the redundant bytes dynasm writes on dynamic registers, counted in the 20 gate windows.

  count.py collect PROFILE ELF_DIR OUT     callgrind of each benchmark's window (as overhead.py collect's window)
  count.py report ROOT OUT [MARKED_OUT]    count.json: the executed redundant bytes per form of the run in OUT, and
                                           per emitter site of the marker build's run (count-sites.patch) in
                                           MARKED_OUT; table.py and share.py read it

An instruction's redundant bytes, decoded from its bytes (Intel SDM vol. 2A §2.1, §2.2.1, tables 2-2 and 2-5):
  REX   a REX prefix 40 (no W, R, X, B) on an instruction with no spl, bpl, sil, or dil operand;
  SIB   a SIB byte with no index (index 100, REX.X 0) and a base other than rsp and r12;
  disp  a displacement of 8 bits that is 0, with mod 01, on a base other than rbp and r13.
The marker build (count-sites.patch, throwaway) records where each x86!, asm!, and x64! invocation starts writing in
its block, and the profile writes those offsets, placed, into the block map as `mark <address> <file> <line>`; every
instruction up to the next mark is that site's. Its code is the clean build's byte for byte.
"""
import bisect, collections, json, pathlib, re, subprocess, sys
from concurrent.futures import ThreadPoolExecutor



def overhead(root):
    sys.path.insert(0, str(root / "specs/planned/vectors-and-speed/overhead"))
    import overhead as o
    return o


def collect(profile, elfs, out):
    out.mkdir(parents=True, exist_ok=True)

    def one(elf):
        stem = f"{elf.stem}.window"
        r = subprocess.run(["valgrind", "--tool=callgrind", "--smc-check=all", "--dump-instr=yes",
                            "--toggle-collect=*profile::window*", f"--callgrind-out-file={stem}.cg", str(profile),
                            str(elf.resolve()), f"{stem}.map"], cwd=out, stdin=subprocess.DEVNULL,
                           capture_output=True, text=True, timeout=3600, check=False)
        (out / f"{stem}.out").write_text(r.stdout + r.stderr)
        return elf.stem, r.returncode

    with ThreadPoolExecutor(4) as ex:
        for stem, code in ex.map(one, sorted(elfs.glob("*.elf"))):
            print(stem, code, flush=True)


LINE = re.compile(r"^\s*([0-9a-f]+):\t((?:[0-9a-f]{2} )+)\s*\t?(.*)$")
BYTE_REGS = re.compile(r"\b(spl|bpl|sil|dil)\b")
PREFIXES = {0x66, 0xF2, 0xF3, 0xF0, 0x2E, 0x3E, 0x26, 0x64, 0x65, 0x36}


def disassemble_block(block, scratch):
    """(address, bytes, text) of every instruction of BLOCK, decoded on its own: the arena's bytes past a block's code
    and before the next block's start decode across that start."""
    start, _, _, code = block
    path = scratch / f"{start:x}.bin"
    path.write_bytes(code)
    out = subprocess.run(["objdump", "-D", "-b", "binary", "-mi386:x86-64", "-M", "intel", "--insn-width=16",
                          f"--adjust-vma={start:#x}", str(path)], capture_output=True, text=True, timeout=600,
                         check=True).stdout
    path.unlink()
    insns = []
    for line in out.splitlines():
        m = LINE.match(line)
        if m:
            insns.append((int(m.group(1), 16), bytes.fromhex(m.group(2).replace(" ", "")), m.group(3).strip()))
    return insns


def disassemble(blocks, scratch):
    """The instructions of every block of BLOCKS, in the order of their addresses."""
    with ThreadPoolExecutor(8) as ex:
        return [i for insns in ex.map(lambda b: disassemble_block(b, scratch), sorted(blocks)) for i in insns]


def redundant(b, text):
    """The redundant bytes of the instruction B: (rex, sib, disp), each 0 or 1."""
    i = 0
    while b[i] in PREFIXES:
        i += 1
    rex = b[i] if 0x40 <= b[i] <= 0x4F else None
    if rex is not None:
        i += 1
    if b[i] in (0xC4, 0xC5):  # VEX: no REX; ModRM after the opcode
        i += (3 if b[i] == 0xC4 else 2) + 1
    elif b[i] == 0x0F:
        i += 3 if b[i + 1] in (0x38, 0x3A) else 2
    else:
        i += 1
    r_rex = int(rex == 0x40 and not BYTE_REGS.search(text))
    r_sib = r_disp = 0
    if "[" in text and "rip" not in text and i < len(b):
        modrm = b[i]
        mod, rm = modrm >> 6, modrm & 7
        base_low = rm
        if mod != 3 and rm == 4:
            sib = b[i + 1]
            index = (sib >> 3) & 7 | ((rex or 0) >> 1 & 1) << 3
            base_low = sib & 7
            r_sib = int(index == 4 and base_low != 4 and not (mod == 0 and base_low == 5))
            disp_at = i + 2
        else:
            disp_at = i + 1
        if mod == 1 and b[disp_at] == 0 and base_low != 5:
            r_disp = 1
    return r_rex, r_sib, r_disp


REG = re.compile(r"\b(r[a-ds][xi]|r[sb]p|r\d+|e[a-ds][xi]|e[sb]p|r\d+d|[a-ds][xi]|[sb]p|r\d+w|[a-d][lh]|[sd]il|[sb]pl|r\d+b)\b")


def reg_class(r):
    if re.fullmatch(r"r[a-ds][xi]|r[sb]p|r\d+", r):
        return "r64"
    if re.fullmatch(r"e[a-ds][xi]|e[sb]p|r\d+d", r):
        return "r32"
    if re.fullmatch(r"[a-ds][xi]|[sb]p|r\d+w", r):
        return "r16"
    return "r8"


def form(text, b):
    """The instruction's form: its mnemonic, its operands' classes, a memory operand's shape."""
    t = text.split("#")[0].strip()
    toks = t.split(None, 1)
    while toks and toks[0] in ("rex", "data16", "lock"):
        toks = toks[1].split(None, 1) if len(toks) > 1 else []
    mn = toks[0] if toks else "?"
    ops = []
    for op in (toks[1].split(",") if len(toks) > 1 else []):
        op = op.strip()
        m = re.search(r"\[([^\]]+)\]", op)
        if m:
            # objdump writes a SIB without an index as `riz*1`, a zero displacement as `+0x0`: the source's form
            # has neither.
            inner = re.sub(r"\+0x0$", "", m.group(1).replace("+riz*1", ""))
            base = inner.split("+")[0].split("-")[0]
            shape = "rsp" if base == "rsp" else "b"
            if "*" in inner or re.search(r"\+(?:r|e)", inner.split("+", 1)[1] if "+" in inner else ""):
                shape += "+i"
            if re.search(r"[+-]0x[0-9a-f]+$", inner):
                shape += "+d"
            size = op.split("PTR")[0].strip().split()[0] if "PTR" in op else ""
            ops.append(f"{size.lower()}[{shape}]".strip())
        elif REG.fullmatch(op):
            ops.append(reg_class(op))
        elif re.fullmatch(r"-?0x[0-9a-f]+|-?\d+", op):
            ops.append("imm")
        else:
            ops.append(op)
    return f"{mn} {', '.join(ops)}".strip()


def analyze(o, out, stem, scratch):
    p = o.Profile(out / f"{stem}.window.cg")
    m = o.BlockMap(out / f"{stem}.window.map")
    insns = disassemble(m.blocks, scratch)
    inside = set()
    for s, e, _, _ in m.blocks:
        inside.add((s, e))
    starts = sorted(s for s, _ in inside)
    ends = {s: e for s, e in inside}
    rows = collections.Counter()  # (site, form, kind) -> [exec, bytes]
    totals = collections.Counter()
    # callgrind's executions at the blocks' addresses, whichever instruction starts there: the decoded sum must equal it.
    ranges = sorted(inside)
    for a, n in p.addr.items():
        k = bisect.bisect_right(ranges, (a, float("inf"))) - 1
        if k >= 0 and a < ranges[k][1]:
            totals["raw"] += n
    # The marker build's map: `mark <address> <file> <line>` where a macro site starts writing; the last one at an
    # address is the one that wrote there (a site that writes only a label writes nothing).
    marks = {}
    for line in open(out / f"{stem}.window.map"):
        if line.startswith("mark "):
            _, a, f, l = line.split()
            marks[int(a, 16)] = f"{f.replace('crates/', '')}:{l}"
    mark_at = sorted(marks)
    site = None
    mi = 0
    bi = 0
    for addr, b, text in insns:
        while bi < len(starts) and addr >= ends[starts[bi]]:
            bi += 1
        if bi >= len(starts) or addr < starts[bi]:
            continue  # gap filler
        if addr == starts[bi]:
            site = None
        while mi < len(mark_at) and mark_at[mi] <= addr:
            site = marks[mark_at[mi]]
            mi += 1
        n = p.addr.get(addr, 0)
        totals["insns"] += n
        totals["bytes"] += n * len(b)
        totals["static"] += 1
        totals["static_bytes"] += len(b)
        try:
            rx, sb, dp = redundant(b, text)
        except IndexError:  # a block's padding past its code, which objdump decodes as `(bad)`
            totals["undecoded_exec"] += n
            totals["undecoded"] += 1
            continue
        r = rx + sb + dp
        if not r:
            continue
        f = form(text, b)
        kind = "+".join(k for k, v in (("REX", rx), ("SIB", sb), ("disp0", dp)) if v)
        key = (site, f, kind)
        rows[key + ("exec",)] += n
        rows[key + ("bytes",)] += n * r
        rows[key + ("static",)] += 1
        rows[key + ("static_bytes",)] += r
        totals["red_insns"] += n
        totals["red_bytes"] += n * r
        totals["red_static"] += 1
        totals["red_static_bytes"] += r
        totals["rex"] += n * rx
        totals["sib"] += n * sb
        totals["disp"] += n * dp
    return rows, totals


def report(root, out, marked=None):
    """The rows and totals of each benchmark of the run in OUT ("base") and of the marker build's in MARKED."""
    o = overhead(root)
    scratch = pathlib.Path.cwd() / "objdump"
    scratch.mkdir(exist_ok=True)
    stems = sorted(p.name.split(".")[0] for p in out.glob("*.window.map"))
    return {run: {stem: analyze(o, d, stem, scratch) for stem in stems}
            for run, d in (("base", out), ("marked", marked)) if d is not None}


def main():
    if sys.argv[1] == "collect":
        collect(pathlib.Path(sys.argv[2]).resolve(), pathlib.Path(sys.argv[3]), pathlib.Path(sys.argv[4]))
        return
    root, out = pathlib.Path(sys.argv[2]), pathlib.Path(sys.argv[3])
    marked = pathlib.Path(sys.argv[4]) if len(sys.argv) > 4 else None
    dump = {run: {stem: {"totals": dict(totals), "rows": [[k[0] or "?", *k[1:], v] for k, v in rows.items()]}
                  for stem, (rows, totals) in per.items()}
            for run, per in report(root, out, marked).items()}
    (pathlib.Path.cwd() / "count.json").write_text(json.dumps(dump))
    print("written count.json")


if __name__ == "__main__":
    main()
