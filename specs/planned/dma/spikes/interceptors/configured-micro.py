"""micro.py BIN: host instructions of one access of the core by the helper, the fast path off, the loop's share included."""
import pathlib, re, subprocess, sys
here = pathlib.Path(__file__).resolve().parent
S, W, D = "20000100", "40000404", "40000804"
cases = [("SRAM, a chip that lists none", "0", S), ("SRAM, one listed, nothing configured", "1", S),
 ("SRAM, a range in another page", "1", S, "20001000:100"), ("SRAM, on its page, not met", "1", S, "20000200:100"),
 ("SRAM, met, the catch-up empty", "1", S, "20000100:100"), ("SRAM, two listed, one met", "2", S, "20000100:100"), ("SRAM, two met", "2", S, "20000100:2", "20000102:2"),
 ("a register's callback, a chip that lists none", "0", W), ("a register's callback, nothing configured", "1", W), ("a register's callback, range elsewhere", "1", W, "20001000:100"),
 ("the model's own register, a chip that lists none", "0", D), ("the model's own register, nothing configured", "1", D), ("the model's own register, a range stands", "1", D, "20001000:100")]
for name, n, at, *ranges in cases:
    row = []
    for way in ("read", "write"):
        if at == D and way == "write": continue
        out = here/"cg"/"micro"; out.parent.mkdir(exist_ok=True)
        r = subprocess.run(["valgrind", "-q", "--tool=callgrind", "--smc-check=all", "--toggle-collect=*x_micro::window*", f"--callgrind-out-file={out}", sys.argv[1], n, at, way, *ranges], capture_output=True, text=True, timeout=600)
        if r.returncode: sys.exit(r.stderr[-800:])
        row.append((int(re.search(r"^(?:totals|summary): (\d+)", out.read_text(), re.M)[1]) / 40000, re.search(r"calls (\d+)", r.stdout)[1]))
    print(f"{name:52}" + "".join(f"{x:9.1f} ({c})" for x, c in row))
