"""The differential run of feature 3c: `uv run --no-project python -I specs/planned/dma/spikes/bench-board/run.py`
builds differential.c with the C models of 0f777c49b (from git) and with this checkout's bench board below
target/scratch/differential, checks 2 000 000 accesses at each rate of the rates' table and at 1 to 1, and times both."""
import pathlib, subprocess, sys, tomllib

HERE = pathlib.Path(__file__).resolve().parent
ROOT = HERE.parents[4]
sys.path.insert(0, str(ROOT / "tools"))
from tool import qemu  # noqa: E402

BEFORE, PERIPHERALS = "0f777c49b", "tools/bench/peripherals"
OUT = ROOT / "target/scratch/differential"
OUT.mkdir(parents=True, exist_ok=True)
for name in ("bench_peripherals.c", "bench_peripherals.h", "sig_peripherals.c", "sig_peripherals.h"):
    (OUT / name).write_bytes(subprocess.run(["git", "show", f"{BEFORE}:{PERIPHERALS}/{name}"], cwd=ROOT, check=True,
                                            stdout=subprocess.PIPE, timeout=60).stdout)
exe = OUT / "differential"
subprocess.run(["cc", "-O2", "-std=gnu11", "-Wall", "-Wextra", "-Werror", f"-I{OUT}", f"-I{qemu.PERIPHERALS}",
                HERE / "differential.c", OUT / "bench_peripherals.c", OUT / "sig_peripherals.c",
                *qemu.sources(), "-o", exe], check=True, timeout=120)
rates = tomllib.loads(next(p for p in (ROOT / "bench/rates.toml", ROOT / "bench/sigbench-rates.toml")
                           if p.exists()).read_text())
for cycles, instructions in [(1, 1), *((e["cycles"], e["instructions"]) for e in rates.values())]:
    subprocess.run([exe, "check", "2000000", str(cycles), str(instructions)], check=True, timeout=600)
subprocess.run([exe, "time", "2000000", "7", "4"], check=True, timeout=600)
