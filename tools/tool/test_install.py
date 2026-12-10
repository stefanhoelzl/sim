"""A tool's install on first use (install.py): two processes that call one tool module's path() at once install it
once, under the tool's lock. Guards: two worktrees racing on one tool in the shared cache, each unpacking over the
other or both downloading."""
import io, pathlib, shutil, subprocess, sys, tarfile, unittest

HERE = pathlib.Path(__file__).resolve().parent
WORK = HERE.parents[1] / "target/tool-tests/install"
# One process: waits for the file `go`, then prints machete.path() of the cache CACHE, with fetch.fetch replaced by
# one that notes each call in `fetches`, takes its time, and returns the archive ARCHIVE.
CALLER = """
import pathlib, sys, time
sys.dont_write_bytecode = True
sys.path.insert(0, sys.argv[1])
from tool import fetch, machete
work = pathlib.Path(sys.argv[2])
def fake(name, cache=None):
    with open(work / "fetches", "a") as f:
        f.write(name + "\\n")
    time.sleep(0.5)
    return work / "archive.tar.gz"
fetch.fetch = fake
while not (work / "go").exists():
    time.sleep(0.01)
print(machete.path(work / "cache"))
"""


class ConcurrentTest(unittest.TestCase):
    def test_two_callers_at_once_install_once(self):
        shutil.rmtree(WORK, ignore_errors=True)
        WORK.mkdir(parents=True)
        data = b"#!/bin/sh\necho machete\n"
        with tarfile.open(WORK / "archive.tar.gz", "w:gz") as tar:
            info = tarfile.TarInfo("cargo-machete-x/cargo-machete")
            info.size, info.mode = len(data), 0o755
            tar.addfile(info, io.BytesIO(data))
        callers = [subprocess.Popen([sys.executable, "-B", "-c", CALLER, HERE.parent, WORK], stdin=subprocess.DEVNULL,
                                    stdout=subprocess.PIPE, text=True) for _ in range(2)]
        (WORK / "go").touch()
        out = [p.communicate(timeout=60)[0].strip() for p in callers]
        self.assertEqual([p.returncode for p in callers], [0, 0])
        self.assertEqual(out[0], out[1])
        self.assertEqual((WORK / "fetches").read_text(), "cargo-machete\n")
        program = pathlib.Path(out[0])
        self.assertEqual(program, WORK / "cache/bin/cargo-machete")
        self.assertEqual(program.read_bytes(), data)
        self.assertTrue(program.with_name("cargo-machete.version").is_file())


if __name__ == "__main__":
    unittest.main()
