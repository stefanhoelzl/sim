#!/usr/bin/env -S uv run --no-project --script
"""guest.py RUNNERS ELF_DIR OUT VARIANT...: runs profile-<variant> on every ELF of ELF_DIR (the gate's build) and prints,
per benchmark, the whole run's and the window's guest cycles, the stops, the exit status, and r0 (the self-check: 1),
with the variants that differ from the first."""
import pathlib, subprocess, sys

runners, elfs, out, variants = pathlib.Path(sys.argv[1]), pathlib.Path(sys.argv[2]), pathlib.Path(sys.argv[3]), sys.argv[4:]
out.mkdir(parents=True, exist_ok=True)
rows, differ = [], []
for elf in sorted(elfs.glob("*.elf")):
    seen = {}
    for v in variants:
        d = out / v / elf.stem
        d.mkdir(parents=True, exist_ok=True)
        r = subprocess.run([runners / f"profile-{v}", elf, "map"], cwd=d, stdin=subprocess.DEVNULL, capture_output=True,
                           text=True, timeout=600)
        cycles = (d / "map").read_text().splitlines()[0] if (d / "map").exists() else "none"
        r0 = int.from_bytes((d / "r0.bin").read_bytes(), "little") if (d / "r0.bin").exists() else None
        stops = r.stdout.strip().splitlines()[-1] if r.stdout.strip() else ""
        seen[v] = (cycles, stops, r.returncode, r0)
        rows.append(f"{elf.stem:15} {v:6} {cycles} | {stops} | exit {r.returncode} | r0 {r0}")
        print(rows[-1], flush=True)
    first = seen[variants[0]]
    differ += [(elf.stem, v) for v in variants if seen[v][:2] != first[:2] or seen[v][3] != first[3]]
print("differ from", variants[0], ":", differ or "none")
