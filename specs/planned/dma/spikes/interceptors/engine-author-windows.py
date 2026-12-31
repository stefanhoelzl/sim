"""windows.py TAG[,TAG...] [BENCHMARK...]: the window's host instructions, generated and Rust (`./x bench`'s own count), of the runners
bin/TAG beside this file's copy in target/spike, on each benchmark (every one without names), and the change against the first tag.
A tag measured before comes from its json; the runner's own change makes it new. Also whether the block maps' code is the same length."""
import concurrent.futures, hashlib, json, os, pathlib, sys
sys.dont_write_bytecode = True
root = next(p for p in pathlib.Path(__file__).resolve().parents if (p / "x").is_file()); here = root / "target/spike"
sys.path[:0] = [str(root / "tools/bench"), str(root / "tools/gate"), str(root / "tools")]
import bench, build
def count(tag, names, elfs):
    runner = here / "bin" / tag; file = here / "json" / f"{tag}.json"; file.parent.mkdir(exist_ok=True)
    digest = hashlib.sha256(runner.read_bytes()).hexdigest()
    held = json.loads(file.read_text()) if file.exists() else {}
    held = held if held.get("runner") == digest else {"runner": digest, "of": {}}
    missing = [n for n in names if n not in held["of"]]
    with concurrent.futures.ThreadPoolExecutor(int(os.environ.get("JOBS", 8))) as pool:
        for n, got in zip(missing, pool.map(lambda n: bench.measure_one(runner, elfs / f"{n}.elf", here / "cg" / tag), missing)):
            held["of"][n] = got
    file.write_text(json.dumps(held)); return held["of"]
if __name__ == "__main__":
    tags, names = sys.argv[1].split(","), sys.argv[2:] or bench.BENCHMARKS
    elfs = build.elf_dir(); got = {t: count(t, names, elfs) for t in tags}
    window = lambda n: n["generated"] + n["rust"]
    print(f"{'benchmark':30}{tags[0]:>13}" + "".join(f"{t:>12}" for t in tags[1:]))
    worst = {t: (0, "") for t in tags[1:]}
    for n in names:
        b = window(got[tags[0]][n]); row = f"{n:30}{b:>13}"
        for t in tags[1:]:
            d = 100 * (window(got[t][n]) / b - 1); worst[t] = max(worst[t], (d, n))
            row += f"{d:>+10.2f} %" + ("" if got[t][n]["generated"] == got[tags[0]][n]["generated"] else "g")
        print(row)
    for t, (d, n) in worst.items(): print(f"worst {t}: {d:+.2f} % {n}")
