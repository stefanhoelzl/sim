"""The spike's analysis of access-counts.so's output (qemu-access-counts.md): totals by region, direction, and width,
the distinct sites, and, with --elf, the check of every site's bytes against its executions times the bytes its
instruction moves, read from the disassembly (arm-none-eabi-objdump).

  uv run --no-project python -I analyze.py COUNTS.tsv [--elf ELF --objdump OBJDUMP]
"""
import argparse, collections, re, subprocess, sys

REGIONS = ["code", "sram", "peripheral", "ram-60", "ram-80", "device-a0", "device-c0", "system"]  # address >> 29


def read(path):
    rows = []
    for line in open(path):
        if line.startswith("#"):
            continue
        pc, region, size, d, n, execs = line.split("\t")
        rows.append((int(pc, 16), region, size, d, int(n), int(execs)))
    return rows


def regs(text):
    """The number of registers in a list like {r4, r5, lr} or {d8-d15}."""
    n = 0
    for part in re.search(r"\{([^}]*)\}", text)[1].split(","):
        a = re.findall(r"\d+", part)
        n += int(a[1]) - int(a[0]) + 1 if "-" in part else 1
    return n


def bytes_per_exec(mnem, ops):
    """The data bytes one execution of the instruction moves (None: not a load or store this check knows)."""
    m = re.sub(r"(eq|ne|cs|hs|cc|lo|mi|pl|vs|vc|hi|ls|ge|lt|gt|le)$", "", mnem.split(".")[0])
    if m in ("tbb", "tbh"):  # a table branch loads its offset
        return 1 if m == "tbb" else 2
    if m in ("ldm", "ldmia", "ldmdb", "stm", "stmia", "stmdb", "push", "pop"):
        return 4 * regs(ops)
    if m in ("vpush", "vpop", "vldmia", "vstmia", "vldmdb", "vstmdb", "vldm", "vstm"):
        return regs(ops) * (8 if "{d" in ops else 4)
    if m in ("vldr", "vstr"):
        return 8 if ops.lstrip().startswith("d") else 4
    if m in ("ldrd", "strd"):
        return 8
    if re.fullmatch(r"(ldr|str)(ex)?(h|sh)?t?", m) and "h" in m:
        return 2
    if re.fullmatch(r"(ldr|str)(ex)?(b|sb)t?", m):
        return 1
    if re.fullmatch(r"(ldr|str)(ex)?t?", m):
        return 4
    return None


def disassembly(objdump, elf):
    out = subprocess.run([objdump, "-d", elf], capture_output=True, text=True, timeout=120, check=True).stdout
    insns = {}
    for line in out.splitlines():
        m = re.match(r"\s*([0-9a-f]+):\s+(?:[0-9a-f]{4} ?){1,2}\s+(\S+)\s*(.*)", line)
        if m:
            insns[int(m[1], 16)] = (m[2], m[3])
    return insns


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("counts")
    ap.add_argument("--elf")
    ap.add_argument("--objdump")
    a = ap.parse_args()
    rows = read(a.counts)
    by = collections.Counter()
    for pc, region, size, d, n, _ in rows:
        if n:
            by[(REGIONS[int(region)], d, int(size))] += n
    total = sum(by.values())
    print(f"accesses {total}  loads {sum(n for k, n in by.items() if k[1] == 'load')}  "
          f"stores {sum(n for k, n in by.items() if k[1] == 'store')}  "
          f"sites {len({pc for pc, *_, n, _e in rows if n})}")
    for region in REGIONS:
        part = {k: n for k, n in by.items() if k[0] == region}
        if part:
            s = sum(part.values())
            print(f"  {region:10} {s:>12} {100 * s / total:5.1f} %  " + "  ".join(
                f"{d[0]}{w}:{n}" for (_, d, w), n in sorted(part.items(), key=lambda kv: (kv[0][1], kv[0][2]))))
    if not a.elf:
        return
    insns = disassembly(a.objdump, a.elf)
    site_bytes, site_execs = collections.Counter(), {}
    for pc, region, size, d, n, execs in rows:
        site_execs[pc] = execs
        if n:
            site_bytes[pc] += n * int(size)
    ok = bad = unknown = cond = 0
    conditional = re.compile(r".+(eq|ne|cs|hs|cc|lo|mi|pl|vs|vc|hi|ls|ge|lt|gt|le)(\.\w+)?$")
    lines = []
    for pc, execs in sorted(site_execs.items()):
        mnem, ops = insns.get(pc, ("?", ""))
        per = bytes_per_exec(mnem, ops)
        if per is None:
            if site_bytes[pc]:
                unknown += 1
                lines.append(f"  unknown 0x{pc:08x} {mnem} {ops}: {site_bytes[pc]} bytes, {execs} execs")
            continue
        if site_bytes[pc] == execs * per:
            ok += 1
        elif conditional.fullmatch(mnem) and site_bytes[pc] < execs * per and site_bytes[pc] % per == 0:
            cond += 1  # in an IT block: an execution whose condition fails accesses nothing
            lines.append(f"  cond    0x{pc:08x} {mnem} {ops}: {site_bytes[pc] // per} of {execs} execs accessed")
        else:
            bad += 1
            lines.append(f"  differ  0x{pc:08x} {mnem} {ops}: {site_bytes[pc]} bytes, {execs} execs x {per}")
    print(f"check: sites with bytes == execs x bytes per execution: {ok}; conditional, fewer: {cond}; differ: {bad}; "
          f"accessing but not a known load or store: {unknown}")
    print("\n".join(lines))
    sys.exit(1 if bad or unknown else 0)


main()
