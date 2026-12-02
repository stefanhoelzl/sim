"""count.py PROFILE ELF_DIR OUT: callgrind of each benchmark's window with the throwaway marker build; executed
marker nops (nop DWORD [rax+0x5C0F00kk]) per kind."""
import sys, pathlib, subprocess, collections, json
from concurrent.futures import ThreadPoolExecutor
sys.path.insert(0, 'ROOT/specs/planned/vectors-and-speed/overhead')
import overhead as o
prof, elfs, out = (pathlib.Path(a).resolve() for a in sys.argv[1:4])
out.mkdir(parents=True, exist_ok=True)


def one(elf):
    stem = f"{elf.stem}.window"
    if not (out / f"{stem}.cg").exists():
        subprocess.run(["valgrind", "--tool=callgrind", "--smc-check=all", "--dump-instr=yes",
                        "--toggle-collect=*profile::window*", f"--callgrind-out-file={stem}.cg", str(prof),
                        str(elf.resolve()), f"{stem}.map"], cwd=out, stdin=subprocess.DEVNULL,
                       capture_output=True, timeout=1800, check=False)
    p = o.Profile(out / f"{stem}.cg"); m = o.BlockMap(out / f"{stem}.map")
    c = collections.Counter(); st = collections.Counter()
    for s, e, pc, code in m.blocks:
        i = code.find(b"\x0f\x1f\x80")
        while i >= 0:
            imm = int.from_bytes(code[i + 3:i + 7], 'little')
            if imm >> 8 == 0x5C0F00:
                c[imm & 0xFF] += p.addr.get(s + i, 0); st[imm & 0xFF] += 1
            i = code.find(b"\x0f\x1f\x80", i + 1)
    return elf.stem, dict(c), dict(st), m.window_cycles


with ThreadPoolExecutor(4) as ex:
    res = list(ex.map(one, sorted(elfs.glob("*.elf"))))
json.dump(res, open(out / "counts.json", "w"), indent=1)
K = {0x0: "plain,none-free", 0x1: "plain,free", 0x3: "plain,NZV-too",
     0x10: "carry,none-free", 0x11: "carry,free", 0x13: "carry,NZV-too"}
tot = collections.Counter()
print(f"{'benchmark':15} " + " ".join(f"{v:>16}" for v in K.values()))
for b, c, st, wc in res:
    c = {int(k): v for k, v in c.items()}
    print(f"{b:15} " + " ".join(f"{c.get(k, 0):16}" for k in K))
    tot.update(c)
print(f"{'all':15} " + " ".join(f"{tot.get(k, 0):16}" for k in K))
