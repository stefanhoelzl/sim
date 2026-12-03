"""The fast path's baseline (specs/planned/memory-access/README.md, "Goal"): the numbers of main's translator on the
tip's ELFs that it runs: the 20 benchmarks, membench-system, membench-arrays, and their kernels.

  uv run --no-project python -I baseline.py MAIN RUNNER OUT NUMBERS

MAIN is main's tree, RUNNER its examples/profile (release, as `./x bench` builds it), OUT the directory of the runs, and
NUMBERS the file written, in bench/numbers.toml's form. The measuring code is this tree's counts.py, which must be
MAIN's byte for byte; this tree's common.verdict checks each run, membench's expected lines included. Each of the 20
must equal MAIN's bench/numbers.toml, its names through common.renamed, as must its ELFs and tools. CARGO_BUILD_JOBS
runs at once."""
import concurrent.futures, pathlib, sys, tomllib

sys.dont_write_bytecode = True
ROOT = pathlib.Path(__file__).resolve().parents[4]
sys.path[:0] = [str(ROOT / "tools/bench"), str(ROOT / "tools/gate")]
import bench  # noqa: E402
import build  # noqa: E402
import common  # noqa: E402
import counts  # noqa: E402


def main(argv):
    tree, runner, out, path = (pathlib.Path(a).resolve() for a in argv)
    if common.sha256(tree / "tools/bench/counts.py") != common.sha256(counts.__file__):
        sys.exit("baseline: main's counts.py is another")
    elfs = build.elf_dir()
    names = ["coremark", *build.EMBENCH_KERNELS, *build.MEMBENCH]
    with concurrent.futures.ProcessPoolExecutor(counts.jobs()) as pool:
        runs = {b: pool.submit(counts.measure, runner, elfs / f"{b}.elf", out) for b in names}
        measured = {b: r.result() for b, r in runs.items()}
    tools, hashes = counts.tools(), {b: common.elf_hash(elfs / f"{b}.elf") for b in names}
    path.write_text(bench.text({"tools": tools, "weights": bench.WEIGHTS, "elfs": hashes, "benchmarks": measured}))
    file = tomllib.loads((tree / "bench/numbers.toml").read_text())
    held = {common.renamed(b): n for b, n in file["benchmarks"].items()}
    wrong = [b for b in held if measured[b] != held[b]]
    wrong += [f"{common.renamed(b)}'s ELF" for b, h in file["elfs"].items() if hashes[common.renamed(b)] != h]
    wrong += [t for t in file["tools"] if file["tools"][t] != tools[t]]
    print(f"{len(measured)} benchmarks; {len(held)} of main's file compared, {len(wrong)} differ {wrong}")
    return 1 if wrong else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
