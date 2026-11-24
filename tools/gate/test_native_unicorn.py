"""Native builds (feature 2, task 3): Unicorn's C library built once, into `~/.cache/sim-dev/native/unicorn`.

The interface these tests fix, built against by the implementer:

In `x`:
- `unicorn_version(lock)`: the version of the package `unicorn-engine` in the Cargo.lock at the path `lock`. A lock
  without it ends the process with a one-line `sys.exit` message.
- `unicorn_source(version, registry)`: the crate's source directory `registry/*/unicorn-engine-<version>`;
  `registry` defaults to `~/.cargo/registry/src`. A missing one ends the process with a one-line `sys.exit` message
  that names `./x cargo fetch`, run in `legacy/`, as the way to get it.
- `build_unicorn(src, dest, version)`: when `dest/VERSION` holds `version` and `dest/lib/pkgconfig/unicorn.pc`
  exists, it does nothing. Otherwise it runs cmake: the configure step on `src` in a temporary build directory with
  `-DUNICORN_ARCH=arm;aarch64`, `-DBUILD_SHARED_LIBS=OFF`, `-DCMAKE_BUILD_TYPE=Release`, `-DCMAKE_INSTALL_LIBDIR=lib`,
  `-DUNICORN_BUILD_TESTS=OFF`, `-DUNICORN_INSTALL=ON`, `-DUNICORN_LEGACY_STATIC_ARCHIVE=ON`, and
  `-DCMAKE_INSTALL_PREFIX=<a temporary directory next to dest>`, then `cmake --build <build directory>` and
  `cmake --install <build directory>`. It writes `VERSION` and moves the result into `dest` in one step, replacing
  an old version only after the new one is complete, so a failed build leaves `dest` as it was. The installed
  `unicorn.pc` names `dest` in its `libdir` and `includedir`, not the temporary prefix. An install that leaves no
  `unicorn.pc` is a failed build: a one-line `sys.exit` message, `dest` as it was. A cmake failure ends
  the process with a one-line `sys.exit` message (exit code 1) that names the log file, which holds cmake's output.
  No temporary directory is left behind.
- `./x tools`: after `install_tools` and `install_vale_home` (test_native.py), `build_unicorn(unicorn_source(unicorn_version(ROOT / "legacy/Cargo.lock")),
  CACHE / "native/unicorn", <that version>)`. The version and the source are looked up before `install_tools`, so a
  missing source refuses before the first change.
- `link_unicorn_pc(root, cache)`: when `cache/native/unicorn/lib/pkgconfig/unicorn.pc` exists, it makes
  `root/target/native/pkgconfig/unicorn.pc` a symbolic link to it, creating the directory and replacing a stale
  link; when the cached .pc is absent, it changes nothing. `./x cargo` calls it before cargo (test_native.py).

The root `.cargo/config.toml` sets `[env] PKG_CONFIG_PATH = { value = "target/native/pkgconfig", relative = true }`,
so plain cargo and `./x cargo` give Unicorn's build script the same value; the one test that reads it only reads.

Fixture: testdata/native-unicorn/Cargo.lock is the header and the packages `unicode-ident`, `unicorn-engine`, and
`walkdir` of legacy/Cargo.lock at d646a121f. The cmake on PATH is a fake (FAKE_CMAKE below).
"""
import hashlib, importlib.machinery, importlib.util, os, pathlib, re, sys, tempfile, tomllib, unittest
from unittest import mock

ROOT = pathlib.Path(__file__).resolve().parents[2]
HERE = pathlib.Path(__file__).resolve().parent
LOCK = HERE / "testdata/native-unicorn/Cargo.lock"
loader = importlib.machinery.SourceFileLoader("x_script", str(ROOT / "x"))
spec = importlib.util.spec_from_loader("x_script", loader)
x = importlib.util.module_from_spec(spec)
loader.exec_module(x)

CONFIGURE_FLAGS = ["-DUNICORN_ARCH=arm;aarch64", "-DBUILD_SHARED_LIBS=OFF", "-DCMAKE_BUILD_TYPE=Release",
                   "-DCMAKE_INSTALL_LIBDIR=lib", "-DUNICORN_BUILD_TESTS=OFF", "-DUNICORN_INSTALL=ON",
                   "-DUNICORN_LEGACY_STATIC_ARCHIVE=ON"]
PREFIX_FLAG = "-DCMAKE_INSTALL_PREFIX="

# A fake cmake. Each call appends its arguments (NUL-separated) and a newline to $FAKE_DIR/cmake.calls. The configure
# step (any call without --build or --install first) records its install prefix; --install records what
# $FAKE_DEST/VERSION holds at that moment and creates lib/libunicorn.a and lib/pkgconfig/unicorn.pc, both holding
# $FAKE_MARK, under the prefix (or under --prefix when given); the .pc has the `libdir` and `includedir` lines of the
# real one (the crate's CMakeLists.txt:1530-1538), naming the prefix. With FAKE_FAIL set to a step's name, that step
# prints "fake cmake: <step> failed" on stderr and exits 2; a failing --install creates only libunicorn.a first.
# FAKE_FAIL=nopc makes --install succeed without the .pc.
FAKE_CMAKE = r"""#!/bin/sh
printf '%s\0' "$@" >> "$FAKE_DIR/cmake.calls"
printf '\n' >> "$FAKE_DIR/cmake.calls"
case "$1" in
  --build) step=build ;;
  --install) step=install ;;
  *) step=configure ;;
esac
prev=
for a in "$@"; do
  case "$a" in -DCMAKE_INSTALL_PREFIX=*) printf '%s' "${a#-DCMAKE_INSTALL_PREFIX=}" > "$FAKE_DIR/prefix" ;; esac
  [ "$prev" = --prefix ] && printf '%s' "$a" > "$FAKE_DIR/prefix"
  prev=$a
done
echo "fake cmake: $step running"
if [ "$step" = install ]; then
  if [ -f "$FAKE_DEST/VERSION" ]; then cat "$FAKE_DEST/VERSION" > "$FAKE_DIR/dest-at-install"
  else echo missing > "$FAKE_DIR/dest-at-install"; fi
  prefix=$(cat "$FAKE_DIR/prefix")
  mkdir -p "$prefix/lib/pkgconfig"
  echo "libunicorn $FAKE_MARK" > "$prefix/lib/libunicorn.a"
  if [ "$FAKE_FAIL" != install ] && [ "$FAKE_FAIL" != nopc ]; then
    printf 'Name: unicorn\nVersion: %s\nlibdir=%s/lib\nincludedir=%s/include\n' "$FAKE_MARK" "$prefix" "$prefix" \
      > "$prefix/lib/pkgconfig/unicorn.pc"
  fi
fi
if [ "$FAKE_FAIL" = "$step" ]; then echo "fake cmake: $step failed" >&2; exit 2; fi
exit 0
"""


def tempdir(test):
    tmp = tempfile.TemporaryDirectory()
    test.addCleanup(tmp.cleanup)
    return pathlib.Path(tmp.name)


def one_line(test, exc):
    """The message of a sys.exit refusal: a one-line string (so the exit code is 1)."""
    msg = exc.code
    test.assertIsInstance(msg, str)
    test.assertNotIn("\n", msg.strip())
    return msg


def snapshot(path):
    """Every entry below path: (relative path, kind, content hash); None when path is missing."""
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
            out.append((rel, "file", hashlib.sha256(p.read_bytes()).hexdigest()))
    return out


class UnicornVersionTest(unittest.TestCase):
    def test_the_version_of_unicorn_engine_in_the_lock(self):
        self.assertEqual(x.unicorn_version(LOCK), "2.1.3")

    def test_a_lock_without_it_is_a_one_line_error(self):
        text = LOCK.read_text()
        start = text.rindex("[[package]]", 0, text.index('name = "unicorn-engine"'))
        end = text.index("[[package]]", start + 1)
        lock = tempdir(self) / "Cargo.lock"
        lock.write_text(text[:start] + text[end:])
        with self.assertRaises(SystemExit) as cm:
            x.unicorn_version(lock)
        one_line(self, cm.exception)


class UnicornSourceTest(unittest.TestCase):
    def setUp(self):
        self.registry = tempdir(self)
        (self.registry / "index.crates.io-1949cf8c6b5b557f/unicorn-engine-2.1.2").mkdir(parents=True)
        (self.registry / "index.crates.io-1949cf8c6b5b557f/unicorn-engine-2.1.30").mkdir(parents=True)
        (self.registry / "index.crates.io-1949cf8c6b5b557f/unicorn-engine-sys-2.1.3").mkdir(parents=True)

    def test_the_crate_directory_of_that_version(self):
        src = self.registry / "index.crates.io-1949cf8c6b5b557f/unicorn-engine-2.1.3"
        src.mkdir()
        self.assertEqual(pathlib.Path(x.unicorn_source("2.1.3", self.registry)), src)

    def test_a_missing_source_is_a_one_line_error_naming_cargo_fetch_in_legacy(self):
        with self.assertRaises(SystemExit) as cm:
            x.unicorn_source("2.1.3", self.registry)
        msg = one_line(self, cm.exception)
        self.assertIn("./x cargo fetch", msg)
        self.assertIn("legacy", msg)


class BuildUnicornTest(unittest.TestCase):
    """build_unicorn with the fake cmake first on PATH; dest is `<tmp>/native/unicorn`."""

    def setUp(self):
        base = tempdir(self)
        self.fake, fakebin = base / "fake", base / "fakebin"
        self.fake.mkdir()
        fakebin.mkdir()
        (fakebin / "cmake").write_text(FAKE_CMAKE)
        (fakebin / "cmake").chmod(0o755)
        self.src = base / "registry/index.crates.io-1949cf8c6b5b557f/unicorn-engine-2.1.3"
        self.src.mkdir(parents=True)
        (self.src / "CMakeLists.txt").write_text("project(unicorn)\n")
        self.dest = base / "cache/native/unicorn"
        self.dest.parent.mkdir(parents=True)
        path = f"{fakebin}{os.pathsep}{os.environ.get('PATH', '/usr/bin:/bin')}"
        patch = mock.patch.dict(os.environ, {"PATH": path, "FAKE_DIR": str(self.fake), "FAKE_DEST": str(self.dest),
                                             "FAKE_MARK": "first", "FAKE_FAIL": ""})
        patch.start()
        self.addCleanup(patch.stop)

    def build(self, version, mark="first", fail=""):
        (self.fake / "cmake.calls").unlink(missing_ok=True)
        with mock.patch.dict(os.environ, {"FAKE_MARK": mark, "FAKE_FAIL": fail}):
            x.build_unicorn(self.src, self.dest, version)

    def calls(self):
        path = self.fake / "cmake.calls"
        if not path.exists():
            return []
        return [line.split("\0")[:-1] for line in path.read_text().split("\n")[:-1]]

    def assert_built(self, version, mark):
        self.assertEqual((self.dest / "VERSION").read_text().strip(), version)
        self.assertEqual((self.dest / "lib/libunicorn.a").read_text(), f"libunicorn {mark}\n")
        pc = (self.dest / "lib/pkgconfig/unicorn.pc").read_text().splitlines()
        self.assertIn(f"Version: {mark}", pc)
        self.assertIn(f"libdir={self.dest}/lib", pc)
        self.assertIn(f"includedir={self.dest}/include", pc)

    def assert_no_temporary_directory_left(self):
        self.assertEqual([p for p in self.dest.parent.iterdir() if p.is_dir()], [self.dest])

    def failing_build(self, version, step):
        with self.assertRaises(SystemExit) as cm:
            self.build(version, mark="second", fail=step)
        msg = one_line(self, cm.exception)
        if step == "nopc":
            return
        logs = [p for p in map(pathlib.Path, re.findall(r"/[^\s:,;()'\"]+", msg)) if p.is_file()]
        self.assertTrue(logs, f"the message names no existing log file: {msg}")
        self.assertTrue(any(f"fake cmake: {step} failed" in p.read_text() for p in logs),
                        f"no named log holds cmake's output: {msg}")

    def test_a_fresh_build_configures_builds_and_installs(self):
        self.build("2.1.3")
        configure, build, install = self.calls()
        for flag in CONFIGURE_FLAGS:
            self.assertIn(flag, configure)
        self.assertIn(str(self.src), " ".join(configure))
        prefixes = [a[len(PREFIX_FLAG):] for a in configure if a.startswith(PREFIX_FLAG)]
        self.assertEqual(len(prefixes), 1)
        prefix = pathlib.Path(prefixes[0])
        self.assertEqual(prefix.parent, self.dest.parent)
        self.assertNotEqual(prefix, self.dest)
        self.assertEqual(build[0], "--build")
        self.assertEqual(install[0], "--install")
        self.assertEqual(build[1], install[1])
        self.assertFalse(pathlib.Path(build[1]).exists(), "the build directory is left behind")
        self.assert_built("2.1.3", "first")
        self.assert_no_temporary_directory_left()

    def test_a_matching_version_does_nothing(self):
        self.build("2.1.3")
        before = snapshot(self.dest)
        self.build("2.1.3", mark="second")
        self.assertEqual(self.calls(), [])
        self.assertEqual(snapshot(self.dest), before)

    def test_a_matching_version_without_its_pc_rebuilds(self):
        self.build("2.1.3")
        (self.dest / "lib/pkgconfig/unicorn.pc").unlink()
        self.build("2.1.3", mark="second")
        self.assertEqual(len(self.calls()), 3)
        self.assert_built("2.1.3", "second")

    def test_another_version_replaces_the_old_one_after_the_new_one_is_complete(self):
        self.build("2.1.2")
        (self.dest / "lib/old-only").write_text("old\n")
        self.build("2.1.3", mark="second")
        self.assertEqual((self.fake / "dest-at-install").read_text().strip(), "2.1.2")
        self.assert_built("2.1.3", "second")
        self.assertFalse((self.dest / "lib/old-only").exists())
        self.assert_no_temporary_directory_left()

    def test_a_failed_build_leaves_the_old_version_as_it_was(self):
        self.build("2.1.2")
        before = snapshot(self.dest)
        for step in ("configure", "build", "install", "nopc"):
            with self.subTest(step=step):
                self.failing_build("2.1.3", step)
                self.assertEqual(snapshot(self.dest), before)

    def test_a_failed_first_build_leaves_no_dest(self):
        for step in ("configure", "build", "install", "nopc"):
            with self.subTest(step=step):
                self.failing_build("2.1.3", step)
                self.assertIsNone(snapshot(self.dest))


class CargoConfigTest(unittest.TestCase):
    def test_the_config_points_pkg_config_at_the_linked_directory(self):
        config = tomllib.loads((ROOT / ".cargo/config.toml").read_text())
        self.assertEqual(config["env"]["PKG_CONFIG_PATH"], {"value": "target/native/pkgconfig", "relative": True})


class LinkUnicornPcTest(unittest.TestCase):
    def setUp(self):
        base = tempdir(self)
        self.root, self.cache = base / "root", base / "cache"
        self.root.mkdir()
        self.cached = self.cache / "native/unicorn/lib/pkgconfig/unicorn.pc"
        self.link = self.root / "target/native/pkgconfig/unicorn.pc"

    def cache_pc(self):
        self.cached.parent.mkdir(parents=True)
        self.cached.write_text("Name: unicorn\n")

    def assert_linked(self):
        self.assertTrue(self.link.is_symlink())
        self.assertEqual(self.link.resolve(), self.cached.resolve())

    def test_a_cached_pc_gets_its_link_and_directory(self):
        self.cache_pc()
        x.link_unicorn_pc(self.root, self.cache)
        self.assert_linked()
        x.link_unicorn_pc(self.root, self.cache)
        self.assert_linked()

    def test_a_stale_link_is_replaced(self):
        self.cache_pc()
        self.link.parent.mkdir(parents=True)
        self.link.symlink_to(self.root / "elsewhere/unicorn.pc")
        x.link_unicorn_pc(self.root, self.cache)
        self.assert_linked()

    def test_without_a_cached_pc_nothing_changes(self):
        x.link_unicorn_pc(self.root, self.cache)
        self.assertEqual(snapshot(self.root), [])
        self.link.parent.mkdir(parents=True)
        self.link.symlink_to(self.root / "elsewhere/unicorn.pc")
        before = snapshot(self.root)
        x.link_unicorn_pc(self.root, self.cache)
        self.assertEqual(snapshot(self.root), before)


class ToolsCommandTest(unittest.TestCase):
    def test_tools_builds_unicorn_of_the_legacy_lock_after_the_tools(self):
        cache, src = tempdir(self), pathlib.Path("/registry/unicorn-engine-2.1.3")
        calls = mock.Mock()
        calls.install_tools.return_value = []
        calls.install_vale_home.return_value = None
        calls.unicorn_version.return_value = "2.1.3"
        calls.unicorn_source.return_value = src
        calls.checked_download.side_effect = lambda dl, d: pathlib.Path(dl) / d["name"]
        with mock.patch.object(x, "CACHE", cache), mock.patch.object(sys, "argv", ["x", "tools"]), \
                mock.patch.multiple(x, install_tools=calls.install_tools, install_vale_home=calls.install_vale_home,
                                    install_arm_toolchain=calls.install_arm_toolchain, build_qemu=calls.build_qemu,
                                    build_testfloat=calls.build_testfloat, checked_download=calls.checked_download,
                                    unicorn_version=calls.unicorn_version, unicorn_source=calls.unicorn_source,
                                    build_unicorn=calls.build_unicorn):
            x.main()
        calls.unicorn_version.assert_called_once_with(ROOT / "legacy/Cargo.lock")
        self.assertEqual(calls.unicorn_source.call_args.args[0], "2.1.3")
        calls.build_unicorn.assert_called_once_with(src, cache / "native/unicorn", "2.1.3")
        names = [c[0] for c in calls.mock_calls]
        self.assertLess(names.index("install_tools"), names.index("build_unicorn"))
        self.assertLess(names.index("install_vale_home"), names.index("build_unicorn"))

    def test_a_missing_source_refuses_before_the_tools_are_installed(self):
        cache, registry = tempdir(self), tempdir(self)
        real_version, real_source = x.unicorn_version, x.unicorn_source
        install = mock.Mock(side_effect=lambda dl, bin_dir: pathlib.Path(bin_dir).mkdir(parents=True) or [])
        vale, others = mock.Mock(), mock.Mock()
        with mock.patch.object(x, "CACHE", cache), mock.patch.object(sys, "argv", ["x", "tools"]), \
                mock.patch.multiple(x, install_tools=install, install_vale_home=vale, build_unicorn=mock.Mock(),
                                    install_arm_toolchain=others.install_arm_toolchain, build_qemu=others.build_qemu,
                                    build_testfloat=others.build_testfloat,
                                    checked_download=lambda dl, d: pathlib.Path(dl) / d["name"],
                                    unicorn_version=lambda _lock: real_version(LOCK),
                                    unicorn_source=lambda version, *_: real_source(version, registry)):
            with self.assertRaises(SystemExit) as cm:
                x.main()
        one_line(self, cm.exception)
        install.assert_not_called()
        vale.assert_not_called()
        self.assertEqual(others.mock_calls, [])
        self.assertFalse((cache / "bin").exists())


if __name__ == "__main__":
    unittest.main()
