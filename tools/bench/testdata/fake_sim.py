"""A fake simulator for test_bench.py: it speaks the harness's stop protocol (bench.py) in its working directory.

  fake_sim.py STOPS R0 OUTPUT

Its main thread is named `sim-main`; a second thread, `sim-emu`, starts first and sleeps (the two threads the attached
perf counts apart). For each character of STOPS it writes that character to the FIFO `stop` and waits for one byte on
the FIFO `go`; after the go of a '1' or '2' the fake perf's file `acks` must hold a line for each of them so far (the go
came after perf's ack), and after the go of a '1' it runs for WINDOW seconds. Then it writes OUTPUT to `out.bin` and
R0 to `r0.bin` (4 bytes, little-endian), or "go before the ack" and r0 = 2 when a go came early; prints
`cycles 1600000`; exits 0.
"""
import ctypes, pathlib, sys, threading, time

WINDOW = 0.2  # seconds between the go of '1' and the stop '2'
PR_SET_NAME = 15
libc = ctypes.CDLL(None)


def name(text):
    libc.prctl(PR_SET_NAME, text.encode(), 0, 0, 0)


def emu(named):
    name("sim-emu")
    named.set()
    time.sleep(3600)


named = threading.Event()
threading.Thread(target=emu, args=(named,), daemon=True).start()
named.wait()
name("sim-main")
stops, r0, output = sys.argv[1], int(sys.argv[2]), sys.argv[3]
triggers, early = 0, False
with open("stop", "wb", buffering=0) as stop, open("go", "rb", buffering=0) as go:
    for c in stops:
        stop.write(c.encode())
        if go.read(1) == b"":
            sys.exit("fake_sim: go closed")
        if c in "12":
            triggers += 1
            acks = pathlib.Path("acks")
            early |= len(acks.read_text().splitlines() if acks.exists() else []) < triggers
        if c == "1":
            time.sleep(WINDOW)
if early:
    output, r0 = "go before the ack\n", 2
pathlib.Path("out.bin").write_bytes(output.encode())
pathlib.Path("r0.bin").write_bytes(r0.to_bytes(4, "little"))
print("cycles 1600000", flush=True)
