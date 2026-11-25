"""Renode's portable release on the STM32L552 platform of bench/firmware/targets/renode-l552: GDB stops at
Trigger_Handler, reads the BKPT at the stacked return address, and speaks the stop protocol through the shell. Its GDB
server listens on every address, so Renode runs in a user and network namespace with only the loopback, GDB joins it.
"""
import shutil, tomllib

import build
import core

NAME, TARGET, THREAD = "renode", "renode-l552", "bench.cpu[0]"  # run.resc's machine "bench", the repl's cpu
REPL = core.ROOT / "bench/firmware/targets/renode-l552/stm32l552-bench.repl"
GDB_PORT_BASE = 47300  # the GDB port: this plus the run's index modulo 1000
NETNS = ["unshare", "--user", "--map-root-user", "--net", "sh", "-c", 'ip link set lo up && exec "$@"', "sh"]
GDB = core.BIN / "arm-none-eabi-gdb"
COMMANDS = """set pagination off
set confirm off
target remote 127.0.0.1:{port}
break *{handler:#x}
commands
silent
set $f = (unsigned int *)$sp
set $i = *(unsigned short *)$f[6]
set $c = ($i & 0xff00) == 0xbe00 && ($i & 0xff) <= 2 ? '0' + ($i & 0xff) : 'f'
if $c == '1' || $c == '2'
eval "shell printf %c >stop; head -c 1 go >/dev/null", $c
continue
end
end
continue
dump binary memory out.bin &bench_out[0] &bench_out[bench_out_len]
dump binary value r0.bin (unsigned int)$f[0]
eval "shell printf %c >stop; head -c 1 go >/dev/null", $c
monitor quit
"""


def tree():
    """Renode's tree as `./x tools` installs it (env/versions.toml's renode-portable)."""
    downloads = tomllib.loads((core.ROOT / "env/versions.toml").read_text())["download"]
    return core.BIN.parent / f"native/renode-{next(d['version'] for d in downloads if d['name'] == 'renode-portable')}"


BINARY = tree() / "renode"


def command(elf, run_dir, index):
    port, files = GDB_PORT_BASE + index % 1000, run_dir.with_name(run_dir.name + ".renode")
    shutil.rmtree(files, ignore_errors=True)
    files.mkdir(parents=True)
    (files / "run.resc").write_text(f'mach create "bench"\nmachine LoadPlatformDescription @{REPL}\n'
                                    f"sysbus LoadELF @{elf}\nemulation SetGlobalAdvanceImmediately true\n"
                                    f"machine StartGdbServer {port}\n")
    (files / "cmds.gdb").write_text(COMMANDS.format(port=port, handler=core.symbol(elf, "Trigger_Handler") & ~1))
    gdb = [str(GDB), "-nx", "-batch", "-x", str(files / "cmds.gdb"), str(elf)]
    return ([*NETNS, BINARY, "--disable-gui", "-P", "-1", "--plain", "-e", f"include @{files / 'run.resc'}"],
            (lambda pid: ["nsenter", "--target", str(pid), "--user", "--net", "--preserve-credentials", *gdb],
             "GDB server with all CPUs started"),
            {**core.os.environ, "HOME": str(files)})


def key_parts():
    """What Renode's numbers depend on beyond the core and the ELF: its tree and libraries, the platform, GDB."""
    return {"files": {n: core.sha256(p) for n, p in sorted({"repl": REPL, **core.libraries(BINARY)}.items())},
            "tree": build.hash_tree(tree()), "gdb": core.run([GDB, "--version"]).splitlines()[0]}
