"""User time of whole runs, pinned to one CPU and interleaved, the order turned around each round, the first round left out:

  uv run --no-project python -I wall.py RUNNERS A_ELFS ELFS VARIANTS ROUNDS CPU BENCHMARK...

as count.py's, the ELFs of a hundred times the gate build's calls. Median, lowest, and highest, in seconds."""
import pathlib, resource, statistics, subprocess, sys

runners, a_elfs, elfs = map(pathlib.Path, sys.argv[1:4])
variants, rounds, cpu, benchmarks = sys.argv[4], int(sys.argv[5]), sys.argv[6], sys.argv[7:]
load = lambda: " ".join(open("/proc/loadavg").read().split()[:3])
print("load", load())
for b in benchmarks:
    times = {v: [] for v in variants}
    for k in range(rounds + 1):
        for v in variants if k % 2 else variants[::-1]:
            before = resource.getrusage(resource.RUSAGE_CHILDREN).ru_utime
            subprocess.run(["taskset", "-c", cpu, runners / f"profile-{v}", (a_elfs if v == "a" else elfs) / f"{b}.elf", "map"],
                           env={}, stdout=subprocess.DEVNULL, check=True, cwd=runners)
            if k:
                times[v].append(resource.getrusage(resource.RUSAGE_CHILDREN).ru_utime - before)
    base = statistics.median(times["a"])
    print(f"{b:30}", *(f"{v} {statistics.median(t):.3f} [{min(t):.3f}, {max(t):.3f}] {100 * (statistics.median(t) / base - 1):+.0f}%"
                       for v, t in times.items()))
print("load", load())
