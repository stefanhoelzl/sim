"""Debug builds of the two hosts for run.py's counts, below target/scratch/dmabench and never in the tool cache: the
bench board's C model with BENCH_BOARD_PRINT_EVENTS, and at each write to CLK + 0xFFC a line `awake N`, the instructions
that the core has executed, without its sleep: QEMU's icount_get_raw, Renode's ExecutedInstructions."""
import pathlib, shutil, subprocess, sys

ROOT = pathlib.Path(__file__).resolve().parents[5]
sys.path.insert(0, str(ROOT / "tools"))
from tool import fetch, install, qemu  # noqa: E402

OUT = ROOT / "target/scratch/dmabench/hosts"
PRINT = "#define BENCH_BOARD_PRINT_EVENTS\n"


def patched(path, *pairs):
    text = path.read_text()
    for old, new in pairs:
        if text.count(old) != 1:
            sys.exit(f"{path.name}: {text.count(old)} places for {old!r}")
        text = text.replace(old, new)
    path.write_text(text)


def step(argv, cwd, log):
    subprocess.run([str(a) for a in argv], cwd=cwd, stdin=subprocess.DEVNULL, stdout=log, stderr=log, check=True,
                   timeout=1800)


def build_qemu():
    """qemu-system-arm of the pinned source with the patched device."""
    program = OUT / "qemu/build/qemu-system-arm"
    if program.exists():
        return program
    shutil.rmtree(OUT / "qemu", ignore_errors=True)
    shutil.rmtree(OUT / "unpack", ignore_errors=True)
    src = install.unpack_tar(qemu.NAME, fetch.fetch(qemu.NAME, fetch.CACHE), OUT / "unpack")
    src.rename(OUT / "qemu")
    qemu.add_bench_device(OUT / "qemu")
    misc = OUT / "qemu/hw/misc"
    (misc / "clock_block.c").write_text(PRINT + (misc / "clock_block.c").read_text())
    patched(misc / qemu.DEVICE, ("static MemTxResult bench_write(void *opaque, hwaddr offset, uint64_t data, unsigned size, "
                                 "MemTxAttrs attrs)\n{\n",
                                 "static MemTxResult bench_write(void *opaque, hwaddr offset, uint64_t data, unsigned size, "
                                 "MemTxAttrs attrs)\n{\n    if (offset == 0xAFFC) {\n        fprintf(stderr, "
                                 "\"awake %lld\\n\", (long long)icount_get_raw());\n    }\n"))
    with open(OUT / "qemu.log", "w") as log:
        step(["./configure", *qemu.FLAGS], OUT / "qemu", log)
        step(["make", f"-j{install.jobs()}", "qemu-system-arm"], OUT / "qemu", log)
    return program


def build_renode():
    """(the patched BenchPeripherals.cs, the C model's library)."""
    files = OUT / "renode"
    shutil.rmtree(files, ignore_errors=True)
    shutil.copytree(qemu.PERIPHERALS, files)
    patched(files / "BenchPeripherals.cs", ("        public void WriteDoubleWord(long offset, uint value)\n        {\n",
                                            "        public void WriteDoubleWord(long offset, uint value)\n        {\n"
                                            "            if(offset == 0xAFFC)\n            {\n"
                                            "                System.Console.Error.WriteLine($\"awake "
                                            "{InstantOfAccess() - slept}\");\n            }\n"))
    library = files / "libbench_peripherals.so"
    subprocess.run(["cc", "-O2", "-std=c11", "-DBENCH_BOARD_PRINT_EVENTS", "-shared", "-fPIC", f"-I{files}",
                    *qemu.sources(files), "-o", library], check=True, timeout=120)
    return files / "BenchPeripherals.cs", library


if __name__ == "__main__":
    OUT.mkdir(parents=True, exist_ok=True)
    print(build_renode(), build_qemu())
