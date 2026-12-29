"""Host instructions a unit of dmabench's kernels on sim (specs/planned/dma/master-outputs.md, "How it's measured").

  uv run --no-project python -I specs/planned/dma/spikes/master-outputs/measure.py RUNNER OUT

From the root of a tree. RUNNER is the gate's runner, built by
`./x cargo build --release -p sim-model-bench --example profile` with the features of the speed check's gate data;
OUT a directory for the runs. The three kernels with a target come first. bench.measure_one checks each run's output
and leaves its callgrind.out in OUT."""
import concurrent.futures, pathlib, sys

sys.path[:0] = ["tools/bench", "tools/gate"]
import bench, build  # noqa: E402

# The units of a call (specs/planned/dma/dmabench-report.md, "A call of each kernel")
UNITS = {"periph": 1499, "message-irq": 8416 + 128, "message-poll": 3928, "copy": 8224, "ring-in": 1024 + 992,
         "ring-out": 8192 + 2048, "list": 2481, "2d-poll": 24960, "2d-irq": 13056, "head": 148}
runner, out = (pathlib.Path(a).resolve() for a in sys.argv[1:3])
elfs = build.elf_dir()


def one(kernel):
    n = bench.measure_one(runner, elfs / f"dmabench-{kernel}.elf", out)
    calls = build.DMABENCH[f"dmabench-{kernel}"][1]
    return kernel, n["generated"], sum(n.values()), UNITS[kernel] * calls


with concurrent.futures.ThreadPoolExecutor(3) as pool:
    for kernel, generated, window, units in pool.map(one, UNITS):
        print(f"{kernel:13} {window / units:8.1f} a unit  window {window}  generated {generated}")
