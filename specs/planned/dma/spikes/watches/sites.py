"""sites.py MAP...: per block map of the profile runner: blocks, bytes of code, and inline memory tests (lea ecx, [rax - base])."""
import sys
for path in sys.argv[1:]:
    blocks = bytes_ = sites = 0
    for line in open(path):
        f = line.split()
        if f[0] == "block":
            code = bytes.fromhex(f[4]); blocks += 1; bytes_ += len(code); sites += code.count(b"\x8d\x88")
    print(path.split("/")[-2], "blocks", blocks, "bytes", bytes_, "tests", sites)
