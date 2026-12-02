"""The counts of one window (README.md), from access-counts.so's output (../../spikes/qemu-access-counts/) and the
ELF: all accesses; those of the stack-pointer-relative sites (push, pop, vpush, vpop, a multiple transfer on SP,
a load or store addressed from SP, found in the disassembly); those of the context-switch code (--switch, the
functions); the exception entries of the handlers (--exception) and the words their stacking moves, which the
plugin doesn't see (the spike's §2), at most 8 stored at the entry and 8 loaded at the return each (a tail-chained
entry stacks nothing; no FP context), so the share with them is an upper bound; and,
per group of source files (--group NAME=REGEX on the defining file, or on '??' for code without debug information,
the C library), the accesses and their SP-relative part.

  uv run --no-project python -I count.py COUNTS.tsv --elf ELF --objdump OBJDUMP [--nm NM] [--switch FUNC]...
      [--exception FUNC]... [--group NAME=REGEX]... [--json]
"""
import argparse, bisect, collections, json, re, subprocess

STACKED_WORDS = 8  # r0-r3, r12, lr, the return address, xPSR [DDI0553 rB.z §B3.19]; at most: tail-chained, none


def read(path):
    rows = []
    for line in open(path):
        if line.startswith("#"):
            continue
        pc, region, size, d, n, execs = line.rstrip("\n").split("\t")
        rows.append((int(pc, 16), d, int(n), int(execs)))
    return rows


def disassembly(objdump, elf):
    out = subprocess.run([objdump, "-d", elf], capture_output=True, text=True, timeout=300, check=True).stdout
    insns = {}
    for line in out.splitlines():
        m = re.match(r"\s*([0-9a-f]+):\s+(?:[0-9a-f]{4} ?){1,2}\s+(\S+)\s*(.*)", line)
        if m:
            insns[int(m[1], 16)] = (m[2], m[3])
    return insns


def sp_relative(mnem, ops):
    """Whether the instruction's accesses are addressed from the stack pointer."""
    m = mnem.split(".")[0]
    if re.fullmatch(r"v?(push|pop)\w*", m):
        return True
    if re.fullmatch(r"v?(ldm|stm)\w*", m):
        return re.match(r"sp\b", ops) is not None
    if re.fullmatch(r"v?(ldr|str)\w*", m):
        return "[sp" in ops
    return False


def functions(nm, elf):
    """Sorted (start, end, name, file) of the ELF's functions; file '??' without debug information."""
    out = subprocess.run([nm, "-S", "-l", "--defined-only", elf], capture_output=True, text=True, timeout=300,
                         check=True).stdout
    funcs = []
    for line in out.splitlines():
        m = re.match(r"([0-9a-f]+) ([0-9a-f]+) [tTwW] (\S+)\s*(\S*)", line)
        if m:
            start = int(m[1], 16) & ~1
            funcs.append((start, start + int(m[2], 16), m[3], m[4].rsplit(":", 1)[0] if m[4] else "??"))
    return sorted(funcs)


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("counts")
    ap.add_argument("--elf", required=True)
    ap.add_argument("--objdump", required=True)
    ap.add_argument("--nm")
    ap.add_argument("--switch", action="append", default=[])
    ap.add_argument("--exception", action="append", default=[])
    ap.add_argument("--group", action="append", default=[])
    ap.add_argument("--json", action="store_true")
    a = ap.parse_args()
    nm = a.nm or re.sub(r"objdump$", "nm", a.objdump)
    rows = read(a.counts)
    insns = disassembly(a.objdump, a.elf)
    funcs = functions(nm, a.elf)
    starts = [f[0] for f in funcs]

    def func_of(pc):
        i = bisect.bisect_right(starts, pc) - 1
        return funcs[i] if i >= 0 and pc < funcs[i][1] else (pc, pc, "?", "??")

    groups = [(g.split("=", 1)[0], re.compile(g.split("=", 1)[1])) for g in a.group]
    total = loads = stores = sp = 0
    switch = collections.Counter()
    by_group = collections.defaultdict(collections.Counter)
    by_func = collections.defaultdict(collections.Counter)
    execs_at = {}
    for pc, d, n, execs in rows:
        execs_at[pc] = execs
        if not n:
            continue
        mnem, ops = insns.get(pc, ("?", ""))
        is_sp = sp_relative(mnem, ops)
        _, _, fname, ffile = func_of(pc)
        total += n
        loads += n if d == "load" else 0
        stores += n if d == "store" else 0
        sp += n if is_sp else 0
        key = "sp" if is_sp else "other"
        if fname in a.switch:
            switch[key] += n
        group = next((name for name, rx in groups if rx.search(ffile)), "rest")
        by_group[group][key] += n
        by_func[fname][key] += n
        by_func[fname]["file"] = 0
    entries = {}
    for handler in a.exception:
        start = next((f[0] for f in funcs if f[2] == handler), None)
        entries[handler] = execs_at.get(start, 0) if start is not None else 0
    stacked = 2 * STACKED_WORDS * sum(entries.values())
    frames = sp + switch["other"]
    result = {
        "accesses": total, "loads": loads, "stores": stores,
        "sp_relative": sp, "sp_share": round(sp / total, 4) if total else 0,
        "switch_code": {"sp_relative": switch["sp"], "other": switch["other"]},
        "exception_entries": entries, "stacked_words": stacked,
        "frames_and_saves": frames, "frames_and_saves_share": round(frames / total, 4) if total else 0,
        "with_stacking": {"accesses": total + stacked, "frames_and_saves": frames + stacked,
                          "share": round((frames + stacked) / (total + stacked), 4) if total else 0},
        "groups": {g: {"accesses": c["sp"] + c["other"], "sp_relative": c["sp"]} for g, c in sorted(by_group.items())},
        "top_functions": [{"function": f, "accesses": c["sp"] + c["other"], "sp_relative": c["sp"]}
                          for f, c in sorted(by_func.items(), key=lambda kv: -(kv[1]["sp"] + kv[1]["other"]))[:20]],
    }
    if a.json:
        print(json.dumps(result, indent=1))
        return
    print(f"accesses {total} (loads {loads}, stores {stores}); SP-relative {sp} = {100 * result['sp_share']:.1f} %")
    print(f"context-switch code: {switch['sp']} SP-relative, {switch['other']} other; exception entries {entries}, "
          f"stacked words {stacked}")
    print(f"frames and saves {frames} = {100 * result['frames_and_saves_share']:.1f} %; with the stacking at most "
          f"{100 * result['with_stacking']['share']:.1f} %")
    for g, c in result["groups"].items():
        print(f"  {g:10} {c['accesses']:>12} {100 * c['accesses'] / total:5.1f} %  SP-relative {c['sp_relative']}")


main()
