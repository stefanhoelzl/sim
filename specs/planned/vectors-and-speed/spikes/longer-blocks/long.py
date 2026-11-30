#!/usr/bin/env -S uv run --no-project --script
"""Feature 10's spike, the long runs (longer-blocks.md): evidence, not a tool of x.

  long.py run RUNNERS ELF_DIR OUT    perf's instructions:u of steps-<variant> ELF 0, the whole process, on every ELF
                                     of ELF_DIR (the bench build); OUT/long.json
  long.py report OUT                 the changes, as Markdown

The whole run's guest cycles of every variant are compared too.
"""
import json, pathlib, re, subprocess, sys

sys.dont_write_bytecode = True
sys.path.insert(0, str(pathlib.Path(__file__).resolve().parents[5] / "tools/bench"))
import core  # noqa: E402

VARIANTS = ("today", "v0", "v2", "v3")


def run(runners, elf_dir, out):
    runners, out = pathlib.Path(runners).resolve(), pathlib.Path(out)
    out.mkdir(parents=True, exist_ok=True)
    data, (perf, _) = {}, core.find_perf()
    for elf in sorted(pathlib.Path(elf_dir).glob("*.elf")):
        for v in VARIANTS:
            r = subprocess.run([*perf, "stat", "-x,", "-e", "instructions:u", runners / f"steps-{v}", elf, "0"],
                               stdin=subprocess.DEVNULL, capture_output=True, text=True, timeout=600, check=True)
            count = int(r.stderr.strip().splitlines()[-1].split(",")[0])
            line = r.stdout.strip()
            data[f"{elf.stem} {v}"] = {"instructions": count, "cycles": int(re.search(r"cycles (\d+)", line).group(1)),
                                       "line": line}
        print(elf.stem, flush=True)
    (out / "long.json").write_text(json.dumps(data, indent=1))


def report(out):
    data = json.loads((pathlib.Path(out) / "long.json").read_text())
    names = sorted({k.split()[0] for k in data})
    kernels = [n for n in names if n != "empty"]
    differ = [n for n in names if len({data[f"{n} {v}"]["cycles"] for v in VARIANTS}) != 1]
    print(f"Whole-run guest cycles differ between the variants: {', '.join(differ) or 'in no benchmark'}.\n")
    print("| benchmark | today (M) | " + " | ".join(VARIANTS[1:]) + " |\n|---|---|---|---|---|")

    def row(name, ns):
        s = {v: sum(data[f"{n} {v}"]["instructions"] for n in ns) for v in VARIANTS}
        print(f"| {name} | {s['today'] / 1e6:,.1f} | " +
              " | ".join(f"{100 * (s[v] / s['today'] - 1):+.2f} %" for v in VARIANTS[1:]) + " |")
    for n in kernels:
        row(n, [n])
    row(f"all {len(kernels)}", kernels)


if __name__ == "__main__":
    match sys.argv[1:]:
        case ["run", runners, elfs, out]:
            run(runners, elfs, out)
        case ["report", out]:
            report(out)
        case _:
            sys.exit(__doc__)
