"""The bound and the ranking of feature 7 (specs/planned/memory-access/measurement.md, "Today's translator" and "What
the report hands over"): per benchmark, the tip's window, the split, the counts, and today's inline path, against the
benchmark's baseline; each fast-path idea's estimate; and the ideas ranked by their windows over all benchmarks.

  uv run --no-project python -I rank.py TIP TODAY CODE REGISTERS SPLIT TODAY_RUNS SITES OUT [--today-cost]

TIP, TODAY, CODE, REGISTERS: the numbers files of the tip, 865aa8648 (the 20 benchmarks and the two data mixes with
their kernels), 741e5e2e3 (membench-code), and 3ac6d5b3b (membench-registers); SPLIT/<benchmark>/split.json of
split.py; TODAY_RUNS/<benchmark>/today.json of `split.py --today` on 865aa8648's runs; SITES the JSON of sites.py.
Every benchmark name read goes through common.renamed, so the earlier files' old Embench names meet today's. OUT is
the JSON written; the ranking and the per-benchmark table of the ideas' rises go to stdout. With --today-cost, the
grant's slot and the page table's entry cost 0, so the served accesses cost today's inline path; an event's record
keeps its EVENT instructions, since today's translator has no events.

An idea's window is the tip's, less each served access's path at its measured cost (the generated call site, the
common Rust parts per access, and its target's function per piece of its target and direction), plus the served
accesses at the idea's cost per access. Every number is host instructions; the estimate weighs the generated code's
and the failed forwardings as counts.py does."""
import json, pathlib, re, sys, tomllib

sys.dont_write_bytecode = True
sys.path.insert(0, str(pathlib.Path(__file__).resolve().parents[4] / "tools/bench"))
from common import renamed  # noqa: E402

CYCLES_PER_INSTRUCTION, CYCLES_PER_FORWARDING = 0.259, 11  # tools/bench/counts.py
LIMIT = 2.0  # percent, tools/gate/speed.py LIMIT_PERCENT; a rise counts inside at 2.0 or less, unrounded
SLOT = 1  # the per-site grant's load of its slot, an estimate
ENTRY = 2  # the page table's entry load and test, an estimate
EVENT = 4  # an event's record: the queue pointer's load, the stores of the offset and the value, its bump; an estimate
TREE_SLACK = 20  # instructions the helper's parts and its inclusive cost may differ by: memcpy's share, rounded
# The description's closures, in the order of their targets' functions (peek, read, write per target; the bench
# window has no peek): closure number -> (target, direction).
CLOSURES = {1: ("flash", "reads"), 2: ("flash", "writes"), 4: ("RAM", "reads"), 5: ("RAM", "writes"),
            6: ("bench", "reads"), 7: ("bench", "writes")}
IDEAS = ("bound", "grants", "pages_4k", "pages_1k", "registers", "events")


def numbers(path):
    t = tomllib.loads(pathlib.Path(path).read_text())
    return ({renamed(b): n for b, n in t["benchmarks"].items()}, {renamed(b): h for b, h in t["elfs"].items()})


def window(n):
    return n["generated"] + n["rust"]


def estimate(generated, forwardings):
    return round(CYCLES_PER_INSTRUCTION * generated + CYCLES_PER_FORWARDING * forwardings)


def rise(new, old):
    return 100 * (new - old) / old


def main(argv):
    today_cost = "--today-cost" in argv
    tip_path, today_path, code_path, reg_path, split_dir, today_dir, sites_path, out = [a for a in argv if a[:2] != "--"]
    slot, entry = (0, 0) if today_cost else (SLOT, ENTRY)
    tip, tip_elfs = numbers(tip_path)
    today, today_elfs = numbers(today_path)
    code, _ = numbers(code_path)
    registers, _ = numbers(reg_path)
    sites = {renamed(b): s for b, s in json.loads(pathlib.Path(sites_path).read_text()).items()}
    inline = {renamed(p.parent.name): json.loads(p.read_text()) for p in pathlib.Path(today_dir).glob("*/today.json")}
    mean_inline = sum(v["instructions"] for v in inline.values()) / sum(v["checks"] for v in inline.values())
    result, problems = {}, []
    for b, n in tip.items():
        s = json.loads((pathlib.Path(split_dir) / b / "split.json").read_text())
        c = sites[b]
        base = today if b in today else code if b.startswith("membench-code") else registers
        base_name = "865aa8648" if b in today else "741e5e2e3" if b.startswith("membench-code") else "3ac6d5b3b"
        if b in today and today_elfs[b] != tip_elfs[b]:
            problems.append(f"{b}: its ELF changed since 865aa8648")
        if s["window"] != window(n):
            problems.append(f"{b}: the line-table window {s['window']}, the file's {window(n)}")
        a = s["accesses"]
        gen_parts, rust_parts = s["generated_parts"], s["rust_parts"]
        tree = sum(rust_parts.values()) + s["unattributed"]
        if abs(tree - s["helper_inclusive"]) > TREE_SLACK:
            problems.append(f"{b}: the parts sum to {tree}, helper's inclusive cost is {s['helper_inclusive']}")
        if s["unattributed"] > 0.05 * s["access_cost"]:
            problems.append(f"{b}: {s['unattributed']} unattributed, over 5 % of the access cost")
        if abs(sum(s["target_roots"].values()) - rust_parts["target"]) > 1e-4 * rust_parts["target"]:
            problems.append(f"{b}: the targets' calls {sum(s['target_roots'].values())}, the part {rust_parts['target']}")
        fixed = gen_parts["stage"] + gen_parts["code"]  # generated outside the call sites: stays in every idea
        gen_path = (sum(gen_parts.values()) - fixed) / a
        rust_common = (sum(rust_parts.values()) - rust_parts["target"] + s["unattributed"]) / a
        roots = {}
        for name, cost in s["target_roots"].items():
            k = int(re.search(r"closure#(\d+)", name)[1])
            roots[CLOSURES[k]] = roots.get(CLOSURES[k], 0) + cost
        per_piece = {key: cost / c["per_target"][key[0]][key[1]] for key, cost in roots.items()
                     if c["per_target"].get(key[0], {}).get(key[1])}
        outside_gen = n["generated"] - sum(gen_parts.values())
        outside = s["window"] - s["access_cost"]
        t = inline.get(b) or inline.get(b.replace("membench-code", "membench-system"))
        served_cost = t["instructions"] / t["checks"] if t else mean_inline
        pt = c["per_target"]

        def by_direction(target, served):
            """SERVED accesses of TARGET split by direction as its pieces are."""
            r, w = pt.get(target, {}).get("reads", 0), pt.get(target, {}).get("writes", 0)
            return {(target, "reads"): served * r / (r + w) if r + w else 0,
                    (target, "writes"): served * w / (r + w) if r + w else 0}
        reg = c["registers"]
        bench_storage = {("bench", "reads"): sum(r["reads"] for r in reg.values() if r["read_class"] == "storage"),
                         ("bench", "writes"): sum(r["writes"] for r in reg.values() if r["write_class"] != "effect")}
        bench_writes = {("bench", "writes"): sum(r["writes"] for r in reg.values())}
        tp = c["served_by_target"]
        grants = {**by_direction("flash", tp.get("grants_flash", 0)), **by_direction("RAM", tp.get("grants_RAM", 0))}

        def pages(size):
            return {("flash", "reads"): tp.get("flash_aligned_reads", 0),
                    ("RAM", "reads"): tp.get("RAM_aligned_reads", 0),
                    ("RAM", "writes"): tp.get("RAM_aligned_writes", 0) - tp.get(f"RAM_marked_page_{size}", 0)}
        plans = {"grants": (grants, served_cost + slot, {}),
                 "pages_4k": (pages("4k"), served_cost + slot + entry, {}),
                 "pages_1k": (pages("1k"), served_cost + slot + entry, {}),
                 "registers": ({**pages("1k"), **bench_storage}, served_cost + slot + entry, {}),
                 "events": ({**pages("1k"), **bench_writes}, served_cost + slot + entry,
                            {("bench", "writes"): EVENT})}
        ideas = {"bound": {"window": outside, "generated": outside_gen, "served": a}}
        for idea, (served, cost, extra) in plans.items():
            removed = sum(k * (gen_path + rust_common + per_piece.get(key, 0)) for key, k in served.items())
            removed_gen = sum(served.values()) * gen_path
            added = sum(k * (cost + extra.get(key, 0)) for key, k in served.items())
            ideas[idea] = {"window": round(s["window"] - removed + added),
                           "generated": round(n["generated"] - removed_gen + added),
                           "served": round(sum(served.values()))}
        for idea in ideas.values():
            idea["forwardings"] = n["forwardings"]
            idea["estimate"] = estimate(idea["generated"], n["forwardings"])
            idea["rise"] = max(rise(idea["estimate"], base[b]["estimate"]), rise(idea["window"], window(base[b])))
            idea["window_rise"] = rise(idea["window"], window(base[b]))
            idea["estimate_rise"] = rise(idea["estimate"], base[b]["estimate"])
        result[b] = {
            "baseline": base_name, "base_window": window(base[b]), "base_estimate": base[b]["estimate"],
            "window": s["window"], "generated": n["generated"], "estimate": n["estimate"], "accesses": a,
            "per_access": s["access_cost"] / a, "unattributed_share": 100 * s["unattributed"] / s["access_cost"],
            "parts": {p: (gen_parts[p] + rust_parts[p]) / a for p in gen_parts},
            "gen_path": gen_path, "rust_common": rust_common, "target_per_piece": {f"{k[0]} {k[1]}": v for k, v
                                                                                  in per_piece.items()},
            "outside": outside, "outside_generated": outside_gen, "today_per_access": served_cost,
            "ideas": ideas,
        }
    today_only = {b: r for b, r in result.items() if r["baseline"] == "865aa8648"}
    rows = {idea: {"window": sum(r["ideas"][idea]["window"] for r in result.values()),
                   "estimate": sum(r["ideas"][idea]["estimate"] for r in result.values()),
                   "inside": sum(r["ideas"][idea]["rise"] <= LIMIT for r in result.values()),
                   "inside_today": sum(r["ideas"][idea]["rise"] <= LIMIT for r in today_only.values()),
                   "window_today": sum(r["ideas"][idea]["window"] for r in today_only.values()),
                   "estimate_today": sum(r["ideas"][idea]["estimate"] for r in today_only.values()),
                   "worst": max((r["ideas"][idea]["rise"], b) for b, r in result.items())}
            for idea in IDEAS}
    base_window = sum(r["base_window"] for r in result.values())
    base_estimate = sum(r["base_estimate"] for r in result.values())
    for i in IDEAS:
        rows[i]["base_window_today"] = sum(r["base_window"] for r in today_only.values())
        rows[i]["base_estimate_today"] = sum(r["base_estimate"] for r in today_only.values())
    ranking = sorted((i for i in IDEAS if i != "bound"), key=lambda i: rows[i]["window"])
    pathlib.Path(out).write_text(json.dumps({"benchmarks": result, "ideas": rows, "ranking": ranking,
                                             "base_window": base_window, "base_estimate": base_estimate,
                                             "tip_window": sum(r["window"] for r in result.values()),
                                             "mean_inline": mean_inline, "problems": problems}, indent=1) + "\n")
    print(f"baselines: window {base_window}, estimate {base_estimate}; tip window "
          f"{sum(r['window'] for r in result.values())}")
    for i in ["bound", *ranking]:
        r = rows[i]
        print(f"{i:<10} window {r['window']:>13} ({rise(r['window'], base_window):+7.2f} %) estimate "
              f"{r['estimate']:>12} ({rise(r['estimate'], base_estimate):+7.2f} %) inside 2 %: {r['inside']:>2} of "
              f"{len(result)}, worst {r['worst'][1]} {r['worst'][0]:+.1f} %; on today's {len(today_only)}: window "
              f"{rise(r['window_today'], r['base_window_today']):+.2f} %, estimate "
              f"{rise(r['estimate_today'], r['base_estimate_today']):+.2f} %, inside 2 % {r['inside_today']}")
        inside = [b for b, x in result.items() if x["ideas"][i]["rise"] <= LIMIT and b in today_only]
        print(f"{'':<10} inside 2 % of today's: {', '.join(inside) or 'none'}")
    shown = ("grants", "pages_4k", "pages_1k", "registers", "events", "bound")
    print("\n| Benchmark | Today, per access | Grants | Pages, 4 KB | Pages, 1 KB | Register descriptions | Events "
          "| Bound |\n|---|---:|---:|---:|---:|---:|---:|---:|")
    for b, x in result.items():
        print(f"| `{b}` | {x['today_per_access']:.2f} | "
              + " | ".join(f"{x['ideas'][i]['rise']:+.2f}" for i in shown) + " |")
    for p in problems:
        print(f"rank: {p}", file=sys.stderr)
    return 1 if problems else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
