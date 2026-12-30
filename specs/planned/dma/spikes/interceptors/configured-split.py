"""split.py TAG[,TAG...] [PREFIX...]: generated and Rust host instructions of each benchmark's window (tools/bench/bench.py's
measure_one), percent of each against the first TAG's window."""
import concurrent.futures, json, pathlib, sys
sys.dont_write_bytecode = True
root = pathlib.Path(__file__).resolve().parents[2]; here = pathlib.Path(__file__).resolve().parent
sys.path[:0] = [str(root/"tools/bench"), str(root/"tools/gate"), str(root/"tools")]
import bench, build, common
if __name__ == "__main__":
    tags, prefixes = sys.argv[1].split(","), tuple(sys.argv[2:])
    names = [b for b in common.BENCHMARKS if b.startswith(prefixes) and b not in ("sigbench", "dmabench", "membench-arrays")]
    with concurrent.futures.ProcessPoolExecutor(4) as pool:
        got = {(t, b): pool.submit(bench.measure_one, here/"bin"/t, build.elf_dir()/f"{b}.elf", here/"split"/t) for b in names for t in tags}
        print(f"{'benchmark':30}{tags[0]:>14}" + "".join(f"{t+' gen':>12}{t+' rust':>12}" for t in tags[1:]), flush=True)
        for b in names:
            r = [got[t, b].result() for t in tags]; w = sum(r[0].values())
            print(f"{b:30}{w:14}" + "".join(f"{100*(x[k]-r[0][k])/w:+11.2f}%" for x in r[1:] for k in ("generated", "rust")), flush=True)
