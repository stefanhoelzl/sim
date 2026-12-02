#!/usr/bin/env -S uv run --no-project --script
"""stops.py run RUNNERS ELF_DIR OUT VARIANT...   steps-<variant> on the gate's ELFs, a stop every N = 0 (none), 100, 1000
                                                cycles, their instructions:u counted by perf_event_open; OUT/stops.json
   stops.py report OUT VARIANT...                the table per variant against the first, as Markdown

The longer-blocks spike's stops.py, cut to the steps runner: a stop's cost is the host instructions over the run without
stops, per stop; the blocks compiled per stop count those of one stop (`once`) and the kept ones over N = 0."""
import collections, ctypes, json, os, pathlib, re, struct, subprocess, sys, time

NS = (0, 100, 1000)
libc = ctypes.CDLL(None, use_errno=True)


def counted(argv):
    """The stdout of ARGV and its instructions:u, counted by perf_event_open as the profile's pc.py does (the host's
    perf is a stub): (stdout, instructions)."""
    p = subprocess.Popen(["sh", "-c", 'read x; exec "$@"', "sh", *map(str, argv)], stdin=subprocess.PIPE,
                         stdout=subprocess.PIPE, stderr=subprocess.DEVNULL)
    time.sleep(0.05)
    flags = 1 | 2 | (1 << 5) | (1 << 6) | (1 << 12)  # disabled|inherit|exclude_kernel|exclude_hv|enable_on_exec
    attr = struct.pack('<IIQQQQQ', 0, 112, 1, 0, 0, 0, flags).ljust(112, b'\0')
    fd = libc.syscall(298, attr, p.pid, -1, -1, 0)
    if fd < 0:
        raise OSError(ctypes.get_errno(), 'perf_event_open')
    try:
        out = p.communicate(b"\n", timeout=900)[0].decode()
        if p.returncode:
            raise RuntimeError(f"{argv}: exit {p.returncode}")
        return out, struct.unpack('<Q', os.read(fd, 8))[0]
    finally:
        os.close(fd)


def run(runners, elf_dir, out, variants):
    out.mkdir(parents=True, exist_ok=True)
    path = out / "stops.json"
    data = json.loads(path.read_text()) if path.exists() else []
    done = {(r["elf"], r["variant"], r["n"]) for r in data}
    for elf in sorted(elf_dir.glob("*.elf")):
        for n in NS:
            for v in variants:
                if (elf.stem, v, n) in done:
                    continue
                stdout, host = counted([runners / f"steps-{v}", elf, n])
                row = {k: int(x) for k, x in re.findall(r"(\w+) (\d+)", stdout)}
                row.update(elf=elf.stem, variant=v, n=n, host=host)
                data.append(row)
        path.write_text(json.dumps(data))
        print(elf.stem, flush=True)


def report(out, variants):
    data = json.loads((out / "stops.json").read_text())
    at = {(r["elf"], r["variant"], r["n"]): r for r in data}
    elfs = sorted({r["elf"] for r in data})
    for key in ("cycles", "stops"):
        differ = sorted({(e, n) for e in elfs for n in NS if len({at[(e, v, n)][key] for v in variants}) != 1})
        print(f"Runs whose guest {key} differ between the variants: {differ or 'none'}.")
    print()
    print("| N | variant | stops | blocks compiled per stop | of them for one stop | host instructions a stop | "
          "flushes | host instructions against " + variants[0] + " |\n" + "|---" * 8 + "|")
    for n in NS[1:]:
        for v in variants:
            s, z, t = collections.Counter(), collections.Counter(), collections.Counter()
            for e in elfs:
                for c, (nn, vv) in ((s, (n, v)), (z, (0, v)), (t, (n, variants[0]))):
                    r = at[e, vv, nn]
                    c.update({k: r[k] for k in r if isinstance(r[k], int)})
            stops = s["stops"]
            print(f"| {n} | {v} | {stops:,} | {(s['blocks'] - z['blocks']) / stops:.4f} | {s['once'] / stops:.4f} | "
                  f"{(s['host'] - z['host']) / stops:,.0f} | {s['flushes']} | {100 * (s['host'] / t['host'] - 1):+.2f} % |")
    print()
    print("Whole runs without a stop (N = 0), all 20: host instructions, blocks, flushes\n")
    print("| variant | host instructions | against " + variants[0] + " | blocks | flushes | code bytes per boundary, "
          "the least |\n|---|---|---|---|---|---|")
    base = sum(at[e, variants[0], 0]["host"] for e in elfs)
    for v in variants:
        h = sum(at[e, v, 0]["host"] for e in elfs)
        per = {e: at[e, v, 0]["code"] / (at[e, v, 0]["instructions"] - at[e, v, 0]["blocks"]) for e in elfs}
        low = min(per, key=per.get)
        print(f"| {v} | {h:,} | {100 * (h / base - 1):+.2f} % | {sum(at[e, v, 0]['blocks'] for e in elfs):,} | "
              f"{sum(at[e, v, 0]['flushes'] for e in elfs)} | {per[low]:.1f} ({low}) |")


if __name__ == "__main__":
    match sys.argv[1:]:
        case ["run", runners, elfs, out, *variants]:
            run(pathlib.Path(runners).resolve(), pathlib.Path(elfs), pathlib.Path(out), variants)
        case ["report", out, *variants]:
            report(pathlib.Path(out), variants)
        case _:
            sys.exit(__doc__)
