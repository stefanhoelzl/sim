#!/usr/bin/env -S uv run --no-project --script
"""regs.py OVERHEAD_PY OUT [KIND]: from overhead.py's callgrind files in OUT (window by default), per benchmark,

- the executed generated-code instructions that name each mapped host register (any width), split into the
  slow-path glue's push and pop of the map and the rest: the accesses a register taken from the map turns into memory
  accesses (the glue's go away);
- the budget's read-modify-writes: `sub [r15+budget]` at each entry (block.rs begin) and `add [r15+budget]` at each
  give-back (give_back), and the share of entries whose exit gives back: variant 5's ceiling.

Output: a Markdown table on stdout and OUT/regs-KIND.json.
"""
import collections, json, pathlib, re, sys

ov_path, out = pathlib.Path(sys.argv[1]), pathlib.Path(sys.argv[2])
kind = sys.argv[3] if len(sys.argv) > 3 else "window"
src = ov_path.read_text().rsplit('\nif __name__ == "__main__":', 1)[0]
exec(compile(src, str(ov_path), "exec"))

# The map (translate/mod.rs MAP, MAP_FIELDS): the guest register of each host register.
MAP = {"rsi": "R0", "rdi": "R1", "r8": "R2", "r9": "R3", "r10": "R4", "r11": "R5", "rbx": "R6", "rbp": "R7",
       "r12": "SP", "r13": "LR"}
ALIASES = {
    "rsi": ("rsi", "esi", "si", "sil"), "rdi": ("rdi", "edi", "di", "dil"), "rbx": ("rbx", "ebx", "bx", "bl", "bh"),
    "rbp": ("rbp", "ebp", "bp", "bpl"),
    **{f"r{n}": (f"r{n}", f"r{n}d", f"r{n}w", f"r{n}b") for n in range(8, 14)},
}
WORD = {a: r for r, names in ALIASES.items() for a in names}
TOKEN = re.compile(r"[a-z0-9]+")


def names(insn):
    """The mapped host registers instruction INSN names."""
    return {WORD[t] for t in TOKEN.findall(insn.text.split(None, 1)[1] if " " in insn.text else "") if t in WORD}


cache = {"dir": out / "objdump"}
cache["dir"].mkdir(exist_ok=True)
rows = {}
for cg in sorted(out.glob(f"*.{kind}.cg")):
    bench = cg.name.split(".")[0]
    prof, bmap = Profile(cg), BlockMap(out / f"{bench}.{kind}.map")
    uses, glue = collections.Counter(), collections.Counter()
    entries = gives = 0
    for start, end, pc, code in bmap.blocks:
        if not any(prof.addr.get(a, 0) for a in range(start, end)):
            continue
        insns = disassemble(code, start, cache)
        labels = classify(insns, bmap.fields)
        for i, lab in zip(insns, labels):
            c = prof.addr.get(i.addr, 0)
            if not c:
                continue
            if lab.startswith("budget checks/sub"):
                entries += c
            elif lab.startswith("budget checks/add"):
                gives += c
            for r in names(i):
                (glue if lab.startswith("slow-path glue/push") else uses)[r] += c
    rows[bench] = {"uses": dict(uses), "glue": dict(glue), "entries": entries, "gives": gives,
                   "generated": sum(prof.addr.get(a, 0) for s_, e_, _, _ in bmap.blocks for a in range(s_, e_))}
(out / f"regs-{kind}.json").write_text(json.dumps(rows, indent=1))

regs = list(MAP)
print(f"Instructions of the generated code ({kind}) that name each mapped register, per 1000 generated instructions; "
      "the slow-path glue's push and pop left out.\n")
print("| benchmark | " + " | ".join(f"{MAP[r]} ({r})" for r in regs) + " | give-backs / entries |")
print("|---" * (len(regs) + 2) + "|")
tot, totg = collections.Counter(), 0
te = tg = 0
for b, row in rows.items():
    g = row["generated"]
    totg += g
    tot.update(row["uses"])
    te += row["entries"]
    tg += row["gives"]
    share = f"{100 * row['gives'] / row['entries']:.1f} %" if row["entries"] else "-"
    print(f"| {b} | " + " | ".join(f"{1000 * row['uses'].get(r, 0) / g:.1f}" for r in regs) + f" | {share} |")
print(f"| all | " + " | ".join(f"{1000 * tot[r] / totg:.1f}" for r in regs) + f" | {100 * tg / te:.1f} % |")
print("\nAbsolute, all benchmarks: " + ", ".join(f"{MAP[r]} {tot[r]:,}" for r in sorted(regs, key=lambda r: tot[r]))
      + f"; generated {totg:,}; entries {te:,}, give-backs {tg:,}")
