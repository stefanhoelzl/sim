"""The study's measured runs (README.md): builds each program on the bench's qemu-an505 platform layer with the pinned
arm-none-eabi-gcc, runs it on QEMU's mps2-an505 with the spike's plugin (../../spikes/qemu-access-counts/), and
counts. Runs natively, with the QEMU and the Arm GNU toolchain that `./x tools` installs and the host's gcc and glib:

  uv run --no-project python -I specs/planned/memory-access/study/runs/runs.py plugins
  uv run --no-project --with jinja2==3.1.6 python -I specs/planned/memory-access/study/runs/runs.py all [PROGRAM...] \
      [--opt Os|O2|Os-newlib]

`plugins` builds access-counts.so and, from mem.c extracted beside it (README.md), QEMU's libmem.so. `all` builds
each program, runs its windows twice and compares the outputs, runs the whole run with both plugins and compares the
totals, and writes count.py's summary. Everything goes to target/memory-access-runs/.

Run 1's Zephyr programs (zephyr-echo, zephyr-periodic) are not built here: zephyr/build.sh builds them in the dev
container, where the Zephyr SDK is, and they run on QEMU's mps2-an521 (a program's "machine"); --opt doesn't apply
to them. Their summary adds registers.py's counts of the register accesses by class.
"""
import argparse, filecmp, json, os, pathlib, shutil, subprocess, sys

sys.dont_write_bytecode = True  # no __pycache__ from the import of mbedtls/program.py

HERE = pathlib.Path(__file__).resolve().parent
ROOT = HERE.parents[4]
SPIKE = ROOT / "specs/planned/memory-access/spikes/qemu-access-counts"
FW = ROOT / "bench/firmware"
CACHE = pathlib.Path.home() / ".cache/sim-dev"
SRC = CACHE / "cache/src-aside"
OUT = ROOT / "target/memory-access-runs"
BIN = CACHE / "bin"  # ./x tools' links to the native builds
QEMU = BIN / "qemu-system-arm"
QEMU_INCLUDE = QEMU.resolve().parents[1] / "include"  # qemu-plugin.h of the native install, native/qemu-<version>/
GCC = BIN / "arm-none-eabi-gcc"
OBJDUMP = BIN / "arm-none-eabi-objdump"
NM = BIN / "arm-none-eabi-nm"
# bench's CFLAGS and LDFLAGS (tools/bench/build.py) but the optimization, which is --opt; with --opt ...-newlib, the
# full newlib in place of newlib-nano (word copies in memcpy and memset, where nano copies bytes). Not the bench's
# -ffreestanding: it turns off the builtin memcpy and memset, so that every fixed-size copy and every unaligned word
# read through memcpy becomes a call to the C library, which a firmware build inlines.
CFLAGS = ["-mcpu=cortex-m33", "-mthumb", "-mfloat-abi=soft", "-g", "-std=gnu11", "-fno-common"]
OUR_WARNINGS = ["-Wall", "-Wextra", "-Werror"]
LDFLAGS = ["-nostartfiles", "--specs=nano.specs", "-Wl,--gc-sections", "-Wl,--no-warn-rwx-segments"]
# one instruction per 2^6 ns of QEMU's virtual clock, so that SysTick fires at the same instruction in every run
ICOUNT = "shift=6,sleep=off"
COMMAND_TIMEOUT = 900  # seconds, of each command
MACHINE = "mps2-an505"  # QEMU's -M, unless a program's "machine" names another


def source(suite):
    """The pinned source directory of SUITE in the corpus cache (corpus/README.md, "Source-only suites")."""
    found = sorted(SRC.glob(f"{suite}-*"))
    found = [p for p in found if not p.name.startswith(".")]
    if len(found) != 1:
        sys.exit(f"runs: {len(found)} source directories for {suite} in {SRC}; ./x corpus {suite} fetches it")
    return found[0]


def run(cmd, cwd=None, log=None):
    cmd = [str(c) for c in cmd]
    r = subprocess.run(cmd, cwd=cwd, stdin=subprocess.DEVNULL, capture_output=True, text=True, timeout=COMMAND_TIMEOUT)
    if log:
        log.write_text(f"$ {' '.join(cmd)}\n{r.stdout}{r.stderr}")
    if r.returncode:
        first = next((line for line in (r.stderr + r.stdout).splitlines() if "error" in line.lower()),
                     (r.stderr + r.stdout).strip().splitlines()[-1:] or [""])
        sys.exit(f"runs: {pathlib.Path(cmd[0]).name} exit {r.returncode}: {first}" + (f" (log {log})" if log else ""))
    return r


# ------------------------------------------------------------------------------------------------- the programs
# Each: (our sources, upstream sources, include directories, defines, options). Options: "switch", the functions of
# the context-switch code; "exceptions", the handlers whose entries stack 8 words; "windows", the named windows
# (window=bkpt or window=pc between two symbols); "groups", count.py's --group options.

def freertos():
    k = source("freertos-kernel")
    port = k / "portable/GCC/ARM_CM33_NTZ/non_secure"
    return ([HERE / "freertos/main.c"],
            [k / f for f in ("tasks.c", "queue.c", "list.c")] + [k / "portable/MemMang/heap_4.c", port / "port.c",
                                                                 port / "portasm.c"],
            [HERE / "freertos", k / "include", port], [],
            {"switch": ["PendSV_Handler", "SVC_Handler", "vPortSVCHandler_C", "vRestoreContextOfFirstTask",
                        "vStartFirstTask"],
             "exceptions": ["PendSV_Handler", "SysTick_Handler", "SVC_Handler"],
             "windows": {"steady": "bkpt"},
             "groups": ["kernel=/(tasks|queue|list)\\.c$", "port=/(port|portasm)\\.c$", "app=/main\\.c$",
                        "libc=^\\?\\?$"]})


def lwip():
    s = source("lwip") / "src"
    core = ["init.c", "def.c", "inet_chksum.c", "ip.c", "mem.c", "memp.c", "netif.c", "pbuf.c", "stats.c", "sys.c",
            "tcp.c", "tcp_in.c", "tcp_out.c", "timeouts.c", "udp.c"]
    return ([HERE / "lwip/main.c"],
            [s / "core" / f for f in core] + [s / "core/ipv4" / f for f in ("ip4.c", "ip4_addr.c", "icmp.c")],
            [HERE / "lwip", s / "include"], [],
            {"switch": [], "exceptions": [], "windows": {"steady": "bkpt"},
             "groups": ["tcp=/tcp(_in|_out)?\\.c$", "ip=/(ip4|ip|ip4_addr|icmp)\\.c$", "netif=/netif\\.c$",
                        "pbuf=/pbuf\\.c$", "chksum=/inet_chksum\\.c$", "mem=/(mem|memp)\\.c$",
                        "timeouts=/(timeouts|sys)\\.c$", "app=/main\\.c$", "libc=^\\?\\?$"]})


def nanopb():
    s = source("nanopb")
    return ([HERE / "nanopb/main.c", HERE / "nanopb/telemetry.pb.c"],
            [s / f for f in ("pb_common.c", "pb_encode.c", "pb_decode.c")],
            [HERE / "nanopb", s], [],
            {"switch": [], "exceptions": [], "windows": {"steady": "bkpt"},
             "groups": ["encode=/pb_encode\\.c$", "decode=/pb_decode\\.c$", "common=/pb_common\\.c$",
                        "app=/(main|telemetry\\.pb)\\.c$", "libc=^\\?\\?$"]})


sys.path.insert(0, str(HERE / "mbedtls"))  # run 3's program, in its own file
from program import mbedtls  # noqa: E402

# Run 1's echo input: LINES lines of zephyr/echo's, each shorter than its LINE_MAX
ECHO_INPUT = b"".join(b"line %02d: the quick brown fox jumps\n" % i for i in range(1, 49))


def zephyr(sample):
    """Run 1's SAMPLE (zephyr/): the ELF of zephyr/build.sh's container build, run on mps2-an521. Options beyond the
    others': "machine"; "elf"; "done", the serial line of a run that ended well (with QEMU's exit 0 from the
    semihosting exit); "input", the bytes QEMU's UART0 receives, one at each execution of the function "pace"
    (zephyr/pace.c, the determinism); "uart_state", UART0's STATE register, whose RX-full bit says a byte arrived."""
    opts = {"machine": "mps2-an521", "elf": OUT / "zephyr" / sample / "zephyr.elf",
            # count.py finds functions by their size, which the assembly z_arm_pendsv lacks: no switch code
            "switch": [], "exceptions": ["sys_clock_isr", "_isr_wrapper"],
            "windows": {"steady": "run1_start:run1_stop"},
            "groups": ["kernel=/zephyr/kernel/", "drivers=/zephyr/drivers/", "arch=/zephyr/(arch|soc)/",
                       "lib=/zephyr/lib/", "app=/study/runs/zephyr/", "libc=^\\?\\?$"]}
    if sample == "echo":
        opts.update(done="run1 echo: 48 lines", input=ECHO_INPUT, pace="arch_cpu_idle", uart_state=0x50200004)
    else:
        opts.update(done="run1 periodic: 220 periods")
    return opts


PROGRAMS = {"freertos": freertos, "lwip": lwip, "nanopb": nanopb, "mbedtls": lambda: mbedtls(source, HERE),
            "zephyr-echo": lambda: zephyr("echo"), "zephyr-periodic": lambda: zephyr("periodic")}


# ------------------------------------------------------------------------------------------------ build and run

def build(name, opt):
    if name.startswith("zephyr-"):  # built in the container; only checked here
        opts = PROGRAMS[name]()
        if not opts["elf"].exists():
            sys.exit(f"runs: no {opts['elf']}; "
                     "./x env specs/planned/memory-access/study/runs/zephyr/build.sh builds it")
        return opts["elf"], opts
    ours, upstream, incs, defs, opts = PROGRAMS[name]()
    d = OUT / opt / name
    shutil.rmtree(d, ignore_errors=True)
    (d / "obj").mkdir(parents=True)
    flags = [*CFLAGS, f"-{opt.split('-')[0]}", *defs, *(f"-I{i}" for i in [*incs, HERE / "common", FW / "common"])]
    objs = []
    for i, src in enumerate(upstream):
        obj = d / "obj" / f"{i:03}-{src.stem}.o"
        run([GCC, *flags, "-w", "-c", src, "-o", obj], log=d / "build.log")
        objs.append(obj)
    elf = d / f"{name}.elf"
    common = [HERE / "common/startup.c", FW / "common/bench.c", FW / "targets/qemu-an505/trigger.c"]
    ldflags = [f for f in LDFLAGS if not (opt.endswith("-newlib") and f == "--specs=nano.specs")]
    run([GCC, *flags, *OUR_WARNINGS, *common, *ours, *objs, *ldflags, "-T", FW / "targets/qemu-an505/memory.ld",
         "-T", FW / "common/sections.ld", f"-Wl,-Map={elf.with_suffix('.map')}", "-o", elf],
        log=d / "build.log")
    return elf, opts


def symbol(elf, name):
    out = run([NM, elf]).stdout
    for line in out.splitlines():
        parts = line.split()
        if len(parts) == 3 and parts[2] == name:
            return int(parts[0], 16) & ~1
    sys.exit(f"runs: no symbol {name} in {elf}")


def qemu(elf, rundir, plugin_args, log, opts=None):
    """One QEMU run of ELF in a new RUNDIR (the trigger handler's semihosting files are there, or a Zephyr program's
    serial output and input); its stderr is LOG. A Zephyr program (opts' "done") writes its output to UART0, which is
    the run's output, and has no stops."""
    opts = opts or {}
    shutil.rmtree(rundir, ignore_errors=True)
    rundir.mkdir(parents=True)
    if "done" in opts:
        serial = f"file,id=uart0,path={rundir / 'serial.out'}"
        pace, fifo_fd = [], None
        if "input" in opts:
            # the input through pace.so (zephyr/pace.c), one byte at each execution of opts' "pace": a FIFO
            # as the chardev's input, with a writer held open from the start, so that QEMU's open doesn't block
            fifo = rundir / "serial.in"
            os.mkfifo(fifo)
            fifo_fd = os.open(fifo, os.O_RDWR)
            (rundir / "input.bin").write_bytes(opts["input"])
            serial += f",input-path={fifo}"
            pace = ["-plugin", f"{OUT / 'libpace.so'},pc=0x{symbol(elf, opts['pace']):x},in={rundir / 'input.bin'},"
                               f"fifo={fifo},state=0x{opts['uart_state']:x}"]
        cmd = [QEMU, "-M", opts["machine"], "-display", "none", "-monitor", "none", "-chardev", serial,
               "-serial", "chardev:uart0", "-icount", ICOUNT, "-semihosting-config", "enable=on,target=native",
               "-kernel", elf, *pace, *plugin_args]
        try:
            r = run(cmd, cwd=rundir, log=log)
        finally:
            if fifo_fd is not None:
                os.close(fifo_fd)
        return r, (rundir / "serial.out").read_text(errors="replace"), ""
    (rundir / "go").write_bytes(b"g" * 16)
    cmd = [QEMU, "-M", opts.get("machine", MACHINE), "-nographic", "-monitor", "none", "-serial", "null",
           "-icount", ICOUNT, "-semihosting-config", "enable=on,target=native", "-kernel", elf, *plugin_args]
    r = run(cmd, cwd=rundir, log=log)
    out = (rundir / "out.bin").read_bytes().decode(errors="replace") if (rundir / "out.bin").exists() else ""
    stops = (rundir / "stop").read_text() if (rundir / "stop").exists() else ""
    return r, out, stops


def ended(opts, out, stops):
    """Whether a run ended well: a Zephyr program's "done" line, else the trigger's BKPT #0 after the output."""
    if "done" in opts:
        return opts["done"] in out
    return bool(out) and stops[-1:] == "0"


def window_args(elf, window):
    if window == "bkpt":
        return ["window=bkpt"]
    if window == "all":
        return ["window=all"]
    start, end = window.split(":")  # pc window between two symbols
    return ["window=pc", f"start=0x{symbol(elf, start):x}", f"end=0x{symbol(elf, end):x}"]


def measure(name, opt):
    elf, opts = build(name, opt)
    d = elf.parent
    plugin = OUT / "libaccess-counts.so"
    summary = {"program": name, "opt": "zephyr" if name.startswith("zephyr-") else opt,
               "elf": str(elf.relative_to(ROOT)), "windows": {}}
    for wname, window in opts["windows"].items():
        tsvs = []
        for n in (1, 2):
            tsv = d / f"{wname}-{n}.tsv"
            _, out, stops = qemu(elf, d / f"run-{wname}-{n}", ["-plugin", ",".join(
                [str(plugin), "execs=on", f"out={tsv}", *window_args(elf, window)])], d / f"qemu-{wname}-{n}.log",
                opts)
            if not ended(opts, out, stops):
                sys.exit(f"runs: {name} {wname} run {n} did not end well (stops {stops!r}, output {out[-200:]!r})")
            tsvs.append(tsv)
        same = filecmp.cmp(tsvs[0], tsvs[1], shallow=False)
        args = [sys.executable, "-I", HERE / "count.py", tsvs[0], "--elf", elf, "--objdump", OBJDUMP, "--json"]
        args += [a for f in opts["switch"] for a in ("--switch", f)]
        args += [a for f in opts["exceptions"] for a in ("--exception", f)]
        args += [a for g in opts["groups"] for a in ("--group", g)]
        counts = json.loads(run(args).stdout)
        check = run([sys.executable, "-I", SPIKE / "analyze.py", tsvs[0], "--elf", elf, "--objdump", OBJDUMP],
                    log=d / f"analyze-{wname}.log").stdout.splitlines()
        summary["windows"][wname] = {"window": window, "identical_runs": same, "output": out.strip()[-400:],
                                     "site_check": next(x for x in check if x.startswith("check:")), **counts}
        if name.startswith("zephyr-"):  # run 1: the register accesses by class
            summary["windows"][wname]["registers"] = json.loads(run(
                [sys.executable, "-I", HERE / "zephyr/registers.py", tsvs[0], "--elf", elf, "--objdump", OBJDUMP,
                 "--json"], log=d / f"registers-{wname}.log").stdout)
    # the whole run: access-counts.so's total against libmem.so's
    libmem = OUT / "libmem.so"
    tsv = d / "all.tsv"
    qemu(elf, d / "run-all", ["-plugin", f"{plugin},window=all,out={tsv}", "-plugin", f"{libmem},inline=on",
                              "-d", "plugin", "-D", d / "libmem.txt"], d / "qemu-all.log", opts)
    ours = sum(int(line.split("\t")[4]) for line in tsv.read_text().splitlines() if not line.startswith("#"))
    theirs = [line for line in (d / "libmem.txt").read_text().splitlines() if "mem accesses" in line]
    summary["whole_run"] = {"access_counts": ours, "libmem": theirs[-1] if theirs else None,
                            "agree": bool(theirs) and theirs[-1].split()[-1] == str(ours)}
    (d / "summary.json").write_text(json.dumps(summary, indent=1) + "\n")
    return summary


def plugins():
    OUT.mkdir(parents=True, exist_ok=True)
    glib = run(["pkg-config", "--cflags", "--libs", "glib-2.0"]).stdout.split()
    inc = f"-I{QEMU_INCLUDE}"
    run(["gcc", "-O2", "-Wall", "-shared", "-fPIC", inc, "-o", OUT / "libaccess-counts.so", SPIKE / "access-counts.c",
         *glib])
    mem = OUT / "qemu-11.1.2/tests/tcg/plugins/mem.c"
    if not mem.exists():
        sys.exit(f"runs: no {mem}; README.md extracts it from the pinned QEMU archive")
    run(["gcc", "-O2", "-Wall", "-shared", "-fPIC", inc, "-o", OUT / "libmem.so", mem, *glib])
    run(["gcc", "-O2", "-Wall", "-shared", "-fPIC", inc, "-o", OUT / "libpace.so", HERE / "zephyr/pace.c", *glib])
    print(f"built {OUT / 'libaccess-counts.so'}, {OUT / 'libmem.so'}, and {OUT / 'libpace.so'}")


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("command", choices=["plugins", "build", "all"])
    ap.add_argument("programs", nargs="*")
    ap.add_argument("--opt", default="Os", choices=["Os", "O2", "Os-newlib"])
    a = ap.parse_args()
    if a.command == "plugins":
        return plugins()
    # without names, runs 2 and 3: run 1's programs need the container's build first and don't take --opt
    for name in a.programs or [p for p in PROGRAMS if not p.startswith("zephyr-")]:
        if name not in PROGRAMS:
            sys.exit(f"runs: no program {name}; one of {', '.join(PROGRAMS)}")
        if a.command == "build":
            print(build(name, a.opt)[0])
        else:
            print(json.dumps(measure(name, a.opt), indent=1), flush=True)


main()
