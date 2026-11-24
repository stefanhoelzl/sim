"""Native builds (feature 2, tasks 2 and 4): `./x tools`, `./x cargo`, and the linker script `tools/linker/cc-mold`.

The interface these tests fix, built against by the implementer:

In `x`:
- `native_tools(versions)`: reads the versions.toml at the path `versions` and returns the downloads of mold,
  cargo-nextest, cargo-llvm-cov, cargo-mutants, cargo-machete, cargo-deny, and vale, in that order, each a mapping with the
  keys `name`, `version`, `url`, and `sha256` (its `[[download]]` entry). A tool without an entry ends the process
  with a one-line `sys.exit` message that names it.
- `install_tools(dl, bin)`: takes its downloads from `native_tools(ROOT / "env/versions.toml")`, looked up as the
  module's global, so a test can patch it. Each archive is `dl/<name>-<version>/<file name of the url>`, the layout
  env/fetch.py leaves. It checks every archive's sha256 first; one missing or mismatching archive ends the process
  with a one-line `sys.exit` message naming the tool, before any change (`bin` isn't even created). Then it unpacks
  each tool so that `bin/<tool>` runs, and for mold also `bin/ld.mold`. A second run leaves the same `bin`.
- `vale_home_downloads(versions)`: like `native_tools`, the downloads of vale-google, hunspell-en-us-dic, and
  hunspell-en-us-aff, in that order; one without an entry is the same one-line `sys.exit` naming it.
- `install_vale_home(dl, home)`: Vale's home (the `home` docs.vale_check takes), from
  `vale_home_downloads(ROOT / "env/versions.toml")`, looked up as the module's global. Each file is
  `dl/<name>-<version>/<file name of the url>`, as for `install_tools`, and every sha256 is checked first: one missing
  or mismatching file ends the process with a one-line `sys.exit` message naming its download, before any change
  (`home` isn't even created). Then `home/styles/Google/` holds the `Google/` directory of the zip archive, and
  nothing else (a file of an earlier install that the archive lacks is gone), and `home/dictionaries/en_US.dic` and
  `en_US.aff` are the two dictionary files. A second run leaves the same `home`.
- `./x tools`: `install_tools(CACHE / "dl", CACHE / "bin")` and `install_vale_home(CACHE / "dl", CACHE / "vale")`,
  with `CACHE` looked up when the command runs, then the Unicorn build of test_native_unicorn.py.
- `cargo_command(argv, unit)`: the list `systemd-run --user --scope --unit <unit> -p MemoryMax=<polite_memory_bytes()>
  -p CPUWeight=100 ... <POLITE_PREFIX> cargo <argv>`. CPUWeight is CPU_SHARES (1024) as the cgroup v2 cpu.weight
  that a podman container with `--cpu-shares=1024` gets: 100 (crun 1.28, measured). A host too small for
  polite_memory_bytes refuses, as there.
- `cargo_env(base)`: a new mapping, `base` plus `CARGO_BUILD_JOBS=<polite_cpus()>` unless `base` sets it,
  and `CACHE / "bin"` first on PATH. It never sets PKG_CONFIG_PATH (the root `.cargo/config.toml` does, for plain
  cargo and `./x cargo` alike; test_native_unicorn.py). `base` stays unchanged.
- `./x cargo ARGS`: calls `link_unicorn_pc(ROOT, CACHE)` (test_native_unicorn.py), then runs
  `cargo_command(ARGS, <unit>)` in `cargo_env(os.environ)` and exits with its code. On SIGINT or SIGTERM it runs
  `systemctl --user stop <unit>.scope` and exits nonzero.

`tools/linker/cc-mold`: an executable script that execs `cc -B"$HOME/.cache/sim-dev/bin" "$@"`; the arguments pass
unchanged after the `-B` one, and the exit code is cc's.

Fixture: testdata/native/versions.toml is a copy of env/versions.toml at c78d93fae. The archives are built here,
with the member names of the real downloads in ~/.cache/sim-dev/dl/ (names only, the contents are small scripts).
"""
import hashlib, importlib.machinery, importlib.util, io, os, pathlib, signal, subprocess, sys, tarfile, tempfile
import time, tomllib, unittest, zipfile
from unittest import mock

ROOT = pathlib.Path(__file__).resolve().parents[2]
HERE = pathlib.Path(__file__).resolve().parent
FIXTURE = HERE / "testdata/native/versions.toml"
loader = importlib.machinery.SourceFileLoader("x_script", str(ROOT / "x"))
spec = importlib.util.spec_from_loader("x_script", loader)
x = importlib.util.module_from_spec(spec)
loader.exec_module(x)

TOOLS = ["mold", "cargo-nextest", "cargo-llvm-cov", "cargo-mutants", "cargo-machete", "cargo-deny", "vale"]
VALE_HOME = ["vale-google", "hunspell-en-us-dic", "hunspell-en-us-aff"]
WAIT = 30  # seconds a test waits for a process it started

# The members of each real archive, by tool: (path, kind, target) with kind "exe" (the tool's program), "file", or
# "link" (a symbolic link to target). Directories come from the paths.
LAYOUT = {
    "mold": [
        ("mold-3.0.0-x86_64-linux/bin/mold", "exe", None),
        ("mold-3.0.0-x86_64-linux/bin/ld.mold", "link", "mold"),
        ("mold-3.0.0-x86_64-linux/lib/mold/mold-wrapper.so", "file", None),
        ("mold-3.0.0-x86_64-linux/libexec/mold/ld", "link", "../../bin/mold"),
        ("mold-3.0.0-x86_64-linux/share/doc/mold/LICENSE", "file", None),
        ("mold-3.0.0-x86_64-linux/share/man/man1/mold.1", "file", None),
        ("mold-3.0.0-x86_64-linux/share/man/man1/ld.mold.1", "link", "mold.1"),
    ],
    "cargo-nextest": [("cargo-nextest", "exe", None)],
    "cargo-llvm-cov": [("cargo-llvm-cov", "exe", None)],
    "cargo-mutants": [("cargo-mutants", "exe", None)],
    "cargo-machete": [
        ("cargo-machete-v0.9.2-x86_64-unknown-linux-musl/README.md", "file", None),
        ("cargo-machete-v0.9.2-x86_64-unknown-linux-musl/LICENSE.md", "file", None),
        ("cargo-machete-v0.9.2-x86_64-unknown-linux-musl/cargo-machete", "exe", None),
    ],
    "cargo-deny": [
        ("cargo-deny-0.20.2-x86_64-unknown-linux-musl/README.md", "file", None),
        ("cargo-deny-0.20.2-x86_64-unknown-linux-musl/LICENSE-APACHE", "file", None),
        ("cargo-deny-0.20.2-x86_64-unknown-linux-musl/cargo-deny", "exe", None),
        ("cargo-deny-0.20.2-x86_64-unknown-linux-musl/LICENSE-MIT", "file", None),
    ],
    "vale": [("LICENSE", "file", None), ("README.md", "file", None), ("vale", "exe", None)],
}
# The members of the real Google.zip (vale-google 0.6.3), a sample of its rule files; each holds its own name.
GOOGLE_ZIP = ["Google/", "Google/GenderBias.yml", "Google/Latin.yml", "Google/meta.json", "Google/vocab.txt"]


def tempdir(test):
    tmp = tempfile.TemporaryDirectory()
    test.addCleanup(tmp.cleanup)
    return pathlib.Path(tmp.name)


def fields(download):
    return tuple(download[k] for k in ("name", "version", "url", "sha256"))


def fixture_entries():
    return {d["name"]: d for d in tomllib.loads(FIXTURE.read_text())["download"]}


def one_line(test, exc):
    """The message of a sys.exit refusal: a one-line string."""
    msg = exc.code
    test.assertIsInstance(msg, str)
    test.assertNotIn("\n", msg.strip())
    return msg


def write_tar(path, name):
    """The archive of tool `name` at `path`, its members as in LAYOUT; each program prints `<name> <args>`."""
    with tarfile.open(path, "w:gz") as tar:
        for member, kind, target in LAYOUT[name]:
            info = tarfile.TarInfo(member)
            if kind == "link":
                info.type, info.linkname = tarfile.SYMTYPE, target
                tar.addfile(info)
                continue
            data = (f'#!/bin/sh\necho "{name} $*"\n' if kind == "exe" else f"{member}\n").encode()
            info.size, info.mode = len(data), 0o755 if kind == "exe" else 0o644
            tar.addfile(info, io.BytesIO(data))


def snapshot(path):
    """Every entry below path: (relative path, kind, content or link target); None when path is missing."""
    if not os.path.lexists(path):
        return None
    out = []
    for p in sorted(path.rglob("*")):
        rel = str(p.relative_to(path))
        if p.is_symlink():
            out.append((rel, "link", os.readlink(p)))
        elif p.is_dir():
            out.append((rel, "dir", None))
        else:
            out.append((rel, "file", hashlib.sha256(p.read_bytes()).hexdigest(), os.access(p, os.X_OK)))
    return out


class NativeToolsTest(unittest.TestCase):
    def test_the_tools_in_order_with_their_pins(self):
        entries = fixture_entries()
        got = [fields(d) for d in x.native_tools(FIXTURE)]
        self.assertEqual(got, [fields(entries[name]) for name in TOOLS])

    def test_a_missing_tool_is_a_one_line_error_naming_it(self):
        text = FIXTURE.read_text()
        start = text.index('name = "cargo-machete"')
        block_start = text.rindex("[[download]]", 0, start)
        block_end = text.index("[[download]]", start)
        path = tempdir(self) / "versions.toml"
        path.write_text(text[:block_start] + text[block_end:])
        with self.assertRaises(SystemExit) as cm:
            x.native_tools(path)
        self.assertIn("cargo-machete", one_line(self, cm.exception))


    def test_the_vale_home_downloads_in_order_with_their_pins(self):
        entries = fixture_entries()
        self.assertEqual([fields(d) for d in x.vale_home_downloads(FIXTURE)],
                         [fields(entries[name]) for name in VALE_HOME])

    def test_a_missing_vale_home_entry_is_a_one_line_error_naming_it(self):
        text = FIXTURE.read_text()
        start = text.index('name = "vale-google"')
        block_start = text.rindex("[[download]]", 0, start)
        block_end = text.index("[[download]]", start)
        path = tempdir(self) / "versions.toml"
        path.write_text(text[:block_start] + text[block_end:])
        with self.assertRaises(SystemExit) as cm:
            x.vale_home_downloads(path)
        self.assertIn("vale-google", one_line(self, cm.exception))

class InstallToolsTest(unittest.TestCase):
    """install_tools on a download cache of fixture archives, its versions.toml with their sha256."""

    def setUp(self):
        base = tempdir(self)
        self.dl, self.bin = base / "dl", base / "bin"
        entries = fixture_entries()
        lines, self.archives = [], {}
        for name in [*TOOLS, "sccache"]:
            e = entries[name]
            d = self.dl / f"{e['name']}-{e['version']}"
            d.mkdir(parents=True)
            archive = self.archives[name] = d / e["url"].rsplit("/", 1)[1]
            sha = "0" * 64
            if name in LAYOUT:
                write_tar(archive, name)
                sha = hashlib.sha256(archive.read_bytes()).hexdigest()
            lines += ["[[download]]", f'name = "{e["name"]}"', f'version = "{e["version"]}"', f'url = "{e["url"]}"',
                      f'sha256 = "{sha}"', ""]
        self.versions = base / "versions.toml"
        self.versions.write_text("\n".join(lines))
        real = x.native_tools
        patch = mock.patch.object(x, "native_tools", lambda _path: real(self.versions))
        patch.start()
        self.addCleanup(patch.stop)

    def archive(self, name):
        return self.archives[name]

    def assert_tools_run(self):
        for tool in [*TOOLS, "ld.mold"]:
            with self.subTest(tool=tool):
                out = subprocess.run([str(self.bin / tool), "--version"], capture_output=True, text=True,
                                     timeout=WAIT, check=True).stdout
                self.assertEqual(out, f"{'mold' if tool == 'ld.mold' else tool} --version\n")

    def test_each_tool_runs_from_bin(self):
        x.install_tools(self.dl, self.bin)
        self.assert_tools_run()

    def test_a_second_run_leaves_the_same_result(self):
        x.install_tools(self.dl, self.bin)
        first = snapshot(self.bin)
        x.install_tools(self.dl, self.bin)
        self.assertEqual(snapshot(self.bin), first)
        self.assert_tools_run()

    def test_a_mismatching_archive_refuses_before_the_first_change(self):
        with open(self.archive("cargo-deny"), "ab") as f:
            f.write(b"\0")
        with self.assertRaises(SystemExit) as cm:
            x.install_tools(self.dl, self.bin)
        self.assertIn("cargo-deny", one_line(self, cm.exception))
        self.assertIsNone(snapshot(self.bin))

    def test_a_missing_archive_refuses_before_the_first_change(self):
        self.archive("cargo-mutants").unlink()
        with self.assertRaises(SystemExit) as cm:
            x.install_tools(self.dl, self.bin)
        self.assertIn("cargo-mutants", one_line(self, cm.exception))
        self.assertIsNone(snapshot(self.bin))

    def test_a_refusal_leaves_an_installed_bin_as_it_was(self):
        x.install_tools(self.dl, self.bin)
        before = snapshot(self.bin)
        with open(self.archive("mold"), "ab") as f:
            f.write(b"\0")
        with self.assertRaises(SystemExit) as cm:
            x.install_tools(self.dl, self.bin)
        self.assertIn("mold", one_line(self, cm.exception))
        self.assertEqual(snapshot(self.bin), before)


class ValeHomeTest(unittest.TestCase):
    """install_vale_home on a download cache of fixture files, its versions.toml with their sha256."""

    def setUp(self):
        base = tempdir(self)
        self.dl, self.home = base / "dl", base / "vale"
        entries = fixture_entries()
        lines, self.files = [], {}
        for name in VALE_HOME:
            e = entries[name]
            d = self.dl / f"{e['name']}-{e['version']}"
            d.mkdir(parents=True)
            path = self.files[name] = d / e["url"].rsplit("/", 1)[1]
            if name == "vale-google":
                with zipfile.ZipFile(path, "w") as z:
                    for member in GOOGLE_ZIP:
                        z.writestr(member, "" if member.endswith("/") else f"{member}\n")
            else:
                path.write_text(f"{name}\n")
            sha = hashlib.sha256(path.read_bytes()).hexdigest()
            lines += ["[[download]]", f'name = "{e["name"]}"', f'version = "{e["version"]}"', f'url = "{e["url"]}"',
                      f'sha256 = "{sha}"', ""]
        self.versions = base / "versions.toml"
        self.versions.write_text("\n".join(lines))
        real = x.vale_home_downloads
        patch = mock.patch.object(x, "vale_home_downloads", lambda _path: real(self.versions))
        patch.start()
        self.addCleanup(patch.stop)

    def assert_home(self):
        google = self.home / "styles/Google"
        self.assertEqual(sorted(p.name for p in google.iterdir()), ["GenderBias.yml", "Latin.yml", "meta.json", "vocab.txt"])
        self.assertEqual((google / "Latin.yml").read_text(), "Google/Latin.yml\n")
        self.assertEqual((self.home / "dictionaries/en_US.dic").read_text(), "hunspell-en-us-dic\n")
        self.assertEqual((self.home / "dictionaries/en_US.aff").read_text(), "hunspell-en-us-aff\n")

    def test_the_style_and_the_dictionaries_land_in_the_home(self):
        x.install_vale_home(self.dl, self.home)
        self.assert_home()

    def test_a_second_run_leaves_the_same_home(self):
        x.install_vale_home(self.dl, self.home)
        first = snapshot(self.home)
        x.install_vale_home(self.dl, self.home)
        self.assertEqual(snapshot(self.home), first)

    def test_a_rule_file_of_an_earlier_install_goes(self):
        x.install_vale_home(self.dl, self.home)
        (self.home / "styles/Google/Old.yml").write_text("old\n")
        x.install_vale_home(self.dl, self.home)
        self.assert_home()

    def test_a_mismatching_file_refuses_before_the_first_change(self):
        for name in VALE_HOME:
            with self.subTest(name=name):
                data = self.files[name].read_bytes()
                self.files[name].write_bytes(data + b"\0")
                with self.assertRaises(SystemExit) as cm:
                    x.install_vale_home(self.dl, self.home)
                self.assertIn(name, one_line(self, cm.exception))
                self.assertIsNone(snapshot(self.home))
                self.files[name].write_bytes(data)

    def test_a_missing_file_refuses_before_the_first_change(self):
        self.files["hunspell-en-us-aff"].unlink()
        with self.assertRaises(SystemExit) as cm:
            x.install_vale_home(self.dl, self.home)
        self.assertIn("hunspell-en-us-aff", one_line(self, cm.exception))
        self.assertIsNone(snapshot(self.home))

    def test_a_refusal_leaves_an_installed_home_as_it_was(self):
        x.install_vale_home(self.dl, self.home)
        before = snapshot(self.home)
        with open(self.files["vale-google"], "ab") as f:
            f.write(b"\0")
        with self.assertRaises(SystemExit) as cm:
            x.install_vale_home(self.dl, self.home)
        self.assertIn("vale-google", one_line(self, cm.exception))
        self.assertEqual(snapshot(self.home), before)


class ToolsCommandTest(unittest.TestCase):
    def run_main(self, *argv):
        with mock.patch.object(sys, "argv", ["x", *argv]):
            x.main()

    def test_tools_installs_from_the_download_cache_into_its_bin(self):
        """The installs and builds are stand-ins, and `checked_download` (the sha256 check) passes; the toolchains'
        own tests are in test_native_tools.py."""
        cache, src = tempdir(self), pathlib.Path("/registry/unicorn-engine-2.1.3")
        calls = mock.Mock()
        calls.install_tools.return_value = []
        calls.unicorn_version.return_value = "2.1.3"
        calls.unicorn_source.return_value = src
        calls.checked_download.side_effect = lambda dl, d: pathlib.Path(dl) / d["name"]
        installs = ["install_tools", "install_vale_home", "install_arm_toolchain", "build_qemu", "build_testfloat",
                    "build_unicorn"]
        with mock.patch.object(x, "CACHE", cache), \
                mock.patch.multiple(x, **{name: getattr(calls, name) for name in [
                    *installs, "unicorn_version", "unicorn_source", "checked_download"]}):
            self.run_main("tools")
        calls.install_tools.assert_called_once_with(cache / "dl", cache / "bin")
        calls.install_vale_home.assert_called_once_with(cache / "dl", cache / "vale")
        for name in ("install_arm_toolchain", "build_qemu", "build_testfloat"):
            getattr(calls, name).assert_called_once_with(cache / "dl", cache / "native", cache / "bin")
        calls.build_unicorn.assert_called_once_with(src, cache / "native/unicorn", "2.1.3")
        names = [c[0] for c in calls.mock_calls]
        self.assertLess(names.index("install_tools"), names.index("build_unicorn"))
        checked = {c.args[1]["name"] for c in calls.checked_download.call_args_list}
        self.assertLessEqual({*TOOLS, *VALE_HOME, "arm-gnu-toolchain", "qemu-src", "berkeley-softfloat",
                              "berkeley-testfloat"}, checked)
        last_check = max(i for i, n in enumerate(names) if n == "checked_download")
        self.assertLess(last_check, min(names.index(name) for name in installs),
                        "a download was checked after the first change")


class CargoCommandTest(unittest.TestCase):
    def setUp(self):
        self.base = tempdir(self)
        self.meminfo = self.base / "meminfo"
        self.meminfo.write_text("MemTotal:       33554432 kB\nMemFree:         1000000 kB\n")  # 32 GiB
        for patch in (mock.patch.object(x.polite_memory_bytes, "__defaults__", (str(self.meminfo),)),
                      mock.patch.object(x.os, "cpu_count", return_value=16),
                      mock.patch.object(x, "CACHE", self.base / ".cache/sim-dev")):
            patch.start()
            self.addCleanup(patch.stop)

    def test_the_command_runs_cargo_politely_in_a_named_scope(self):
        cmd = x.cargo_command(["build", "--locked"], "sim-cargo-test")
        self.assertEqual(cmd[:5], ["systemd-run", "--user", "--scope", "--unit", "sim-cargo-test"])
        tail = [*x.POLITE_PREFIX, "cargo", "build", "--locked"]
        self.assertEqual(cmd[-len(tail):], tail)
        options = cmd[5:-len(tail)]
        pairs = list(zip(options, options[1:]))
        self.assertIn(("-p", f"MemoryMax={32 * 2**30 - 8 * 2**30}"), pairs)  # the host keeps a quarter
        self.assertIn(("-p", "CPUWeight=100"), pairs)

    def test_a_small_host_refuses(self):
        self.meminfo.write_text("MemTotal:        2097152 kB\n")  # 2 GiB, the host's share
        with self.assertRaises(SystemExit):
            x.cargo_command(["build"], "sim-cargo-test")

    def test_the_environment_takes_the_jobs_and_the_tools(self):
        base = {"PATH": "/usr/bin:/bin", "HOME": str(self.base)}
        env = x.cargo_env(base)
        self.assertEqual(base, {"PATH": "/usr/bin:/bin", "HOME": str(self.base)})
        self.assertEqual(env["CARGO_BUILD_JOBS"], "14")  # 16 cores, the host keeps 2
        self.assertEqual(env["PATH"].split(os.pathsep), [str(x.CACHE / "bin"), "/usr/bin", "/bin"])
        self.assertEqual(env["HOME"], str(self.base))
        self.assertNotIn("PKG_CONFIG_PATH", env)

    def test_jobs_set_by_the_caller_stay(self):
        env = x.cargo_env({"PATH": "/bin", "CARGO_BUILD_JOBS": "3"})
        self.assertEqual(env["CARGO_BUILD_JOBS"], "3")

    def test_pkg_config_path_is_never_set_even_with_unicorn_built(self):
        (x.CACHE / "native/unicorn/lib/pkgconfig").mkdir(parents=True)
        self.assertNotIn("PKG_CONFIG_PATH", x.cargo_env({"PATH": "/bin"}))
        self.assertEqual(x.cargo_env({"PATH": "/bin", "PKG_CONFIG_PATH": "/p"})["PKG_CONFIG_PATH"], "/p")

    def test_cargo_links_the_unicorn_pc_before_running_cargo(self):
        for sig in (signal.SIGTERM, signal.SIGINT, signal.SIGHUP):
            self.addCleanup(signal.signal, sig, signal.getsignal(sig))
        calls = mock.Mock()
        calls.Popen.return_value.wait.return_value = 0
        calls.Popen.return_value.poll.return_value = 0
        with mock.patch.object(x, "link_unicorn_pc", calls.link_unicorn_pc), \
                mock.patch.object(x.subprocess, "Popen", calls.Popen), \
                mock.patch.object(x, "cargo_command", lambda argv, unit: ["cargo", *argv]):
            self.assertEqual(x.cargo_code(["build"]), 0)
        calls.link_unicorn_pc.assert_called_once_with(x.ROOT, x.CACHE)
        names = [c[0] for c in calls.mock_calls]
        self.assertLess(names.index("link_unicorn_pc"), names.index("Popen"))


# A fake systemd-run: records its arguments (NUL-separated) and its environment's PATH and CARGO_BUILD_JOBS, then
# either exits with FAKE_EXIT or, without it, writes its PID and sleeps until killed.
FAKE_SYSTEMD_RUN = """#!/bin/sh
printf '%s\\0' "$@" > "$FAKE_DIR/systemd-run.args"
printf '%s\\n%s\\n' "$PATH" "$CARGO_BUILD_JOBS" > "$FAKE_DIR/systemd-run.env"
if [ -n "$FAKE_EXIT" ]; then exit "$FAKE_EXIT"; fi
echo $$ > "$FAKE_DIR/pid.tmp" && mv "$FAKE_DIR/pid.tmp" "$FAKE_DIR/pid"
exec sleep 600
"""
# A fake systemctl: records its arguments and stops the scope, that is, kills the fake systemd-run.
FAKE_SYSTEMCTL = """#!/bin/sh
printf '%s\\0' "$@" > "$FAKE_DIR/systemctl.args"
[ -f "$FAKE_DIR/pid" ] && kill "$(cat "$FAKE_DIR/pid")"
exit 0
"""


class CargoRunTest(unittest.TestCase):
    """`./x cargo` as a process, with a fake systemd-run and systemctl first on PATH and HOME in a temporary
    directory."""

    def setUp(self):
        self.home = tempdir(self)
        self.fake = self.home / "fake"
        fakebin = self.home / "fakebin"
        fakebin.mkdir()
        self.fake.mkdir()
        for name, text in (("systemd-run", FAKE_SYSTEMD_RUN), ("systemctl", FAKE_SYSTEMCTL)):
            (fakebin / name).write_text(text)
            (fakebin / name).chmod(0o755)
        self.env = {**os.environ, "HOME": str(self.home), "FAKE_DIR": str(self.fake),
                    "PATH": f"{fakebin}{os.pathsep}{os.environ.get('PATH', '/usr/bin:/bin')}"}
        self.env.pop("CARGO_BUILD_JOBS", None)
        self.addCleanup(self.kill_leftovers)
        self.proc = None

    def kill_leftovers(self):
        if self.proc is not None and self.proc.poll() is None:
            self.proc.kill()
            self.proc.wait(timeout=WAIT)
        pid = self.fake / "pid"
        if pid.exists():
            try:
                os.kill(int(pid.read_text()), signal.SIGKILL)
            except (ProcessLookupError, ValueError):
                pass

    def start(self, *argv, **env):
        self.proc = subprocess.Popen([sys.executable, str(ROOT / "x"), "cargo", *argv], cwd=self.home,
                                     env={**self.env, **env}, stdin=subprocess.DEVNULL, stdout=subprocess.PIPE,
                                     stderr=subprocess.PIPE, text=True)
        return self.proc

    def recorded(self, name):
        path = self.fake / f"{name}.args"
        return path.read_text().split("\0")[:-1] if path.exists() else None

    def wait_for_scope(self):
        deadline = time.monotonic() + WAIT
        while not (self.fake / "pid").exists():
            if self.proc.poll() is not None:
                out, err = self.proc.communicate()
                self.fail(f"x ended before the scope started (exit {self.proc.returncode}): {err.strip()}")
            if time.monotonic() > deadline:
                self.fail("the scope did not start")
            time.sleep(0.05)

    def unit(self):
        args = self.recorded("systemd-run")
        self.assertIsNotNone(args, "x did not run systemd-run")
        self.assertIn("--unit", args)
        return args[args.index("--unit") + 1]

    def test_the_command_and_its_exit_code(self):
        proc = self.start("build", "--locked", FAKE_EXIT="7")
        proc.communicate(timeout=WAIT)
        self.assertEqual(proc.returncode, 7)
        self.unit()
        args = self.recorded("systemd-run")
        self.assertEqual(args[:3], ["--user", "--scope", "--unit"])
        self.assertEqual(args[-len(x.POLITE_PREFIX) - 3:], [*x.POLITE_PREFIX, "cargo", "build", "--locked"])
        path, jobs = (self.fake / "systemd-run.env").read_text().splitlines()
        self.assertEqual(path.split(os.pathsep)[0], str(self.home / ".cache/sim-dev/bin"))
        self.assertEqual(jobs, str(x.polite_cpus()))

    def test_a_signal_stops_the_scope_and_exits_nonzero(self):
        for sig in (signal.SIGTERM, signal.SIGINT):
            with self.subTest(signal=sig.name):
                for f in self.fake.iterdir():
                    f.unlink()
                proc = self.start("build")
                self.wait_for_scope()
                proc.send_signal(sig)
                try:
                    proc.communicate(timeout=WAIT)
                except subprocess.TimeoutExpired:
                    self.fail(f"x did not end after {sig.name}")
                self.assertNotEqual(proc.returncode, 0)
                self.assertEqual(self.recorded("systemctl"), ["--user", "stop", f"{self.unit()}.scope"])

    def test_each_run_gets_its_own_unit(self):
        units = []
        for _ in range(2):
            self.start("build", FAKE_EXIT="0").communicate(timeout=WAIT)
            units.append(self.unit())
        self.assertNotEqual(units[0], units[1])


class LinkerScriptTest(unittest.TestCase):
    """tools/linker/cc-mold with a fake cc first on PATH that records its arguments and exits 3."""

    def test_arguments_pass_unchanged_after_the_mold_directory(self):
        home = tempdir(self)
        fakebin, record = home / "fakebin", home / "cc.args"
        fakebin.mkdir()
        (fakebin / "cc").write_text(f"#!/bin/sh\nprintf '%s\\0' \"$@\" > '{record}'\nexit 3\n")
        (fakebin / "cc").chmod(0o755)
        mold_bin = home / ".cache/sim-dev/bin"
        mold_bin.mkdir(parents=True)
        (mold_bin / "ld.mold").symlink_to("mold")
        args = ["-fuse-ld=mold", "-o", "out dir/a b", "", "-Wl,--as-needed", "$HOME", "*.o", "-B/elsewhere"]
        env = {"PATH": f"{fakebin}{os.pathsep}/usr/bin{os.pathsep}/bin", "HOME": str(home)}
        r = subprocess.run([str(ROOT / "tools/linker/cc-mold"), *args], env=env, cwd=home,
                           capture_output=True, timeout=WAIT)
        self.assertEqual(r.returncode, 3)
        self.assertEqual(record.read_text().split("\0")[:-1], [f"-B{mold_bin}", *args])


if __name__ == "__main__":
    unittest.main()
