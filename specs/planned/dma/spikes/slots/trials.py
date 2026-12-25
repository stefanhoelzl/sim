"""The ELFs of the trials and their runs, in results.txt:

  uv run --no-project python -I trials.py ROOT FIRMWARE OUT RUNNER INSTRUCTIONS [FILE:OLD:NEW ...]

ROOT is the checkout, whose tools/bench/build.py links; FIRMWARE its bench/firmware or a copy with a patch of this
directory; OUT an empty directory; RUNNER and INSTRUCTIONS the examples `trial` (trial-runner.patch) and `instructions`
of the tree whose machine has FIRMWARE's addresses. Each FILE:OLD:NEW replaces a text once in membench's FILE. It builds
the gate's 14 ELFs that use a bench peripheral, or with replacements only the kernels of the changed files, and prints
each run, its hash, and without replacements the instructions of its window."""
import pathlib, shutil, subprocess, sys

root, firmware, out, runner, instructions = map(pathlib.Path, sys.argv[1:6])
changes = [c.split(":") for c in sys.argv[6:]]
sys.dont_write_bytecode = True
sys.path.insert(0, str(root / "tools/bench"))
import build, common  # noqa: E402

out.mkdir(parents=True)
fw = out / "firmware"
shutil.copytree(firmware, fw)
for name, old, new in changes:
    path = fw / "membench" / name
    text = path.read_text()
    assert text.count(old) == 1, (name, old)
    path.write_text(text.replace(old, new))
build.FW, m, g = fw, fw / "membench", fw / "sigbench"
common_files = [fw / "common/startup.c", fw / "common/bench.c", m / "membench_common.c"]
elfs = {}
for name in build.MEMBENCH_REGISTERS:
    if name in build.MEMBENCH_KERNELS:
        kernel, calls, _ = build.MEMBENCH_KERNELS[name]
        elfs[name] = [m / "main_kernel.c", m / f"{kernel}.c"], [f"-DMEMBENCH_ELF={kernel}", f"-DMEMBENCH_CALLS={calls}"]
    elif not changes:
        elfs[name] = [m / "main_registers.c", *(m / f"{build.MEMBENCH_KERNELS[k][0]}.c"
                                                for k in build.MEMBENCH_MIXES[name])], []
if changes:
    elfs = {n: e for n, e in elfs.items() if e[0][1].name in {c[0] for c in changes}}
else:
    kernels = [g / f"{n.removeprefix('sigbench-')}.c" for n, k in build.SIGBENCH.items() if k]
    for name, k in build.SIGBENCH.items():
        elfs[name] = ([m / "main_kernel.c", g / f"{name.removeprefix('sigbench-')}.c"],
                      [f"-DMEMBENCH_ELF={k[0]}", f"-DMEMBENCH_CALLS={k[1]}"]) if k else ([g / "main_sigbench.c", *kernels], [])
for name, (sources, defines) in elfs.items():
    elf = out / f"{name}.elf"
    build.link(elf, build.TARGET, [*common_files, *sources], [], [g, m, fw / "common"], ["-DMEMBENCH_SCALE=1", *defines])
    print(subprocess.run([runner, elf], check=True, capture_output=True, text=True).stdout.strip())
    if not changes:
        print("   ", subprocess.run([instructions, elf], check=True, capture_output=True, text=True).stdout.strip(),
              "elf", common.elf_hash(elf)[:16])
