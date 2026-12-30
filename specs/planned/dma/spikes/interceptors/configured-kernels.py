"""cg.py TAG[,TAG...] ELF...: the window's host instructions (callgrind, `./x bench`'s flags) of bin/TAG on each ELF, 4 at once, and the
runner's own lines on stderr/stdout that begin with `spike`."""
import concurrent.futures, pathlib, re, subprocess, sys
sys.dont_write_bytecode = True
root = pathlib.Path(__file__).resolve().parents[2]; here = pathlib.Path(__file__).resolve().parent
sys.path[:0] = [str(root/"tools/bench"), str(root/"tools/gate"), str(root/"tools")]
import build
elfs = build.elf_dir()
def one(tag, elf):
    d = here/"cg"/tag/elf; d.mkdir(parents=True, exist_ok=True)
    r = subprocess.run(["valgrind", "-q", "--tool=callgrind", "--smc-check=all", "--toggle-collect=*profile::window*", f"--callgrind-out-file={d}/cg", here/"bin"/tag, elfs/f"{elf}.elf", d/"map"], capture_output=True, text=True, env={}, cwd=d, timeout=900)
    (d/"log").write_text(r.stdout + r.stderr)
    n = int(re.search(r"^(?:totals|summary): (\d+)", (d/"cg").read_text(), re.M)[1])
    return n, r.returncode, [l for l in (r.stdout + r.stderr).splitlines() if "spike" in l]
tags = sys.argv[1].split(",")
with concurrent.futures.ThreadPoolExecutor(4) as pool:
    got = {(t, e): pool.submit(one, t, e) for t in tags for e in sys.argv[2:]}
    for e in sys.argv[2:]:
        r = [got[t, e].result() for t in tags]
        print(f"{e:24}" + "".join(f"{x[0]:>14}" for x in r) + "".join(f"{100*(x[0]/r[0][0]-1):+8.2f}%" for x in r[1:]), "" if all(x[1] == r[0][1] for x in r) else "CODES " + str([x[1] for x in r]))
        for t, x in zip(tags, r):
            for l in x[2]: print("   ", t, l)
