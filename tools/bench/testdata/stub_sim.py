"""A stub simulator for test_wall_time.py: it speaks the stop protocol (core.py) in its working directory.

  stub_sim.py STOPS WINDOW [R0 [OUTPUT]]

It sleeps 0.3 s before the first stop and 0.3 s after the stop `2`, and WINDOW seconds after the go of `1`. Then it
leaves R0 in r0.bin and OUTPUT in out.bin, prints its CPUs and `cycles 1600000`, and exits 0."""
import os, pathlib, sys, time

OUTSIDE = 0.3  # seconds
stops, window = sys.argv[1], float(sys.argv[2])
r0, output = int((sys.argv[3:4] or ["1"])[0]), (sys.argv[4:5] or ["verify_benchmark: 1\n"])[0]
time.sleep(OUTSIDE)
pathlib.Path("out.bin").write_text(output)
pathlib.Path("r0.bin").write_bytes(r0.to_bytes(4, "little"))
with open("stop", "wb", buffering=0) as stop, open("go", "rb", buffering=0) as go:
    for c in stops:
        stop.write(c.encode())
        if go.read(1) == b"":
            sys.exit("stub_sim: go closed")
        if c == "1":
            time.sleep(window)
        elif c == "2":
            time.sleep(OUTSIDE)
print(f"cpus {sorted(os.sched_getaffinity(0))}\ncycles 1600000", flush=True)
