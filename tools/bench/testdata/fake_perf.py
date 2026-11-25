"""A fake `perf` for test_bench.py: the part of `perf stat` the harness uses.

  fake_perf.py stat -e EVENT -x, -o FILE -D -1 --control fifo:CTL,ACK -- CMD...

It runs CMD and answers each `enable` and `disable` on CTL with `ack` on ACK, as perf does (`ack\\n` and a NUL), after
a delay (ENABLE_DELAY, DISABLE_DELAY), and appends a line to the file `acks` of its working directory just before
each ack. It counts 1000 for each enable followed by its disable, and 7 for counters still enabled at the end (a
harness that never disables, or swaps the two); FILE gets one CSV line with the count, or `<not counted>` when the
counters were never enabled. With FAKE_PERF_IGNORE_ENABLE set it acknowledges `enable` without enabling, like a perf
that never applied it.
"""
import os, pathlib, subprocess, sys, threading, time

ENABLE_DELAY = 0.3  # seconds before the ack of `enable`
DISABLE_DELAY = 0.05  # seconds before the ack of `disable`
args = sys.argv[1:]
out = args[args.index("-o") + 1]
ctl, ack = args[args.index("--control") + 1].removeprefix("fifo:").split(",")
cmd = args[args.index("--") + 1:]
state = {"enabled": False, "ever": False, "count": 0}


def serve():
    with open(ctl, "rb", buffering=0) as c, open(ack, "wb", buffering=0) as a:
        line = b""
        while byte := c.read(1):
            line += byte
            if byte != b"\n":
                continue
            if line == b"enable\n" and not os.environ.get("FAKE_PERF_IGNORE_ENABLE"):
                state.update(enabled=True, ever=True)
            elif line == b"disable\n" and state["enabled"]:
                state.update(enabled=False, count=state["count"] + 1000)
            time.sleep(ENABLE_DELAY if line == b"enable\n" else DISABLE_DELAY)
            with open("acks", "a") as f:
                f.write(line.decode())
            line = b""
            a.write(b"ack\n\0")


threading.Thread(target=serve, daemon=True).start()
code = subprocess.run(cmd).returncode
count = state["count"] + (7 if state["enabled"] else 0)
pathlib.Path(out).write_text(f"{count if state['ever'] else '<not counted>'},,instructions:u,0,100.00,,\n")
sys.exit(code)
