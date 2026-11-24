"""`./x hook stop` on a closed output pipe: it ends quietly with the hook's exit code (tooling guidelines)."""
import json, os, pathlib, subprocess, tempfile, unittest

X = pathlib.Path(__file__).resolve().parents[2] / "x"
# a main session's stop with a running shell task: the hook writes a system message on stdout
MAIN_STOP = json.dumps({"hook_event_name": "Stop", "stop_hook_active": False, "background_tasks": [
    {"id": "bshell0001", "type": "shell", "status": "running", "description": "Run the gate", "command": "sleep 600"}]})


def closed_pipe():
    """The write end of a pipe whose read end is closed."""
    read, write = os.pipe()
    os.close(read)
    return write


class ClosedPipeTest(unittest.TestCase):
    def x_hook_stop(self, stdin, **streams):
        with tempfile.TemporaryDirectory() as tmp:
            return subprocess.run([str(X), "hook", "stop"], input=stdin.encode(), cwd=tmp, timeout=120, **streams)

    def test_a_closed_stdout_ends_quietly(self):
        out = closed_pipe()
        try:
            r = self.x_hook_stop(MAIN_STOP, stdout=out, stderr=subprocess.PIPE)
        finally:
            os.close(out)
        self.assertEqual((r.returncode, r.stderr.decode()), (0, ""))

    def test_a_closed_stderr_ends_quietly(self):
        err = closed_pipe()
        try:
            r = self.x_hook_stop("not json", stdout=subprocess.PIPE, stderr=err)
        finally:
            os.close(err)
        self.assertEqual((r.returncode, r.stdout.decode()), (0, ""))


if __name__ == "__main__":
    unittest.main()
