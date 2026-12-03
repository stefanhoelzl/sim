"""hot.py DIR: the ceiling's hot sets from today's run at shift 0 (DIR/<bench>/today_0.json, cg.py's per-block numbers
by guest pc): DIR/<bench>/hot-all.txt, every block that ran in the window, and hot-99.txt, the fewest blocks that hold
99 % of the window's generated instructions; the guest pcs in hex, one a line."""
import json, pathlib, sys

d = pathlib.Path(sys.argv[1])
for b in sorted(p for p in d.iterdir() if (p / "today_0.json").exists()):
    blocks = json.loads((b / "today_0.json").read_text())["blocks"]
    ran = sorted(((v["ir"], pc) for pc, v in blocks.items() if v["ir"]), reverse=True)
    total, run, top = sum(n for n, _ in ran), 0, []
    for n, pc in ran:
        if run >= 0.99 * total:
            break
        top.append(pc)
        run += n
    (b / "hot-all.txt").write_text("".join(pc + "\n" for _, pc in ran))
    (b / "hot-99.txt").write_text("".join(pc + "\n" for pc in top))
    print(f"{b.name} blocks in the map {len(blocks)}, ran {len(ran)}, 99 % {len(top)}")
