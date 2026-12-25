"""Host instructions of the window as `./x bench` counts them (bench.measure_one), in a tree's root:

  uv run --no-project python -I count.py ROOT OUT EXPECTED A_ELFS ELFS RUNNERS VARIANTS BENCHMARK...

RUNNERS holds profile-<v>, the example `profile` of each variant's tree; variant a runs A_ELFS, today's ELFs, the others
ELFS, with the kernels of kernels.patch, against EXPECTED, membench's expected.txt without its polls lines."""
import concurrent.futures, pathlib, sys

sys.dont_write_bytecode = True
root, out, expected, a_elfs, elfs, runners = map(pathlib.Path, sys.argv[1:7])
variants, benchmarks = sys.argv[7], sys.argv[8:]
sys.path.insert(0, str(root / "tools/bench"))
import bench, build, common  # noqa: E402,F401

today, counts = common.MEMBENCH_EXPECTED, {}
with concurrent.futures.ThreadPoolExecutor(12) as pool:
    for v in variants:
        common.MEMBENCH_EXPECTED = today if v == "a" else expected
        run = lambda b: bench.measure_one(runners / f"profile-{v}", (a_elfs if v == "a" else elfs) / f"{b}.elf", out / v)
        counts[v] = dict(zip(benchmarks, pool.map(run, benchmarks)))
for b in benchmarks:
    base = sum(counts["a"][b].values())
    print(f"{b:30} a {base}", *(f"{v} {sum(counts[v][b].values())} {100 * (sum(counts[v][b].values()) / base - 1):+.1f}%"
                                for v in variants[1:]))
