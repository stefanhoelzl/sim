"""A fake `perf` for test_bench.py: the part of `perf stat` the harness uses.

  fake_perf.py stat -e EVENTS -x, -o FILE -D -1 --control fifo:CTL,ACK -- CMD...
  fake_perf.py stat --per-thread -p PID -e EVENTS -x, -o FILE -D -1 --control fifo:CTL,ACK

The first form runs CMD; the second, the attached perf, waits until the process PID has ended. Both answer each
`enable` and `disable` on CTL with `ack` on ACK, as perf does (`ack\\n` and a NUL), after a delay (ENABLE_DELAY,
DISABLE_DELAY), and append a line to a file of their working directory just before each ack: `acks` for the first
form, `acks-attached` for the second. The first form counts 1000 instructions for each enable followed by its
disable, and 7 for counters still enabled at the end (a harness that never disables, or swaps the two), and 250 ms
of task-clock; FILE gets a CSV line for each, or `<not counted>` when the counters were never enabled. The attached
perf writes the per-thread form of the recorded real output (testdata/perf-per-thread.csv): for each thread of PID,
named when it starts, a `comm-tid` row per event, the main thread (tid = PID) with 600 instructions and 150 ms
per enable and disable, each other thread with 400 and 100 ms. Both count cycles as FAKE_PERF_GHZ (default 4.0)
times the task-clock. FAKE_PERF_IGNORE_ENABLE makes the first form, and
FAKE_PERF_ATTACHED_IGNORE_ENABLE the second, acknowledge `enable` without enabling, like a perf that never applied it.
"""
import os, pathlib, signal, subprocess, sys, threading, time

ENABLE_DELAY = 0.2  # seconds before the ack of `enable`; a swapped enable and disable keeps the window under 0.5 s
DISABLE_DELAY = 0.05  # seconds before the ack of `disable`
GHZ = float(os.environ.get("FAKE_PERF_GHZ", "4.0"))  # the clock its cycles show: cycles = GHZ x task-clock
args = sys.argv[1:]
out = args[args.index("-o") + 1]
ctl, ack = args[args.index("--control") + 1].removeprefix("fifo:").split(",")
attached = "-p" in args
ignore = os.environ.get("FAKE_PERF_ATTACHED_IGNORE_ENABLE" if attached else "FAKE_PERF_IGNORE_ENABLE")
state = {"enabled": False, "ever": False, "pairs": 0, "threads": {}, "interrupted": False}
# As real perf's: SIGINT only ends the wait, whenever it comes; the counts are then written.
signal.signal(signal.SIGINT, lambda *_: state.update(interrupted=True))


def threads(pid):
    """{tid: comm} of the process PID."""
    found = {}
    for task in pathlib.Path(f"/proc/{pid}/task").iterdir():
        try:
            found[int(task.name)] = (task / "comm").read_text().rstrip("\n")
        except (FileNotFoundError, ProcessLookupError):
            pass
    return found


def serve():
    with open(ctl, "rb", buffering=0) as c, open(ack, "wb", buffering=0) as a:
        line = b""
        while byte := c.read(1):
            line += byte
            if byte != b"\n":
                continue
            if line == b"enable\n" and not ignore:
                state.update(enabled=True, ever=True)
            elif line == b"disable\n" and state["enabled"]:
                state.update(enabled=False, pairs=state["pairs"] + 1)
            time.sleep(ENABLE_DELAY if line == b"enable\n" else DISABLE_DELAY)
            with open("acks-attached" if attached else "acks", "a") as f:
                f.write(line.decode())
            line = b""
            a.write(b"ack\n\0")


def ended(pid):
    try:
        return pathlib.Path(f"/proc/{pid}/stat").read_text().rsplit(")", 1)[1].split()[0] in "ZX"
    except (FileNotFoundError, ProcessLookupError):
        return True


if attached:
    pid = int(args[args.index("-p") + 1])
    state["threads"] = threads(pid)
    threading.Thread(target=serve, daemon=True).start()
    while not ended(pid) and not state["interrupted"]:
        time.sleep(0.02)
    rows = {"instructions:u": [], "cycles:u": [], "task-clock:u": []}
    for tid, comm in sorted(state["threads"].items()):
        instr, ms = (600, 150) if tid == pid else (400, 100)
        instr, ms = instr * state["pairs"] + (7 if state["enabled"] else 0), ms * state["pairs"]
        values = {"instructions:u": instr, "cycles:u": round(ms * 1e6 * GHZ), "task-clock:u": f"{ms:.2f}"}
        for event, value in values.items():
            value = value if state["ever"] else "<not counted>"
            unit = "msec" if event == "task-clock:u" else ""
            rows[event].append(f"{comm}-{tid},{value},{unit},{event},0,100.00,,")
    pathlib.Path(out).write_text("# started on Wed Nov 25 11:08:00 2026\n\n"
                                 + "".join(f"{r}\n" for event_rows in rows.values() for r in event_rows))
    sys.exit(0)
cmd = args[args.index("--") + 1:]
threading.Thread(target=serve, daemon=True).start()
code = subprocess.run(cmd).returncode
count = 1000 * state["pairs"] + (7 if state["enabled"] else 0)
value = count if state["ever"] else "<not counted>"
clock = "250.00" if state["ever"] else "<not counted>"  # ms of CPU time, the task-clock line real perf writes
cycles = round(250e6 * GHZ) if state["ever"] else "<not counted>"
pathlib.Path(out).write_text(f"{value},,instructions:u,0,100.00,,\n{cycles},,cycles:u,0,100.00,,\n"
                             f"{clock},msec,task-clock,0,100.00,,\n")
sys.exit(code)
