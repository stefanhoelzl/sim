"""What the two benchmark tools share: the benchmarks, the self-check of a run, the hash of an ELF's loaded segments, and
the command helpers. No measuring code: `./x bench` (bench.py) and `./x bench-reference` (core.py) each have their own."""
import hashlib, pathlib, re, struct, subprocess, sys, tomllib

import build
from tool import arm_gcc
from tool.install import ToolError

ROOT = pathlib.Path(__file__).resolve().parents[2]
EXPECTED = ROOT / "bench/firmware/coremark-port/expected.txt"
REFERENCE = ROOT / "bench/reference/reference.json"  # the entries of `./x bench-reference`
CRCFINAL = pathlib.Path(__file__).with_name("coremark-crcfinal.toml")
EMBENCH_EXPECTED = ROOT / "bench/firmware/embench-port/expected.txt"
MEMBENCH_EXPECTED = ROOT / "bench/firmware/membench/expected.txt"
IRQBENCH_EXPECTED = ROOT / "bench/firmware/irqbench/expected.txt"
SIGBENCH_EXPECTED = ROOT / "bench/firmware/sigbench/expected.txt"
FPBENCH_EXPECTED = ROOT / "bench/firmware/fpbench/expected.txt"
DMABENCH_EXPECTED = ROOT / "bench/firmware/dmabench/expected.txt"
BENCHMARKS = ["coremark", *build.EMBENCH_KERNELS, *build.MEMBENCH, *build.MEMBENCH_CODE, *build.MEMBENCH_REGISTERS,
              *build.IRQBENCH, *build.IRQBENCH_PENDSV, *build.IRQBENCH_SYSTICK, *build.SIGBENCH, *build.FPBENCH,
              *build.DMABENCH]
COMMAND_TIMEOUT = 120  # seconds
PT_LOAD = 1
CLOCK_HZ = 160_000_000  # a window's guest time is sim's cycles at 160 MHz


class BenchError(Exception):
    """A failure of the command: its one line."""


class RunFailed(BenchError):
    """A run whose stops or self-check are wrong."""


def finished(cmd, env=None, timeout=COMMAND_TIMEOUT, cwd=ROOT, log=None):
    """The completed process of CMD, its stderr appended to the file LOG; BenchError where it can't run or end."""
    try:
        r = subprocess.run([str(c) for c in cmd], cwd=cwd, env=env, stdin=subprocess.DEVNULL, capture_output=True,
                           text=True, errors="replace", timeout=timeout)
    except (OSError, subprocess.TimeoutExpired) as e:
        raise BenchError(f"{pathlib.Path(str(cmd[0])).name}: {e}") from None
    if log:
        with open(log, "a") as f:
            f.write(r.stderr)
    return r


def failure(cmd, r):
    """The BenchError of the failed process R of CMD: its first line that begins with `error`, else its last line."""
    lines = [line.strip() for line in (r.stderr.strip() or r.stdout).splitlines() if line.strip()]
    named = next((line for line in lines if re.match(r"error\b", line)), None)
    return BenchError(f"{pathlib.Path(str(cmd[0])).name}: {named or (lines or [f'exit {r.returncode}'])[-1]}")


def run(cmd, env=None, timeout=COMMAND_TIMEOUT, cwd=ROOT, log=None):
    """The stdout of CMD (finished); a failure raises BenchError with its reason."""
    r = finished(cmd, env, timeout, cwd, log)
    if r.returncode:
        raise failure(cmd, r)
    return r.stdout


def command(main_function, name, argv=None):
    """MAIN_FUNCTION(ARGV, else the arguments after the command's name, sys.argv[1]) as the command NAME: a failure is
    one line and exit 1."""
    try:
        main_function(sys.argv[2:] if argv is None else argv)
    except BenchError as e:
        sys.exit(f"{name}: {e}")
    except ToolError as e:
        sys.exit(f"x {name}: {e}")
    except OSError as e:
        sys.exit(f"{name}: {e.filename or ''}: {e.strerror or e}")


def sha256(path):
    return hashlib.sha256(pathlib.Path(path).read_bytes()).hexdigest()


def elf_hash(path):
    """The sha256 of the loaded segments of the 32-bit ELF file PATH, each with its addresses and sizes: the debug
    information, which names the worktree, is left out."""
    data = pathlib.Path(path).read_bytes()
    try:
        if data[:6] != b"\x7fELF\x01\x01":
            raise BenchError(f"{path}: no 32-bit little-endian ELF file")
        entry, offset = struct.unpack_from("<II", data, 24)
        size, count = struct.unpack_from("<HH", data, 42)
        h = hashlib.sha256(struct.pack("<I", entry))
        for k in range(count):
            kind, at, vaddr, paddr, filesz, memsz, _, _ = struct.unpack_from("<8I", data, offset + k * size)
            if kind == PT_LOAD:
                h.update(struct.pack("<4I", vaddr, paddr, filesz, memsz) + data[at:at + filesz])
    except struct.error:
        raise BenchError(f"{path}: a truncated ELF file") from None
    return h.hexdigest()


def loaded(elf, address, size):
    """SIZE bytes at ADDRESS of the loaded segments of ELF."""
    data = pathlib.Path(elf).read_bytes()
    offset, (entry, count) = struct.unpack_from("<I", data, 28)[0], struct.unpack_from("<HH", data, 42)
    for k in range(count):
        kind, at, vaddr, _, filesz = struct.unpack_from("<5I", data, offset + k * entry)
        if kind == PT_LOAD and vaddr <= address and address + size <= vaddr + filesz:
            return data[at + address - vaddr:][:size]
    raise BenchError(f"{elf}: nothing at {address:#x}")


def cpuinfo(root=pathlib.Path("/")):
    """{field: value} of the first CPU of ROOT's /proc/cpuinfo."""
    path = root / "proc/cpuinfo"
    first = (path.read_text() if path.exists() else "").split("\n\n")[0]
    return {k.strip(): v.strip() for k, v in (line.split(":", 1) for line in first.splitlines() if ":" in line)}


def ratio_time(runs):
    """The time of an entry's RUNS that the ratios and the realtime factor use: the fastest one's."""
    return min(r["window_s"] for r in runs)


def symbol(elf, name):
    """The address of the symbol NAME of the file ELF."""
    found = [p[0] for p in (line.split() for line in run([arm_gcc.path() / "bin/arm-none-eabi-nm", elf]).splitlines())
             if len(p) == 3 and p[2] == name]
    if not found:
        raise BenchError(f"{elf}: no symbol {name}")
    return int(found[0], 16)


# The self-check

def coremark_lines(iterations):
    """expected.txt's lines, crcfinal for ITERATIONS from coremark-crcfinal.toml."""
    lines = [line for line in EXPECTED.read_text().splitlines() if line and not line.startswith("#")]
    if iterations == build.COREMARK_ITERATIONS:
        return lines
    table = tomllib.loads(CRCFINAL.read_text())["iterations"]
    if str(iterations) not in table:
        raise BenchError(f"{CRCFINAL.name} has no crcfinal for {iterations} iterations")
    value = table[str(iterations)]["crcfinal"]
    return [re.sub(r"0x[0-9a-f]+$", value, line) if line.startswith("[0]crcfinal") else line for line in lines]


def expected_file(benchmark):
    """The expected file, in membench's format, of the build list BENCHMARK is in: EMBENCH_EXPECTED for
    build.EMBENCH_KERNELS, IRQBENCH_EXPECTED for build.IRQBENCH, IRQBENCH_PENDSV, and IRQBENCH_SYSTICK,
    SIGBENCH_EXPECTED for build.SIGBENCH, FPBENCH_EXPECTED for build.FPBENCH, DMABENCH_EXPECTED for build.DMABENCH, else
    MEMBENCH_EXPECTED. The benchmark tests of crates/sim-model-bench choose by the word of each list's names
    (test_expected.py checks that the two agree)."""
    if benchmark in build.EMBENCH_KERNELS:
        return EMBENCH_EXPECTED
    if benchmark in [*build.IRQBENCH, *build.IRQBENCH_PENDSV, *build.IRQBENCH_SYSTICK]:
        return IRQBENCH_EXPECTED
    if benchmark in build.FPBENCH:
        return FPBENCH_EXPECTED
    if benchmark in build.DMABENCH:
        return DMABENCH_EXPECTED
    return SIGBENCH_EXPECTED if benchmark in build.SIGBENCH else MEMBENCH_EXPECTED


def membench_lines(benchmark):
    """The output lines of BENCHMARK, any but CoreMark, in order, from its expected_file. BenchError where it has
    none."""
    expected = expected_file(benchmark)
    found = [line.split(" ", 1)[1] for line in expected.read_text().splitlines()
             if line and not line.startswith("#") and line.split(" ", 1)[0] == benchmark and " " in line]
    if not found:
        raise BenchError(f"{benchmark}: no lines in {expected.parent.name}/{expected.name}")
    return found


def verdict(benchmark, stops, run_dir, iterations):
    """RunFailed unless the run's STOPS are 1, 2, 0 and what it left in RUN_DIR passes: r0.bin holds 1, CoreMark
    printed its lines in order to out.bin with no other line holding "ERROR", and every other benchmark printed exactly
    its lines (membench_lines)."""
    if stops != ["1", "2", "0"]:
        raise RunFailed(f"{benchmark}: stops {''.join(stops) or 'none'}, not 120")
    r0 = (run_dir / "r0.bin").read_bytes() if (run_dir / "r0.bin").exists() else b""
    output = (run_dir / "out.bin").read_text(errors="replace") if (run_dir / "out.bin").exists() else ""
    if r0 != (1).to_bytes(4, "little"):
        raise RunFailed(f"{benchmark}: r0 = {int.from_bytes(r0, 'little') if len(r0) == 4 else None}, its verdict "
                        f"failed; its output: {output[-200:]!r}")
    if benchmark == "coremark":
        out, at, want = output.splitlines(), 0, coremark_lines(iterations)
        for line in want:
            if line not in out[at:]:
                raise RunFailed(f"coremark: no line {line!r} in order")
            at = out.index(line, at) + 1
        if extra := [line for line in out if "ERROR" in line and line not in want]:
            raise RunFailed(f"coremark: another ERROR line: {extra[0]!r}")
    else:
        out, want = output.splitlines(), membench_lines(benchmark)
        if out != want:
            k = next(k for k in range(max(len(out), len(want))) if out[k:k + 1] != want[k:k + 1])
            raise RunFailed(f"{benchmark}: output line {k + 1} is {out[k] if k < len(out) else None!r}, not "
                            f"{want[k] if k < len(want) else None!r}")
