#!/usr/bin/env python3
"""Spike study code (specs/planned/connections/spikes/renode-instant.md), never run by ./x: builds instant.S with the
pinned arm-none-eabi-gcc and runs it RUNS times on the pinned Renode's STM32L552 with InstantProbe.cs at 0x4041_0000,
in the probe's MODE, optionally with a global quantum and a maximum translation-block size. One line per run: the
hash of every access's record, the window between the first and the last access, and the time from Renode's start to
the report; then the probe's verdict per candidate.

  uv run --no-project python -I run.py OUT MODE [--runs 5] [--quantum SECONDS] [--block-size N]

OUT: a scratch directory under target/; MODE: InstantProbe.cs's $RI_MODE.
"""
import argparse, os, pathlib, subprocess, sys, time, tomllib

HERE = pathlib.Path(__file__).resolve().parent
ROOT = HERE.parents[4]
BIN = pathlib.Path.home() / ".cache/sim-dev/bin"
REPL = ROOT / "bench/firmware/targets/renode-l552/stm32l552-bench.repl"
WINDOW = "instantProbe: Miscellaneous.InstantProbe @ sysbus <0x40410000, +0x10000>"
TIMEOUT = 600  # seconds, of each command


def renode():
    downloads = tomllib.loads((ROOT / "env/versions.toml").read_text())["download"]
    version = next(d["version"] for d in downloads if d["name"] == "renode-portable")
    return BIN.parent / f"native/renode-{version}/renode"


def build(out):
    elf = out / "instant.elf"
    subprocess.run([BIN / "arm-none-eabi-gcc", "-mcpu=cortex-m33", "-mthumb", "-nostdlib", "-nostartfiles",
                    "-Wl,--no-warn-rwx-segments", "-T", HERE / "instant.ld", HERE / "instant.S", "-o", elf],
                   check=True, timeout=TIMEOUT, stdin=subprocess.DEVNULL)
    return elf


def run(d, elf, mode, quantum, block_size):
    d.mkdir(parents=True, exist_ok=True)
    report = d / "report.txt"
    report.unlink(missing_ok=True)
    resc = (f'include @{HERE / "InstantProbe.cs"}\nmach create "probe"\n'
            f"machine LoadPlatformDescription @{REPL}\n"
            f'machine LoadPlatformDescriptionFromString "{WINDOW}"\n'
            f"sysbus LoadELF @{elf}\nemulation SetGlobalAdvanceImmediately true\n"
            + (f'emulation SetGlobalQuantum "{quantum}"\n' if quantum else "")
            + (f"cpu MaximumBlockSize {block_size}\n" if block_size else "") + "start\n")
    (d / "run.resc").write_text(resc)
    env = {**os.environ, "HOME": str(d), "RI_MODE": mode, "RI_OUT": str(report)}
    # Renode's exit never returned from the probe, so the run ends when the report is there (renamed into place
    # whole) and the driver kills the Renode it started, by its PID.
    start = time.monotonic()
    with open(d / "renode.log", "w") as log:
        proc = subprocess.Popen([renode(), "--disable-gui", "-P", "-1", "--plain", "-e", f"include @{d / 'run.resc'}"],
                                stdin=subprocess.DEVNULL, stdout=log, stderr=subprocess.STDOUT, env=env)
        try:
            while not report.exists():
                if proc.poll() is not None:
                    sys.exit(f"renode exited with {proc.returncode} before the report: {d / 'renode.log'}")
                if time.monotonic() - start > TIMEOUT:
                    sys.exit(f"no report after {TIMEOUT} s: {d / 'renode.log'}")
                time.sleep(0.02)
            wall = time.monotonic() - start
        finally:
            proc.kill()
            proc.wait(timeout=60)
    return report.read_text().split("records\n")[0], wall


def main():
    p = argparse.ArgumentParser()
    p.add_argument("out", type=pathlib.Path)
    p.add_argument("mode")
    p.add_argument("--runs", type=int, default=5)
    p.add_argument("--quantum")
    p.add_argument("--block-size", type=int)
    a = p.parse_args()
    out = a.out.resolve()
    out.mkdir(parents=True, exist_ok=True)
    elf = build(out)
    tag = a.mode + (f"-q{a.quantum}" if a.quantum else "") + (f"-b{a.block_size}" if a.block_size else "")
    for i in range(a.runs):
        head, wall = run(out / f"{tag}-{i}", elf, a.mode, a.quantum, a.block_size)
        kv = dict(line.split(" ", 1) for line in head.splitlines() if not line.startswith("field"))
        print(f"{tag} run {i}: {kv['how']}, {kv['accesses']} accesses, hash {kv['hash']}, "
              f"access segment {int(kv['window_ns']) / 1e9:.3f} s, compute segment {int(kv['compute_ns']) / 1e9:.3f} s, "
              f"start to report {wall:.3f} s; mips {kv['mips']}, max block {kv['max_block']}, "
              f"ticks/s {kv['ticks_per_second']}, quantum {kv['quantum_ticks']} ticks, "
              f"final {kv['final_instructions']} instructions {kv['final_virtual_ticks']} ticks")
        for line in head.splitlines():
            if line.startswith("field"):
                print("   ", line.split(" ", 2)[2])
        sys.stdout.flush()


if __name__ == "__main__":
    main()
