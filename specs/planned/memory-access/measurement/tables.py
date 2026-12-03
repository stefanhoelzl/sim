"""The tables of measurement-report-2.md, from the outputs of split.py, sites.py, and rank.py.

  uv run --no-project python -I tables.py TIP MAIN SPLIT TODAY_RUNS SITES RANK RANK_TODAY

TIP and MAIN are numbers files (bench/numbers.toml, numbers-main.toml); SPLIT/<benchmark>/split.json, TODAY_RUNS/
<benchmark>/today.json, SITES sites.py's JSON, RANK rank.py's, RANK_TODAY its --today-cost. Each table is Markdown on stdout under a line `## name`.
The gap table's check: the tip's generated code less its call sites equals main's less its inline path, so the rise of
the generated code is the call sites'; a benchmark where they differ by over 0.1 per access ends the script with 1. The
extra instructions of main's flash accesses, FLASH_EXTRA each, are its second region check and the jump back."""
import json, pathlib, sys, tomllib

PARTS = ("saves", "call", "flags", "instant", "alignment", "lookup", "target", "code", "stage")
FIXED = 8  # of the call: mov esi, mov edx, the context's lea, mov r8, mov rax, call, bt, jb
FLASH_EXTRA = 4  # lea, cmp, ja again and the jump back, the base load and the access being the first check's
SPACE = " "
sys.dont_write_bytecode = True
sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
from rank import LIMIT as rank_limit, NAMES  # noqa: E402


def number(n):
    return f"{n:,}".replace(",", SPACE)


def table(name, head, rows):
    print(f"\n## {name}\n| " + " | ".join(head) + " |\n|---|" + "---:|" * (len(head) - 1))
    for r in rows:
        print("| " + " | ".join(r) + " |")


def main(argv):
    tip, held = (tomllib.loads(pathlib.Path(p).read_text())["benchmarks"] for p in argv[:2])
    split_dir, today_dir = map(pathlib.Path, argv[2:4])
    sites, rank, rank_today = (json.loads(pathlib.Path(p).read_text()) for p in argv[4:7])
    splits = {b: json.loads((split_dir / b / "split.json").read_text()) for b in tip}
    rows = rank["benchmarks"]
    table("Per access", ["Benchmark", "Accesses", "Per access", "Saves", "Call", "Flags", "Instant", "Alignment",
                         "Lookup", "Target", "Code test", "Stage", "Unattributed"],
          [[f"`{b}`", number(s["accesses"]), f"{s['access_cost'] / s['accesses']:.1f}",
            *(f"{s['parts'][p] / s['accesses']:.1f}" for p in PARTS), f"{s['unattributed'] / s['accesses']:.1f}"]
           for b, s in splits.items()])
    gap, sums, bad = [], {}, []
    for b, m in held.items():
        s, t, n = splits[b], json.loads((today_dir / b / "today.json").read_text()), tip[b]
        a, g = s["accesses"], s["generated_parts"]
        inline, flash = t["instructions"], FLASH_EXTRA * t["flash"]
        apart = (n["generated"] - sum(g.values()) + g["stage"]) - (m["generated"] - inline - flash)
        if abs(apart) > 0.1 * a:
            bad.append(f"{b}: {apart}")
        gap.append([f"`{b}`", number(m["generated"]), number(n["generated"]),
                    f"{100 * (n['generated'] / m['generated'] - 1):+.1f} %", f"{100 * a / m['generated']:.1f}",
                    f"{g['saves'] / a:.2f}", f"{FIXED:.2f}", f"{g['call'] / a - FIXED:.2f}", f"{g['flags'] / a:.2f}",
                    f"{g['code'] / a:.2f}", f"{inline / a:.2f}", f"{flash / a:.2f}",
                    f"{(n['generated'] - m['generated']) / a:.2f}"])
        shared = "shared" if not b.startswith("membench") else "membench"
        for key in (shared, "all"):
            x = sums.setdefault(key, [0] * 9)
            for k, v in enumerate((m["generated"], n["generated"], a, g["saves"], g["call"], g["flags"], g["code"],
                                   inline, flash)):
                x[k] += v
    for key, (mg, ng, a, saves, call, flags, code, inline, flash) in sums.items():
        gap.append([f"the {key}", number(mg), number(ng), f"{100 * (ng / mg - 1):+.1f} %", f"{100 * a / mg:.1f}",
                    f"{saves / a:.2f}", f"{FIXED:.2f}", f"{call / a - FIXED:.2f}", f"{flags / a:.2f}",
                    f"{code / a:.2f}", f"{inline / a:.2f}", f"{flash / a:.2f}", f"{(ng - mg) / a:.2f}"])
    table("The generated code against main's", ["Benchmark", "Main's", "Tip's", "Rise", "Accesses per 100 of main's",
                                                "Saves", "Call, fixed", "Call, moves", "Flags", "Code test",
                                                "Main's inline path", "Main's flash path", "Rise per access"], gap)
    table("The bound", ["Benchmark", "Baseline", "Its window", "Its estimate", "Tip's window", "Tip's rise",
                        "Outside the accesses", "Its generated", "Bound, window", "Bound, estimate"],
          [[f"`{b}`", r["baseline"], number(r["base_window"]), number(r["base_estimate"]), number(r["window"]),
            f"{100 * (r['window'] / r['base_window'] - 1):+.1f} %",
            number(r["outside"]), number(r["outside_generated"]), f"{r['ideas']['bound']['window_rise']:+.1f} %",
            f"{r['ideas']['bound']['estimate_rise']:+.1f} %"] for b, r in rows.items()])
    table("The counts", ["Benchmark", "Sites", "With 2 targets", "Switches", "Unaligned", "Refused", "Flash", "RAM",
                         "Bench", "Writes to a target with code"],
          [[f"`{b}`", str(sites[b]["sites"]), str(sites[b]["sites_multi_target"]),
            number(sites[b]["switches_after_first"]), number(sites[b]["unaligned"]), number(sites[b]["refused"]),
            *(number(sites[b]["per_target"].get(t, {}).get("accesses", 0)) for t in ("flash", "RAM", "bench")),
            number(sites[b]["code"]["flagged_writes"])] for b in tip])
    table("Unaligned", ["Benchmark", "Unaligned", "Writes", "Words", "Across 1 KB", "Across 4 KB", "Across targets",
                        "Per unaligned access", "Their cost", "Of the baseline's window", "Aligned read, write"],
          [[f"`{b}`", number(sites[b]["unaligned"]), *(number(sites[b]["unaligned_by"][k]) for k in
                                                       ("writes", "words", "pages_1k", "pages_4k", "targets")),
            f"{r['per_unaligned']:.1f}", number(round(r["per_unaligned"] * r["unaligned"])),
            f"{100 * r['per_unaligned'] * r['unaligned'] / r['base_window']:.1f} %",
            f"{r['gen_path'] + r['aligned']['reads'] + r['target_per_piece']['RAM reads']:.1f}, "
            f"{r['gen_path'] + r['aligned']['writes'] + r['target_per_piece']['RAM writes']:.1f}"]
           for b, r in rows.items() if r["unaligned"]])
    table("Registers", ["Benchmark", "Register", "Read class", "Write class", "Reads", "Again", "Writes",
                        "Path per access", "Their share of the window"],
          [[f"`{b}`", f"`{name}`", r["read_class"], r["write_class"], number(r["reads"]), number(r["again"]),
            number(r["writes"]), f"{path(rows[b], r):.1f}",
            f"{100 * path(rows[b], r) * (r['reads'] + r['writes']) / rows[b]['window']:.1f} %"]
           for b in tip for name, r in sites[b]["registers"].items() if r["reads"] + r["writes"] > 100_000])
    ideas_of = {"memory": ("grants", "pages_1k", "grants_u", "pages_u", "mapped", "combined"),
                "registers": ("grants", "pages_1k", "registers", "events", "expiry", "mapped", "combined")}
    for name, ideas in ideas_of.items():
        chosen = {b: r for b, r in rows.items() if b.startswith("membench-registers") == (name == "registers")}
        for title, where in (("", rank), (", at today's cost", rank_today)):
            table(f"Rises, {name}{title}", ["Benchmark", *(NAMES[i] for i in ideas)],
                  [[f"`{b}`", *("{window_rise:+.1f} / {estimate_rise:+.1f}".format(**where["benchmarks"][b]["ideas"][i])
                                for i in ideas)] for b in chosen])
    for title, where in (("", rank), (", at today's cost", rank_today)):
        ranking = []
        for i, r in sorted(where["ideas"].items(), key=lambda item: item[1]["window"]):
            served = sum(x["ideas"][i]["served"] for x in where["benchmarks"].values())
            ranking.append([NAMES[i], number(served), f"{(where['tip_window'] - r['window']) / served:.1f}",
                            *(f"{100 * (r[a] / base - 1):+.1f} %" for a, base in (
                                ("window", where["base_window"]), ("estimate", where["base_estimate"]),
                                ("window_today", r["base_window_today"]), ("estimate_today", r["base_estimate_today"]))),
                            str(r["inside"]), str(r["inside_today"])])
        table(f"Ranking{title}", ["Idea", "Served", "Removed per served", "Window, 55", "Estimate, 55", "Window, 38",
                                  "Estimate, 38", "Inside, of 55", "Inside, of 38"], ranking)
        table(f"Over 2 %{title}", ["Idea", "Benchmarks over 2 %"],
              [[NAMES[i], ", ".join(f"`{b}` {x['ideas'][i]['rise']:+.1f}" for b, x in sorted(
                  where["benchmarks"].items(), key=lambda p: -p[1]["ideas"][i]["rise"])
                  if x["ideas"][i]["rise"] > rank_limit)] for i in where["ideas"]])
    table("Served", ["Benchmark", "Accesses", *(NAMES[i] for i in rank["ranking"])],
          [[f"`{b}`", number(r["accesses"]), *(number(r["ideas"][i]["served"]) for i in rank["ranking"])]
           for b, r in rows.items() if b.startswith(("coremark", "membench-code", "membench-registers"))
           or r["unaligned"]])
    forms = {}
    for s in splits.values():
        for f, (entries, own) in s["functions"].items():
            if "native::helper::<" in f or "native::split::<" in f or "native::reach_pieces" in f or \
                    "memory_map::unaligned" in f or "SocState>::" in f:
                x = forms.setdefault(f, [set(), 0])
                x[0].add(round(own / entries, 1))
                x[1] += entries
    table("Functions", ["Function", "Entries, all 55", "Own instructions per entry, over the benchmarks"],
          [[f"`{f}`", number(n), f"{min(o):.1f} to {max(o):.1f}"] for f, (o, n) in sorted(forms.items())])
    for line in bad:
        print(f"tables: the generated code outside the call sites differs: {line}", file=sys.stderr)
    return 1 if bad else 0


def path(r, register):
    """The path of one aligned access of a bench register of the benchmark R, the mean over REGISTER's accesses."""
    cost = {d: r["gen_path"] + r["aligned"][d] + r["target_per_piece"].get(f"bench {d}", 0) for d in ("reads", "writes")}
    return sum(cost[d] * register[d] for d in cost) / (register["reads"] + register["writes"])


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
