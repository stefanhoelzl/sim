"""The duet spike's first look: is a window linear in its size, does CoreMark's crcfinal agree, and how Renode's and
QEMU's windows move with 1 CPU, the 2 SMT siblings of a core, or 2 cores. firstlook.py WORK"""
import json, pathlib, statistics, sys

sys.path.insert(0, str(pathlib.Path(__file__).parent))
import duet

work = pathlib.Path(sys.argv[1])
sizes = json.loads((work / "sizes.json").read_text())
for b in ["coremark", "st", "nsichneu", "aha-mont64"]:
    row = []
    for n in ["sim", "qemu", "renode", "unicorn"]:
        size = sizes[f"{n}/{b}"]
        duet.group(work, [("sim", b, size, [duet.CPUS[0]])])
        out = (work / "run/sim/stdout.txt").read_text()
        row.append(f"{size}: {int(out.split()[1]) / size:.1f}")
    print(b, "sim's guest cycles per size unit at each simulator's size:", row, flush=True)
for n in ["sim", "qemu", "renode", "unicorn"]:
    size = sizes[f"{n}/coremark"]
    crcs = []
    for m in ["sim", n]:
        duet.group(work, [(m, "coremark", size, [duet.CPUS[0]])])
        crcs.append([line for line in (work / f"run/{m}/out.bin").read_text().splitlines() if "crc" in line])
    print("crc lines equal", n, size, crcs[0] == crcs[1], flush=True)
sib = sorted(duet.core.thread_siblings(duet.CPUS[0]))
for n in ["qemu", "renode"]:
    for b in ["coremark", "nsichneu"]:
        for name, cpus in {"1 cpu": sib[:1], "siblings": sib, "2 cores": duet.CPUS[:2]}.items():
            r = [duet.group(work, [(n, b, sizes[f"{n}/{b}"], cpus)])["sims"][n] for _ in range(4)]
            print(n, b, name, "wall", [f"{x['wall_s']:.2f}" for x in r], "cpu share", [f"{x['cpu_share']:.2f}" for x in r],
                  "start", f"{statistics.median(x['start_s'] for x in r):.2f}", flush=True)
