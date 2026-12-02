"""analyze.py locality A B | sizes ROOT... | disagreements LOG...: the spike's numbers from scratch roots and gen's logs."""
import collections, glob, json, os, re, sys, zlib


def files(root):
    for f in sorted(glob.glob(root + "/thumb/*.json")):
        if not os.path.basename(f).startswith(("fp_", "stkof")):
            yield f


def load(root):
    out = {}
    for f in files(root):
        for line in open(f):
            if line.startswith('{"name"'):
                line = line.rstrip().rstrip(",")
                out[json.loads(line)["name"]] = line
    return out


def locality(a, b):
    old, new = load(a), load(b)
    gone = [k for k in old if k not in new]
    added = [k for k in new if k not in old]
    changed = [k for k in old if k in new and old[k] != new[k]]
    print(f"{os.path.basename(b)}: of {len(old)}: gone {len(gone)}, new {len(added)}, changed {len(changed)}, "
          f"the same {len(old) - len(gone) - len(changed)}")
    by = collections.Counter(" ".join(k.split(" ")[0].split("/")) for k in gone + added + changed)
    print("  encodings touched:", len(by), by.most_common(4))
    kind = lambda l: dict(collections.Counter("replacement" if "+" in k else "other" for k in l))
    print("  gone", kind(gone), "new", kind(added), "changed", kind(changed))


def sizes(roots):
    for root in roots:
        n, js, dense = 0, [], []
        for f in files(root):
            text = open(f).read()
            js.append(text)
            lines = []
            for v in json.loads(text)["tests"]:
                n += 1
                lines.append(line_a(v))
            dense.append("\n".join(lines))
        for name, texts in (("JSON", js), ("A", dense)):
            b = "\n".join(texts).encode()
            print(os.path.basename(root), n, name, f"{len(b) / 1e6:.2f} MB, {len(b) // n} B a vector, zlib -9 "
                  f"{len(zlib.compress(b, 9)) / 1e6:.2f} MB", flush=True)


def line_a(v):
    """dense.py's line, with the row's name in place of an index."""
    i, o = v["initial"], v["outcome"]
    key = ["xpsr", "msp", "psp", "primask", "faultmask", "basepri", "control"]
    block = lambda b: f"{b['addr']:x}:{b['data']} "
    ini = " ".join("%x" % r for r in i["regs"]) + "|" + " ".join("%x" % i.get(k, 0) for k in key)
    mem = "".join(map(block, i.get("mem", [])))
    ex = i.get("exclusive")
    ex = f"{ex['addr']:x}:{ex['size']}" if ex else ""
    if "final" in o:
        q, ch = o["final"], []
        ch += [f"r{r}={q['regs'][r]:x}" for r in range(15) if q["regs"][r] != i["regs"][r]]
        if q["regs"][15] != i["regs"][15] + len(v["insn"].replace(" ", "")) // 2:
            ch.append(f"pc={q['regs'][15]:x}")
        ch += [f"{k}={q.get(k, 0):x}" for k in key if q.get(k) != i.get(k)]
        if q.get("writes"):
            ch.append("w=" + "".join(map(block, q["writes"])))
        out = " ".join(ch)
    else:
        out = json.dumps(o)
    extra = json.dumps(v["ruled"]) if "ruled" in v else ""
    return "|".join([v["encoding"], v["name"].split(" ", 1)[1], v["insn"].replace(" ", ""), ini, mem, ex, out, extra])


def disagreements(logs):
    for log in logs:
        cls, pend, by, lost, unexpected = None, [], collections.Counter(), collections.Counter(), collections.Counter()
        retries = rows = again = 0
        for line in open(log):
            m = re.match(r"gen (\S+): ", line)
            if m:
                cls = m.group(1)
            m = re.match(r"unexpected disagree (\S+) ([0-9a-f ]+?) (r\d|xpsr|msp|psp|control|writes|prim|fault|basepri|final|[A-Z;]|;)(.*)", line)
            if m:
                what = re.sub(r" [0-9a-f]+( [0-9a-f]+)?", "", (m.group(3) + m.group(4)).split(";")[0])
                by[cls, what] += 1
            m = re.match(r"unexpected lost (\S+) .*: (.*)", line)
            if m:
                lost[re.sub(r"\d+ ", "", m.group(2))] += 1
            m = re.match(r"unexpected unexpected-outcome (\S+) .*not (\S+)", line)
            if m:
                unexpected[cls, m.group(2)] += 1
            m = re.search(r"unexpected plan .* rows (\d+) vectors \d+ retries (\d+)", line)
            if m:
                rows += int(m.group(1))
                retries += int(m.group(2))
            m = re.search(r"unexpected again .*: (\d+) rows", line)
            if m:
                again += int(m.group(1))
        print(os.path.basename(log), "rows", rows, "retries", retries, "again", again)
        print("  lost", dict(lost))
        print("  unexpected", dict(unexpected))
        per = collections.defaultdict(list)
        for (c, w), n in by.items():
            per[w].append((n, c))
        for w, l in sorted(per.items(), key=lambda x: -sum(n for n, _ in x[1])):
            print("  disagree", sum(n for n, _ in l), w[:60], "in", len(l), "classes:", sorted(l, reverse=True)[:5])


{"locality": lambda a: locality(*a), "sizes": sizes, "disagreements": disagreements}[sys.argv[1]](sys.argv[2:])
