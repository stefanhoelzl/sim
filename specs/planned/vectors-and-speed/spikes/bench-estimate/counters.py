#!/usr/bin/env -S uv run --no-project --script
"""The machine's own counts of what the estimate simulates: counters.py RUNNERS BENCH_ELFS OUT [VARIANT...]. Evidence.

perf counts one whole run of RUNNERS/<variant>/profile on each bench-build ELF (its window is nearly all of it): the
instructions, the failed store forwardings (Zen 4's ls_bad_status2.stli_other, PMCx024 mask 2), the mispredicted
branches, and the L1 instruction cache's misses (ic_tag_hit_miss.instruction_cache_miss). Counts, no cycles: the
machine was loaded. OUT: {variant: {benchmark: {event: count}}}.
"""
import json, pathlib, subprocess, sys

ROOT = pathlib.Path(__file__).resolve().parents[5]
sys.dont_write_bytecode = True
sys.path.insert(0, str(ROOT / "tools/bench"))
import core  # noqa: E402

EVENTS = {"instructions": "instructions:u", "forwardings": "cpu/event=0x24,umask=0x2/u", "mispredicted": "branch-misses:u",
          "icache": "cpu/event=0x18e,umask=0x18/u"}


def main(runners, elfs, out, *variants):
    runners, elfs, out = (pathlib.Path(p).resolve() for p in (runners, elfs, out))
    perf, _ = core.find_perf()
    res = {}
    for v in variants:
        for elf in sorted(elfs.glob("*.elf")):
            r = subprocess.run([*perf, "stat", "-x;", "-e", ",".join(EVENTS.values()), "./profile", elf, out.parent / "counters.map"],
                               cwd=runners / v, capture_output=True, text=True, timeout=600, stdin=subprocess.DEVNULL)
            assert r.returncode == 0, r.stderr[-300:]
            counts = [line.split(";")[0] for line in r.stderr.splitlines() if ";" in line]
            res.setdefault(v, {})[elf.stem] = dict(zip(EVENTS, map(int, counts), strict=True))
        print(v, flush=True)
    (out.parent / "counters.map").unlink()
    out.write_text(json.dumps(res, sort_keys=True) + "\n")


if __name__ == "__main__":
    main(*sys.argv[1:])
