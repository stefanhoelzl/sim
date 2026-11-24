"""The error paths of `./x tools` and `./x cargo` that test_native.py and test_native_unicorn.py leave out, the CPU
weight's conversion, the cargo registry's path, and the lock of the Unicorn build."""
import contextlib, errno, hashlib, importlib.machinery, importlib.util, io, os, pathlib, subprocess, tarfile, tempfile
import threading, unittest, zipfile
from unittest import mock

ROOT = pathlib.Path(__file__).resolve().parents[2]
loader = importlib.machinery.SourceFileLoader("x_script", str(ROOT / "x"))
spec = importlib.util.spec_from_loader("x_script", loader)
x = importlib.util.module_from_spec(spec)
loader.exec_module(x)


class CpuWeightTest(unittest.TestCase):
    def test_the_ends_and_the_default_of_crun(self):
        # crun's convert_shares_to_weight maps the cgroup v1 range [2, 262144] onto the v2 range [1, 10000].
        self.assertEqual([x.cpu_weight(s) for s in (2, 1024, 262144)], [1, 100, 10000])


class ScopeTest(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.base = pathlib.Path(tmp.name)
        meminfo = self.base / "meminfo"
        meminfo.write_text("MemTotal:       33554432 kB\n")
        for patch in (mock.patch.object(x.polite_memory_bytes, "__defaults__", (str(meminfo),)),
                      mock.patch.object(x, "CACHE", self.base / ".cache/sim-dev")):
            patch.start()
            self.addCleanup(patch.stop)

    def test_the_scope_forbids_swap_as_the_polite_container_does(self):
        cmd = x.cargo_command(["build"], "u")
        self.assertIn(("-p", "MemorySwapMax=0"), list(zip(cmd, cmd[1:])))

    def test_no_path_in_the_caller_gives_the_tools_alone(self):
        self.assertEqual(x.cargo_env({})["PATH"], str(x.CACHE / "bin"))


class CargoRegistryTest(unittest.TestCase):
    def test_cargo_home_when_set(self):
        self.assertEqual(x.cargo_registry({"CARGO_HOME": "/c/cargo"}), pathlib.Path("/c/cargo/registry/src"))

    def test_the_default_cargo_home_otherwise(self):
        for environ in ({}, {"CARGO_HOME": ""}):
            with self.subTest(environ=environ):
                self.assertEqual(x.cargo_registry(environ), pathlib.Path.home() / ".cargo/registry/src")


class ReplaceDirTest(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        base = pathlib.Path(tmp.name)
        self.new, self.path = base / "new", base / "unicorn"
        for d, mark in ((self.new, "new"), (self.path, "old")):
            d.mkdir()
            (d / "VERSION").write_text(mark)

    def test_the_new_directory_replaces_the_old_one(self):
        x.replace_dir(self.new, self.path)
        self.assertEqual((self.path / "VERSION").read_text(), "new")
        self.assertEqual(sorted(p.name for p in self.path.parent.iterdir()), ["unicorn"])

    def fail_renames(self, failing):
        """os.rename with the renames whose source `failing` accepts failing as a full target directory would."""
        real = os.rename

        def rename(src, dst):
            if failing(pathlib.Path(src)):
                raise OSError(errno.ENOTEMPTY, os.strerror(errno.ENOTEMPTY), str(src), None, str(dst))
            real(src, dst)
        return mock.patch.object(x.os, "rename", rename)

    def assert_refused_with_the_old_in_place(self, failing):
        with self.fail_renames(failing), self.assertRaises(SystemExit) as cm:
            x.replace_dir(self.new, self.path)
        self.assertIsInstance(cm.exception.code, str)
        self.assertNotIn("\n", cm.exception.code)
        self.assertIn(str(self.path), cm.exception.code)
        self.assertEqual((self.path / "VERSION").read_text(), "old")
        self.assertEqual(sorted(p.name for p in self.path.parent.iterdir()), ["new", "unicorn"])

    def test_a_failed_rename_of_the_new_one_puts_the_old_one_back_with_one_line(self):
        self.assert_refused_with_the_old_in_place(lambda src: src == self.new)

    def test_a_failed_move_aside_leaves_the_old_one_with_one_line(self):
        self.assert_refused_with_the_old_in_place(lambda src: src == self.path)

    def test_a_failed_put_back_is_one_line_too(self):
        with self.fail_renames(lambda src: True), self.assertRaises(SystemExit) as cm:
            x.replace_dir(self.new, self.path)
        self.assertIsInstance(cm.exception.code, str)
        self.assertNotIn("\n", cm.exception.code)


# A fake cmake for the lock test: logs each step, takes a while to configure, and installs a .pc into the prefix.
SLOW_CMAKE = r"""#!/bin/sh
echo "$1" >> "$FAKE_DIR/calls"
case "$1" in
  -S) for a in "$@"; do case "$a" in -DCMAKE_INSTALL_PREFIX=*) echo "${a#*=}" > "$4/prefix" ;; esac; done
      sleep 0.3 ;;
  --install) p=$(cat "$2/prefix"); mkdir -p "$p/lib/pkgconfig"; echo "Name: unicorn" > "$p/lib/pkgconfig/unicorn.pc" ;;
esac
"""


class BuildLockTest(unittest.TestCase):
    def test_two_builds_at_once_run_one_after_the_other_and_the_second_does_nothing(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        base = pathlib.Path(tmp.name)
        (base / "bin").mkdir()
        (base / "bin/cmake").write_text(SLOW_CMAKE)
        (base / "bin/cmake").chmod(0o755)
        dest, errors = base / "native/unicorn", []

        def build():
            try:
                x.build_unicorn(base, dest, "2.1.3")
            except BaseException as e:  # a failure in a thread reaches the assertion below, not stderr
                errors.append(e)

        env = {"PATH": f"{base / 'bin'}{os.pathsep}{os.environ.get('PATH', '/usr/bin:/bin')}", "FAKE_DIR": str(base)}
        with mock.patch.dict(os.environ, env), contextlib.redirect_stdout(io.StringIO()):
            threads = [threading.Thread(target=build) for _ in range(2)]
            for th in threads:
                th.start()
            for th in threads:
                th.join()
        self.assertEqual(errors, [])
        self.assertEqual((base / "calls").read_text().split(), ["-S", "--build", "--install"])
        self.assertEqual((dest / "VERSION").read_text(), "2.1.3\n")


class ProgramTest(unittest.TestCase):
    def archive(self, *names):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        path = pathlib.Path(tmp.name) / "a.tar.gz"
        with tarfile.open(path, "w:gz") as tar:
            for name in names:
                info = tarfile.TarInfo(name)
                info.size = len(name)
                tar.addfile(info, io.BytesIO(name.encode()))
        return path

    def test_the_program_is_found_in_a_subdirectory(self):
        self.assertEqual(x.program("tool", self.archive("README", "d/tool")), b"d/tool")

    def test_an_archive_without_exactly_one_program_refuses(self):
        for names in ((), ("a/tool", "b/tool")):
            with self.subTest(names=names), self.assertRaises(SystemExit) as cm:
                x.program("tool", self.archive("README", *names))
            self.assertIn(f"holds {len(names)} files named tool", cm.exception.code)


class CargoFailureTest(unittest.TestCase):
    def setUp(self):
        patch = mock.patch.object(x, "cargo_command", return_value=["no-such-systemd-run-here", "cargo"])
        patch.start()
        self.addCleanup(patch.stop)

    def test_a_missing_systemd_run_is_one_line_and_exit_1(self):
        with mock.patch("sys.stderr", new_callable=io.StringIO) as err:
            self.assertEqual(x.cargo_code(["build"]), 1)
        self.assertEqual(err.getvalue().strip().count("\n"), 0)
        self.assertIn("x cargo: no-such-systemd-run-here", err.getvalue())

    def test_a_failed_stop_is_one_line(self):
        for failure in (OSError("no systemctl"), subprocess.TimeoutExpired("systemctl", 60)):
            with self.subTest(failure=type(failure).__name__), \
                    mock.patch.object(x.subprocess, "run", side_effect=failure), \
                    mock.patch("sys.stderr", new_callable=io.StringIO) as err:
                x.stop_scope("u")
            self.assertEqual(err.getvalue().strip().count("\n"), 0)
            self.assertIn("x cargo: stopping u.scope failed", err.getvalue())


class ToolsOrderTest(unittest.TestCase):
    def test_a_missing_vale_download_leaves_bin_as_it_was(self):
        """`./x tools` checks Vale's downloads before install_tools writes bin/, as it checks Unicorn's source."""
        with tempfile.TemporaryDirectory() as tmp:
            cache = pathlib.Path(tmp)
            zipped = io.BytesIO()
            with zipfile.ZipFile(zipped, "w") as z:
                z.writestr("Google/Latin.yml", "rule\n")
            entries = []
            for name, file, data in (("vale-google", "Google.zip", zipped.getvalue()),
                                     ("hunspell-en-us-dic", "en_US.dic", b"dic\n"), ("hunspell-en-us-aff", "en_US.aff", None)):
                (cache / f"dl/{name}-1").mkdir(parents=True)
                if data is not None:
                    (cache / f"dl/{name}-1/{file}").write_bytes(data)
                entries.append({"name": name, "version": "1", "url": f"https://example.org/{file}",
                                "sha256": hashlib.sha256(data or b"").hexdigest()})
            (cache / "bin").mkdir()
            (cache / "bin/mold").write_text("old\n")
            install = mock.Mock(side_effect=lambda dl, bin_dir: (pathlib.Path(bin_dir) / "mold").write_text("new\n"))
            with mock.patch.object(x, "CACHE", cache), mock.patch.object(x.sys, "argv", ["x", "tools"]), \
                    mock.patch.multiple(x, vale_home_downloads=lambda _versions: entries, install_tools=install,
                                        unicorn_version=lambda _lock: "2.1.3",
                                        unicorn_source=lambda _version: pathlib.Path("/src"),
                                        build_unicorn=mock.Mock()), \
                    self.assertRaises(SystemExit) as cm:
                x.main()
            self.assertIn("hunspell-en-us-aff", cm.exception.code)
            install.assert_not_called()
            self.assertEqual((cache / "bin/mold").read_text(), "old\n")
            self.assertFalse((cache / "vale").exists())


if __name__ == "__main__":
    unittest.main()
