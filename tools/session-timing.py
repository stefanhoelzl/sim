"""Time spent per agent kind, in tools, and in model generation, from the session's transcripts."""
import json, pathlib, sys, collections
from datetime import datetime

P = pathlib.Path(sys.argv[1])
START = datetime.fromisoformat(sys.argv[2])  # milestone start (UTC)


def ts(s):
    return datetime.fromisoformat(s.replace("Z", "+00:00"))


def entries(path):
    out = []
    for line in path.open():
        try:
            e = json.loads(line)
        except ValueError:
            continue
        if "timestamp" in e:
            out.append(e)
    return out


def analyze(es):
    """(wall seconds, bash seconds, other-tool seconds, model seconds)."""
    if not es:
        return 0, 0, 0, 0
    pending = {}
    bash = other = model = 0.0
    prev = None
    for e in es:
        t = ts(e["timestamp"])
        msg = e.get("message") or {}
        content = msg.get("content")
        if e.get("type") == "assistant" and prev is not None:
            gap = (t - prev).total_seconds()
            if 0 <= gap < 1800:
                model += gap
        if isinstance(content, list):
            for c in content:
                if c.get("type") == "tool_use":
                    pending[c["id"]] = (t, c.get("name"))
                elif c.get("type") == "tool_result" and c.get("tool_use_id") in pending:
                    t0, name = pending.pop(c["tool_use_id"])
                    d = (t - t0).total_seconds()
                    if name == "Bash":
                        bash += d
                    elif name not in ("Agent", "SendMessage"):
                        other += d
        prev = t
    wall = (ts(es[-1]["timestamp"]) - ts(es[0]["timestamp"])).total_seconds()
    return wall, bash, other, model


def kind(meta):
    t = meta.get("agentType", "")
    d = meta.get("description", "").lower()
    if t == "reviewer" or "review" in d or d.startswith("read "):
        return "review"
    if t == "feature-lead" or "feature lead" in d:
        return "feature lead"
    if t in ("test-writer",) or "test writer" in d:
        return "test writer"
    if t in ("implementer", "mechanical-helper") or "implement" in d or "fix" in d:
        return "implementer"
    if "measure" in d or "spike" in d or "map" in d:
        return "measure, spike, map"
    return "other"


sums = collections.defaultdict(lambda: [0, 0.0, 0.0, 0.0, 0.0])
for meta_path in (P / "subagents").glob("*.meta.json"):
    meta = json.loads(meta_path.read_text())
    es = entries(meta_path.with_name(meta_path.name.replace(".meta.json", ".jsonl")))
    if not es or ts(es[0]["timestamp"]) < START:
        continue
    k = kind(meta)
    w, b, o, m = analyze(es)
    s = sums[k]
    s[0] += 1; s[1] += w; s[2] += b; s[3] += o; s[4] += m

main = [e for e in entries(P.with_suffix(".jsonl")) if ts(e["timestamp"]) >= START]
w, b, o, m = analyze(main)
sums["lead (main session)"] = [1, w, b, o, m]

h = lambda s: f"{s / 3600:6.1f} h"
print(f"{'kind':22} {'agents':>6} {'wall':>9} {'bash':>9} {'other tools':>11} {'model':>9}")
tot = [0, 0, 0, 0, 0]
for k, s in sorted(sums.items(), key=lambda x: -x[1][1]):
    print(f"{k:22} {s[0]:6} {h(s[1])} {h(s[2])} {h(s[3]):>11} {h(s[4])}")
    if k != "lead (main session)":
        for i in range(5):
            tot[i] += s[i]
print(f"{'all subagents':22} {tot[0]:6} {h(tot[1])} {h(tot[2])} {h(tot[3]):>11} {h(tot[4])}")
