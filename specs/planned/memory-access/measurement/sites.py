"""The counts of feature 7 (specs/planned/memory-access/measurement.md, "The counts"), from the study branch's probe:
per benchmark its accesses, its sites with their targets and switches, its accesses per target and per bench register,
the writes into translated code, and the accesses each fast-path idea serves; and the checks of the counts.

  uv run --no-project python -I sites.py COUNTS OUT [--twice COUNTS2] [--split SPLIT]

COUNTS holds <benchmark>/counts.tsv of the study branch's runners; OUT is the JSON file written. With --twice, each
counts.tsv must equal COUNTS2's byte for byte; with --split, each benchmark's calls must equal the executions of
`call rax` in the product's run (SPLIT/<benchmark>/split.json)."""
import argparse, json, pathlib, sys

TARGETS = {0: "flash", 1: "RAM", 2: "bench"}
FLASH, RAM, BENCH = 0, 1, 2
# The bench registers (bench-board.md, section 2, and "The behavior the models share"): {offset in the window: (name,
# read class, write class)}; a class is "storage" (the value stored, no effect), "effect" (a side effect or a value of
# time), or "ignored" (a write with no effect).
BLOCKS = {0x1000: "BenchFlag", 0x2000: "BenchCounter", 0x3000: "BenchFifo", 0x4000: "BenchPort", 0xD000: "BenchPort2"}
REGISTERS = {
    "BenchFlag": {0x00: ("CTRL", "storage", "storage"), 0x04: ("START", "storage", "effect"),
                  0x08: ("DELAY", "storage", "storage"), 0x0C: ("STATUS", "effect", "effect"),
                  0x10: ("DATA", "storage", "storage")},
    "BenchCounter": {0x00: ("CTRL", "storage", "effect"), 0x04: ("RELOAD", "storage", "effect"),
                     0x08: ("VALUE", "effect", "ignored"), 0x0C: ("STATUS", "effect", "ignored"),
                     0x10: ("UP", "effect", "ignored")},
    "BenchFifo": {0x00: ("CTRL", "storage", "effect"), 0x04: ("PERIOD", "storage", "storage"),
                  0x08: ("RX", "effect", "ignored"), 0x0C: ("STATUS", "storage", "ignored"),
                  0x10: ("TX", "storage", "ignored")},
    "BenchPort": {0x00: ("OUT", "storage", "effect"), 0x04: ("SETCLR", "storage", "effect"),
                  **{0x08 + 4 * k: (f"CFG{k}", "storage", "storage") for k in range(6)}},
}
REGISTERS["BenchPort2"] = REGISTERS["BenchPort"]
# 6a's accesses per call to the bench window, measured on QEMU (bench-peripherals-competitors-report.md, "The sizes
# and the mix"), and the gate build's calls (tools/bench/build.py, MEMBENCH_PARTS and MEMBENCH_SOLO; the mix's counts
# of bench/firmware/membench/main_registers.c).
PER_CALL = {"poll-short": 578, "poll-long": 34786, "timebase": 329, "status": 480, "items": 513, "writes": 385,
            "config": 184}
CALLS = {"poll-short": 1700, "poll-long": 29, "timebase": 3000, "status": 2000, "items": 2000, "writes": 2600,
         "config": 5700}
MIX = {"poll-short": 1223, "timebase": 168, "status": 315, "items": 71, "writes": 51, "config": 166}


def register(offset):
    """(block, register, read class, write class) of the bench window's OFFSET; an offset no register names ends the
    script, since it has no class."""
    block = BLOCKS.get(offset & ~0xFFF)
    found = REGISTERS.get(block, {}).get(offset & 0xFFF)
    if not found:
        sys.exit(f"sites: the bench window's offset {offset:#x} names no register")
    return (block, *found)


def parse(text):
    """The counts of one counts.tsv."""
    out = {"calls": 0, "targets": {}, "sites": [], "offsets": {}}
    for line in text.splitlines():
        word, *rest = line.split("\t")
        if word == "calls":
            out["calls"] = int(rest[0])
        elif word == "target":
            names = ("piece_reads", "piece_writes", "aligned_reads", "aligned_writes", "unaligned", "unaligned_pieces",
                     "flagged_writes", "marked_writes", "changed", "page_1k_writes", "page_4k_writes",
                     "aligned_writes_page_1k", "aligned_writes_page_4k", "unaligned_writes", "unaligned_pages_1k",
                     "unaligned_pages_4k", "unaligned_targets", "unaligned_flagged", "unaligned_words")
            out["targets"][int(rest[0])] = dict(zip(names, map(int, rest[3:])))
        elif word == "site":
            names = ("accesses", "reads", "writes", "switches", "unaligned", "refused", "flagged_writes", "served")
            target = None if rest[1] == "-" else int(rest[1])
            out["sites"].append({"site": int(rest[0], 16), "target": target, **dict(zip(names, map(int, rest[2:])))})
        elif word == "offset":
            out["offsets"][(int(rest[0]), int(rest[1], 16))] = (int(rest[2]), int(rest[3]), int(rest[4]))
    return out


def summary(c):
    """The numbers the report and rank.py read, of the counts C."""
    sites = {}
    for row in c["sites"]:
        sites.setdefault(row["site"], []).append(row)
    t = c["targets"]

    def get(index, name):
        return t.get(index, {}).get(name, 0)

    per_target = {TARGETS[i]: {"reads": get(i, "piece_reads"), "writes": get(i, "piece_writes"),
                               "accesses": sum(r["accesses"] for r in c["sites"] if r["target"] == i),
                               "unaligned": get(i, "unaligned"), "unaligned_pieces": get(i, "unaligned_pieces")}
                  for i in TARGETS if i in t}
    registers = {}
    for (index, offset), (reads, writes, again) in sorted(c["offsets"].items()):
        block, name, read_class, write_class = register(offset)
        registers[f"{block}.{name}"] = {"offset": offset, "reads": reads, "writes": writes, "again": again,
                                        "read_class": read_class, "write_class": write_class}
    served_grants = sum(r["served"] for r in c["sites"] if r["target"] in (FLASH, RAM))

    def page(size):
        return (get(FLASH, "aligned_reads") + get(RAM, "aligned_reads") + get(RAM, "aligned_writes")
                - get(RAM, f"aligned_writes_page_{size}"))
    storage = sum(r["reads"] * (r["read_class"] == "storage") + r["writes"] * (r["write_class"] != "effect")
                  for r in registers.values())
    bench_writes = sum(r["writes"] for r in registers.values())
    return {
        "calls": c["calls"],
        "pieces": sum(get(i, "piece_reads") + get(i, "piece_writes") for i in t),
        "refused": sum(r["refused"] for r in c["sites"]),
        "sites": len(sites),
        "sites_multi_target": sum(1 for rows in sites.values() if len({r["target"] for r in rows} - {None}) > 1),
        "switches": sum(r["switches"] for r in c["sites"]),
        "switches_after_first": sum(r["switches"] for r in c["sites"]) - sum(
            1 for rows in sites.values() if any(r["target"] is not None for r in rows)),
        "unaligned": sum(r["unaligned"] for r in c["sites"]),
        "per_target": per_target,
        "registers": registers,
        "code": {"flagged_writes": sum(get(i, "flagged_writes") for i in t),
                 "marked_writes": sum(get(i, "marked_writes") for i in t),
                 "changed": sum(get(i, "changed") for i in t),
                 "page_1k_writes": sum(get(i, "page_1k_writes") for i in t),
                 "page_4k_writes": sum(get(i, "page_4k_writes") for i in t)},
        "served": {"grants": served_grants, "pages_1k": page("1k"), "pages_4k": page("4k"),
                   "registers": page("1k") + storage, "events": page("1k") + bench_writes},
        "unaligned_by": {name: sum(get(i, f"unaligned_{name}") for i in t)
                         for name in ("writes", "pages_1k", "pages_4k", "targets", "flagged", "words")},
        "served_bench": {"registers": storage, "events": bench_writes},
        "served_by_target": {
            "grants_flash": sum(r["served"] for r in c["sites"] if r["target"] == FLASH),
            "grants_RAM": sum(r["served"] for r in c["sites"] if r["target"] == RAM),
            "flash_aligned_reads": get(FLASH, "aligned_reads"), "RAM_aligned_reads": get(RAM, "aligned_reads"),
            "RAM_aligned_writes": get(RAM, "aligned_writes"),
            "RAM_marked_page_1k": get(RAM, "aligned_writes_page_1k"),
            "RAM_marked_page_4k": get(RAM, "aligned_writes_page_4k")},
    }


def kernel(name):
    return name.removeprefix("membench-registers-")


def main(argv):
    ap = argparse.ArgumentParser(prog="sites")
    ap.add_argument("counts", type=pathlib.Path)
    ap.add_argument("out", type=pathlib.Path)
    ap.add_argument("--twice", type=pathlib.Path)
    ap.add_argument("--split", type=pathlib.Path)
    a = ap.parse_args(argv)
    result, failed = {}, []
    for d in sorted(p for p in a.counts.iterdir() if (p / "counts.tsv").exists()):
        text = (d / "counts.tsv").read_text()
        if a.twice and (a.twice / d.name / "counts.tsv").read_text() != text:
            failed.append(f"{d.name}: two runs differ")
        s = summary(parse(text))
        if a.split and (split := a.split / d.name / "split.json").exists():
            accesses = json.loads(split.read_text())["accesses"]
            if accesses != s["calls"]:
                failed.append(f"{d.name}: {s['calls']} calls, {accesses} executions of call rax")
            s["check_calls"] = accesses
        if d.name.startswith("membench-registers"):
            k = kernel(d.name)
            expected = sum(MIX[m] * PER_CALL[m] for m in MIX) if k == "membench-registers" else CALLS[k] * PER_CALL[k]
            measured = s["per_target"].get("bench", {}).get("accesses", 0)
            s["check_bench"] = {"expected": expected, "measured": measured}
            if measured != expected:
                failed.append(f"{d.name}: {measured} accesses to the bench window, 6a's count gives {expected}")
        result[d.name] = s
    a.out.write_text(json.dumps(result, indent=1) + "\n")
    for line in failed:
        print(f"sites: {line}", file=sys.stderr)
    print(f"{len(result)} benchmarks, {len(failed)} failed checks")
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
