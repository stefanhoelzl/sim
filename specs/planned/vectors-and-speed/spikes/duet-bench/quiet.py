"""The duet spike's second study: unguarded, on a quiet machine; one after another, pairs, and all four, interleaved.

  quiet.py sizes WORK DATA              WORK/sizes.json from DATA's (out/) idle-sibling one-after-another runs; no run
  quiet.py plan                         the groups of the six rounds, no run
  quiet.py estimate DATA                the machine time from DATA's records, no run
  quiet.py run WORK OUT.jsonl [DESIGN..] builds the ELFs, then the six rounds (fixed) of the designs (all)
  quiet.py report OUT.jsonl             the tables

A group whose pinned CPU's SMT sibling was over MARK busy in the window is marked and repeated at most twice; every
attempt is kept. The tables use the first unmarked attempt, else the last one that ran (marked)."""
import json, os, pathlib, signal, statistics as st, sys, time
from collections import Counter, defaultdict

sys.dont_write_bytecode = True
sys.path.insert(0, str(pathlib.Path(__file__).parent))

BENCHMARKS = ["coremark", "st", "nsichneu", "aha-mont64"]
RIVALS = ["qemu", "renode", "unicorn"]
ROUNDS, HALF, MARK, ATTEMPTS, TARGET_S, TIMEOUT = 6, 3, .60, 3, 1.0, 60
DESIGNS = ["seq", "pair", "four"]


def plan(rnd, index):
    """[(design, names, core indices)] of one benchmark (INDEX) in round RND. The A/A all-four is us, us, and two of
    the three rivals; each rival is left out once per half. A pair swaps its two cores every step and changes the couple
    every two; the designs' order rotates."""
    k = rnd + index
    couple = [0, 1] if (k // 2) % 2 == 0 else [2, 3]
    couple = couple[::-1] if k % 2 else couple
    names = ["sim", "simb", *RIVALS]
    names = names[k % 5:] + names[:k % 5]
    two = [r for r in RIVALS if r != RIVALS[rnd % 3]]
    groups = {"seq": [([n], [k % 4]) for n in names],
              "pair": [(["sim", x], couple) for x in ["simb", *RIVALS]],
              "four": [(g, [(i + k) % 4 for i in range(4)]) for g in (["sim", *RIVALS], ["sim", "simb", *two])]}
    order = DESIGNS[k % 3:] + DESIGNS[:k % 3]
    return [(d, g, c) for d in order for g, c in groups[d]]


def sizes(work, data):
    """Sizes for windows of TARGET_S, from the runs with an idle sibling (as-is and fresh, one after another)."""
    t = defaultdict(list)
    for f in ("asis", "fresh"):
        for r in map(json.loads, open(data / f"{f}.jsonl")):
            if r["design"] == "seq":
                for n, s in r["sims"].items():
                    if s["sibling_busy"] < .1 and n in ("sim", *RIVALS):
                        t[f"{n}/{r['benchmark']}"].append(s["per_iter"])
    out = {k: max(1, round(TARGET_S / st.median(v))) for k, v in sorted(t.items())}
    work.mkdir(parents=True, exist_ok=True)
    (work / "sizes.json").write_text(json.dumps(out, indent=1) + "\n")
    print(out)


def estimate(data):
    """The seconds between records of each kind of group in fresh.jsonl (the next group's whole time), and the share
    of its groups a 15 % mark would have repeated."""
    recs = [json.loads(line) for line in open(data / "fresh.jsonl")]
    sec, hit = defaultdict(list), defaultdict(list)
    for a, b in zip(recs, recs[1:]):
        key = (b["design"], "AA" if "simb" in b["sims"] and b["design"] == "four" else b["group"])
        if b["round"] == a["round"] and b["benchmark"] == a["benchmark"]:
            sec[key].append(b["t"] - a["t"])
        hit[b["design"]].append(max(s["sibling_busy"] for s in b["sims"].values()) > MARK)
    count = defaultdict(int)
    for rnd in range(ROUNDS):
        for i in range(len(BENCHMARKS)):
            for d, g, _ in plan(rnd, i):
                count[d, "AA" if d == "four" and "simb" in g else "+".join(g)] += 1
    base = {d: sum(n * st.mean(sec[k]) for k, n in count.items() if k[0] == d) for d in DESIGNS}
    print("groups", sum(count.values()), {"/".join(k): n for k, n in count.items()})
    print("minutes without repeats", {d: round(v / 60, 1) for d, v in base.items()}, round(sum(base.values()) / 60, 1))
    print("share a 15 % mark hits (fresh, not quiet)", {d: round(st.mean(v), 2) for d, v in hit.items()})
    worst = sum(v * ATTEMPTS for v in base.values()) / 60
    rep = sum(v * (1 + st.mean(hit[d]) + st.mean(hit[d]) ** 2) for d, v in base.items()) / 60
    print(f"minutes with repeats at that share {rep:.1f}; every group three times {worst:.1f}")


def run(work, path, *designs):
    import duet
    os.sched_setaffinity(0, duet.OTHER)
    signal.signal(signal.SIGTERM, lambda *_: sys.exit(143))
    table = json.loads((work / "sizes.json").read_text())
    size = {(n, b): duet.size_of(table, n, b) for b in BENCHMARKS for n in ("sim", "simb", *RIVALS)}
    for (n, b), s in size.items():
        duet.elf(work, duet.ADAPTERS[n].TARGET, b, s)
    t0 = time.monotonic()
    with open(path, "x") as f:  # never appended to: one study, one file
        print(f"cpus {duet.CPUS}, load1 {os.getloadavg()[0]:.1f}, busy CPUs {duet.machine_load():.1f}", flush=True)
        for rnd in range(ROUNDS):
            for i, b in enumerate(BENCHMARKS):
                for d, names, cores in plan(rnd, i):
                    if designs and d not in map(str, designs):
                        continue
                    specs = [(n, b, size[n, b], [duet.CPUS[c]]) for n, c in zip(names, cores)]
                    for attempt in range(1, ATTEMPTS + 1):
                        t = time.monotonic()
                        record = {"design": d, "group": "+".join(names), "benchmark": b, "round": rnd, "attempt": attempt}
                        try:
                            r = duet.group(work, specs, TIMEOUT)
                            record.update(r, marked=any(s["sibling_busy"] > MARK for s in r["sims"].values()))
                        except (RuntimeError, OSError) as e:  # kept as a marked attempt without times
                            record.update(failed=str(e)[:300], marked=True)
                            print("failed:", record["group"], b, str(e)[:300], flush=True)
                        record["seconds"] = time.monotonic() - t
                        f.write(json.dumps(record) + "\n")
                        f.flush()
                        if not record["marked"]:
                            break
            print(f"round {rnd} done, {(time.monotonic() - t0) / 60:.1f} min, load1 {os.getloadavg()[0]:.1f}", flush=True)


def used(recs, first_only=False):
    """One record per group: the first unmarked attempt, else the last one that ran (FIRST_ONLY: the first attempt)."""
    by = defaultdict(list)
    for r in recs:
        if "sims" in r:
            by[r["design"], r["group"], r["benchmark"], r["round"]].append(r)
    return [a[0] if first_only else next((x for x in a if not x["marked"]), a[-1]) for a in by.values()]


def ratios(recs):
    """{(design, benchmark, x): {round: x's time per iteration over sim's}}; seq pairs a round's runs on one CPU."""
    out, seq = defaultdict(dict), defaultdict(dict)
    for r in recs:
        s, b = r["sims"], r["benchmark"]
        if r["design"] == "seq":
            seq[b, r["round"]].update(s)
        else:
            for x in s:
                if x != "sim" and not (r["design"] == "four" and "simb" in s and x != "simb"):
                    out[r["design"], b, x][r["round"]] = s[x]["per_iter"] / s["sim"]["per_iter"]
    for (b, rnd), s in seq.items():
        for x in s:
            if x != "sim" and "sim" in s:
                out["seq", b, x][rnd] = s[x]["per_iter"] / s["sim"]["per_iter"]
    return out


def apart(a, b):
    return (max(a, b) / min(a, b) - 1) * 100


def half(v, k):
    return [q for r, q in v.items() if r // HALF == k]


def report(path):
    recs = [json.loads(line) for line in open(path)]
    good = used(recs)
    print("attempts:", dict(Counter(r["design"] for r in recs)), "marked:",
          dict(Counter(r["design"] for r in recs if r["marked"])), "failed:", sum("failed" in r for r in recs))
    print("groups still marked after the repeats (they are in the tables):",
          [(r["design"], r["group"], r["benchmark"], r["round"]) for r in good if r["marked"]])
    for d in DESIGNS:
        sel = [r for r in good if r["design"] == d]
        o, c = [r["other_busy"] for r in sel], [r["temp_c"] for r in sel if r["temp_c"]]
        sib = [s["sibling_busy"] for r in sel for s in r["sims"].values()]
        print(f"{d:5} other CPUs busy (CPUs) median {st.median(o):.2f} max {max(o):.2f}; sibling busy median "
              f"{st.median(sib):.2f} max {max(sib):.2f}; CPU temperature C median {st.median(c or [0]):.0f} max {max(c or [0]):.0f}")
    R, first = ratios(good), ratios(used(recs, True))
    print("\nratio median of 6 (min..max), the halves' medians and their difference | first attempts only")
    diffs = defaultdict(list)
    for x in ["simb", *RIVALS]:
        for d in DESIGNS:
            for b in BENCHMARKS:
                v = R.get((d, b, x), {})
                if not (half(v, 0) and half(v, 1)):
                    print(f"{x:8}{d:5}{b:12} incomplete, rounds {sorted(v)}")
                    continue
                m = [st.median(half(v, k)) for k in (0, 1)]
                diffs[x, d].append(apart(*m))
                w = first.get((d, b, x), {})
                print(f"{x:8}{d:5}{b:12} {st.median(v.values()):7.3f} ({min(v.values()):.3f}..{max(v.values()):.3f})  "
                      f"{m[0]:.3f} {m[1]:.3f} {apart(*m):5.1f} % | {st.median(w.values()) if w else float('nan'):.3f}")
    print("\n3 rounds against 3 rounds: mean and worst difference, and the halves' geomean over the benchmarks")
    for (x, d), v in diffs.items():
        line = f"{x:8}{d:5} mean {st.mean(v):4.1f} worst {max(v):4.1f} % ({len(v)} benchmarks)"
        if len(v) == len(BENCHMARKS):
            g = [st.geometric_mean([st.median(half(R[d, b, x], k)) for b in BENCHMARKS]) for k in (0, 1)]
            line += f"; geomean {g[0]:.3f} {g[1]:.3f} {apart(*g):.1f} %"
        print(line)
    print("\ntime per iteration against alone (median of pair and four over the median of seq; the cores differ)")
    t = defaultdict(list)
    for r in good:
        for x, s in r["sims"].items():
            if x != "simb" and "simb" not in r["sims"]:
                t[r["design"], x, r["benchmark"]].append(s["per_iter"])
    for x in ["sim", *RIVALS]:
        print(f"{x:8}", ", ".join(f"{b} pair {st.median(t['pair', x, b]) / st.median(t['seq', x, b]):.2f} four "
                                  f"{st.median(t['four', x, b]) / st.median(t['seq', x, b]):.2f}" for b in BENCHMARKS
                                  if all(t[d, x, b] for d in DESIGNS)))
    print("\noverlap (first end over own window), median and minimum; clock at the window's end, GHz, median")
    for d in DESIGNS:
        for x in ["sim", *RIVALS]:
            sel = [r["sims"][x] for r in good if r["design"] == d and x in r["sims"]]
            c = [s["clock_khz"] for s in sel if s["clock_khz"]]
            if sel:
                o = [s["overlap"] for s in sel]
                print(f"{d:5}{x:8} {st.median(o):.2f} {min(o):.2f}  {st.median(c) / 1e6 if c else float('nan'):.2f}")
    print("\nmachine time: seconds a group with its repeats, and all 20 benchmarks with A/A, 3 and 6 rounds")
    each = Counter(d for d, _, _ in plan(0, 0))
    for d in DESIGNS:
        sel = [r for r in recs if r["design"] == d]
        per = sum(r["seconds"] for r in sel) / len({(r["group"], r["benchmark"], r["round"]) for r in sel})
        print(f"{d:5} {per:.2f} s, {each[d]} groups a benchmark and round: {per * each[d] * 60 / 60:.0f} min, "
              f"{per * each[d] * 120 / 60:.0f} min")


def main(a):
    if a[0] == "plan":
        for rnd in range(ROUNDS):
            for i, b in enumerate(BENCHMARKS):
                print(rnd, b, [(d, "+".join(g), c) for d, g, c in plan(rnd, i)])
        return
    paths = [pathlib.Path(p) for p in a[1:]]
    {"sizes": sizes, "estimate": estimate, "run": run, "report": report}[a[0]](*paths)


if __name__ == "__main__":
    main(sys.argv[1:])
