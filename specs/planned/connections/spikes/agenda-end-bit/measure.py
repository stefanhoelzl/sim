"""One-off: the numbers of bench.measure_one for RUNNER on each ELF, into OUT (the spike's measurements)."""
import pathlib
import sys

root = pathlib.Path(__file__).resolve().parents[5]
sys.path.insert(0, str(root / "tools/bench"))
sys.path.insert(0, str(root / "tools/gate"))
import bench  # noqa: E402

runner, out = pathlib.Path(sys.argv[1]), pathlib.Path(sys.argv[2])
for elf in sys.argv[3:]:
    numbers = bench.measure_one(runner, pathlib.Path(elf), out)
    print(f"{pathlib.Path(elf).stem} generated {numbers['generated']} rust {numbers['rust']}", flush=True)
