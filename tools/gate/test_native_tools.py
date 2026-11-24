"""Native toolchains and the native gate (feature 3, task 7): arm-none-eabi-gcc 15.2, QEMU, and TestFloat through
`./x tools`; `./x gate` and `./x merge` without the container (gate-tiers.md, R56).

The interface these tests fix, built against by the implementer:

In `x`:
- Every lookup of a `[[download]]` entry goes through the module global `downloads(versions, names)`
  (test_native.py), so a test patches that one function to point every installer at its own versions.toml.
- `install_arm_toolchain(dl, native, bin_dir)`: the download `arm-gnu-toolchain` of
  `downloads(ROOT / "env/versions.toml", ...)`, its archive at `dl/<name>-<version>/<file name of the url>` (the
  layout env/fetch.py leaves), sha256 checked first: a missing or mismatching archive ends the process with a one-line
  `sys.exit` message naming `arm-gnu-toolchain`, before any change (neither `native` nor `bin_dir` is created or
  touched). The destination is `native/arm-gnu-toolchain-<version>/`: the tree below the archive's one top
  directory (`bin/`, `lib/`, `arm-none-eabi/`, ...), the archive's hard links as files, and `VERSION` holding
  `<version>` and a newline. When `VERSION` already holds the version, nothing is unpacked. Otherwise the new tree is
  built in a temporary directory next to the destination and replaces it whole in one step (a file of the old tree
  that the archive lacks goes); no temporary directory is left behind.
  The programs are reachable from `bin_dir`: every file of the destination's `bin/` has a symbolic link of the same
  name in `bin_dir` that resolves to it. The links are made on every run, also when nothing was unpacked; a link or
  file of that name in `bin_dir` is replaced. (`./x cargo` and the gate put `bin_dir` first on PATH through
  `cargo_env`; no further PATH entry.)
- `build_qemu(dl, native, bin_dir)`: QEMU from the download `qemu-src` (`qemu-<version>.tar.xz`, one top directory
  `qemu-<version>/` with `configure`), sha256 checked before any change as above, naming `qemu-src`. The destination
  is `native/qemu-<version>/`; when its `VERSION` holds `<version>` and `bin/qemu-system-arm` exists, nothing is built.
  Otherwise the source is unpacked into a temporary directory next to the destination, and the build runs
  `configure` of the unpacked source with `--target-list=arm-softmmu`, `--enable-plugins`, `--disable-docs`,
  `--disable-werror`, and exactly one `--prefix=<dir>` (the Containerfile's flags), then `make` with
  `-j<polite_cpus()>` (or `-j <n>`), then `make install` (a `DESTDIR=` is allowed). The result holds
  `bin/qemu-system-arm` and `VERSION` (`<version>` and a newline) and replaces the destination only once complete:
  a failed step leaves the destination, and the link in `bin_dir`, as they were, and ends the process with a one-line
  `sys.exit` message that names the log file holding the tools' output; an install without `bin/qemu-system-arm` is
  a failed build (one line). No temporary directory is left behind. `bin_dir/qemu-system-arm` is a symbolic link
  resolving to `<destination>/bin/qemu-system-arm`.
- `build_testfloat(dl, native, bin_dir)`: `testfloat_gen` from the downloads `berkeley-softfloat` (`SoftFloat-3e.zip`)
  and `berkeley-testfloat` (`TestFloat-3e.zip`), both sha256 checked before any change, a bad one named. The
  destination is `native/testfloat-<version of berkeley-testfloat>/`. Both zips are unpacked side by side into a
  temporary directory next to the destination; then
  `make -C <SoftFloat-3e>/build/Linux-x86_64-GCC SPECIALIZE_TYPE=ARM-VFPv2 -j<n>` and
  `make -C <TestFloat-3e>/build/Linux-x86_64-GCC testfloat_gen -j<n>` (the Containerfile's commands; `cwd=` instead of
  `-C` is allowed), and `<destination>/bin/testfloat_gen` is the built program. A `VERSION` stamp covers both
  versions: a run with both unchanged builds nothing, a changed softfloat version builds again. Failure, replacement,
  log, and temporary directories as for `build_qemu`; `bin_dir/testfloat_gen` is a symbolic link resolving to
  `<destination>/bin/testfloat_gen`.
- `./x tools`: checks the sha256 of every download it uses (the NATIVE_TOOLS, the Vale home, `arm-gnu-toolchain`,
  `qemu-src`, `berkeley-softfloat`, `berkeley-testfloat`) before its first change, so a bad one refuses with one
  line naming it and `CACHE` holds nothing new; then installs the tools (test_native.py), Vale's home, Unicorn
  (test_native_unicorn.py), and `install_arm_toolchain`, `build_qemu`, `build_testfloat`, each with
  `(CACHE / "dl", CACHE / "native", CACHE / "bin")`, `CACHE` looked up when the command runs. A second run builds
  nothing.
- `gate_command(args, unit)`: the scope of `cargo_command(..., unit)` (test_native.py: `systemd-run --user --scope
  --unit <unit>`, the polite memory cap, CPU weight, and POLITE_PREFIX) running
  `uv run --no-project --script <ROOT>/tools/gate/gate.py <args>` in place of `cargo <argv>`: the same list up to and
  including POLITE_PREFIX.
- `gate_code(args)`: runs `gate_command(args, <a unit of its own per run>)` with `subprocess.Popen` in
  `cargo_env(os.environ)` (the native tools first on PATH) and returns its exit code; never the container (no
  `podman`, no `run_in_env_code`, no image). On SIGINT, SIGTERM, or SIGHUP it stops the scope
  (`systemctl --user stop <unit>.scope`) and exits nonzero, as `./x cargo` does.
- `./x gate ARGS` exits with `gate_code(ARGS)`.
- `./x merge MILESTONE_FILE` (R58; gate-tiers.md, "The checks by tier" and "Commands"): without its argument, one
  line naming `MILESTONE_FILE` and exit 1, before anything runs. Without `ch` on PATH, one line naming `ch` and
  exit 1, as `./x hw`. Otherwise it takes the CodeHydra lock `main-merge` by the mechanism of `./x hw`'s `fw-probe`:
  `ch lock run main-merge <reason> --no-wait -- <cmd...>`, where `ch` holds the lock while `<cmd...>` runs and
  releases it when that ends, so the lock is released however the merge ends. Everything of the merge happens while
  `ch` holds the lock: `git fetch origin`, the refusal of a dirty tree, bringing `origin/main` into the branch, the
  gate `gate_code(["--tier", "milestone", "--plan", MILESTONE_FILE])` (the path as given, or resolved), the check
  that HEAD and the tree didn't change during the gate, and the push of exactly the commit the gate ran on to
  `main` as a fast-forward. The result is one line on stdout, exit 0 on `merged <commit>`, else exit 1 and a line
  starting `merge refused: `: a red gate gives `merge refused: gate failed (exit N); nothing pushed`; a conflict
  with `origin/main` refuses before the gate and leaves HEAD, the index, and the files as they were (no merge or
  rebase left in progress).
  A refusal of `ch` (it exits without starting the command; while another workspace holds the lock, exit 5 and a
  JSON line `{"error": ...}` on stderr naming the holder) makes it wait: a line on stderr names `main-merge` and the
  holder (ch's `error`), and it tries again every `MERGE_LOCK_POLL` seconds (a module global); once
  `MERGE_LOCK_TIMEOUT` seconds (a module global) pass without the lock, it ends with exit 1 and one line on stdout
  starting `merge refused: ` that names `main-merge` and the holder. Nothing pushed and no gate run then.

Fakes: the archives are built here with member names of the real downloads in ~/.cache/sim-dev/dl/ (names only; the
programs are small scripts); the toolchain's bin/ list and hard links are those of
arm-gnu-toolchain-15.2.rel1-x86_64-arm-none-eabi.tar.xz, cut down. QEMU's `configure` is a script in the fake source
archive; `make`, `systemd-run`, `systemctl`, and `podman` are fakes first on PATH, and for `./x merge` also `ch`,
which records its calls, on a repository with a bare local origin and a copy of x. The download names, versions, and
urls come from testdata/native/versions.toml (test_native.py's fixture).
"""
import contextlib, hashlib, importlib.machinery, importlib.util, inspect, io, json, os, pathlib, re, shlex, signal
import subprocess, sys
import tarfile, tempfile, time, tomllib, unittest, zipfile
from unittest import mock

ROOT = pathlib.Path(__file__).resolve().parents[2]
HERE = pathlib.Path(__file__).resolve().parent
FIXTURE = HERE / "testdata/native/versions.toml"
loader = importlib.machinery.SourceFileLoader("x_script", str(ROOT / "x"))
spec = importlib.util.spec_from_loader("x_script", loader)
x = importlib.util.module_from_spec(spec)
loader.exec_module(x)

from test_native import GOOGLE_ZIP, LAYOUT, write_tar  # noqa: E402 (the archives of the NATIVE_TOOLS)

WAIT = 30  # seconds a test waits for a process it started
ARM, QEMU, SOFT, TEST = "arm-gnu-toolchain", "qemu-src", "berkeley-softfloat", "berkeley-testfloat"
TOOLS = list(LAYOUT)
VALE_HOME = ["vale-google", "hunspell-en-us-dic", "hunspell-en-us-aff"]
ARM_TOP = "arm-gnu-toolchain-15.2.rel1-x86_64-arm-none-eabi"
# (path below the top directory, kind, hard link target below the top directory); kind "exe", "file", or "hard".
ARM_LAYOUT = [
    ("15.2.rel1-x86_64-arm-none-eabi-manifest.txt", "file", None),
    ("bin/arm-none-eabi-gcc", "exe", None),
    ("bin/arm-none-eabi-gcc-15.2.1", "hard", "bin/arm-none-eabi-gcc"),
    ("bin/arm-none-eabi-g++", "exe", None),
    ("bin/arm-none-eabi-c++", "hard", "bin/arm-none-eabi-g++"),
    ("bin/arm-none-eabi-ld.bfd", "exe", None),
    ("bin/arm-none-eabi-ld", "hard", "bin/arm-none-eabi-ld.bfd"),
    ("bin/arm-none-eabi-nm", "exe", None),
    ("bin/arm-none-eabi-objcopy", "exe", None),
    ("bin/arm-none-eabi-size", "exe", None),
    ("arm-none-eabi/bin/nm", "hard", "bin/arm-none-eabi-nm"),
    ("lib/gcc/arm-none-eabi/15.2.1/libgcc.a", "file", None),
]
ARM_PROGRAMS = sorted(p.split("/", 1)[1] for p, _, _ in ARM_LAYOUT if p.startswith("bin/"))

# The fake source's configure: records its arguments and its --prefix, fails with FAKE_FAIL=configure.
FAKE_CONFIGURE = r"""#!/bin/sh
printf '%s\0' "$@" > "$FAKE_DIR/configure.args"
echo "fake configure: running"
for a in "$@"; do case "$a" in --prefix=*) printf '%s' "${a#--prefix=}" > "$FAKE_DIR/qemu.prefix" ;; esac; done
if [ "$FAKE_FAIL" = configure ]; then echo "fake configure: configure failed" >&2; exit 2; fi
exit 0
"""
# A fake make. Each call appends its arguments (NUL-separated) and a newline to $FAKE_DIR/make.calls. Its directory is
# -C's (else the working directory): SoftFloat's build directory makes softfloat.a, TestFloat's makes testfloat_gen
# (only with softfloat.a built beside it, as the real Makefile's SOFTFLOAT_DIR wants); any other is QEMU's: a call
# without `install` builds (after configure), one with `install` records what $FAKE_DEST/VERSION holds and installs
# bin/qemu-system-arm, bin/qemu-img, and share/qemu/keymaps/en-us under DESTDIR and the configured prefix. Every
# program prints its name, $FAKE_MARK, and its arguments. FAKE_FAIL names the step that fails (softfloat, testfloat,
# build, install; noprogram: the install succeeds without qemu-system-arm).
FAKE_MAKE = r"""#!/bin/sh
printf '%s\0' "$@" >> "$FAKE_DIR/make.calls"
printf '\n' >> "$FAKE_DIR/make.calls"
dir=$PWD; prev=; install=; destdir=${DESTDIR:-}
for a in "$@"; do
  [ "$prev" = -C ] && dir=$a
  case "$a" in -C?*) dir=${a#-C} ;; install) install=1 ;; DESTDIR=*) destdir=${a#DESTDIR=} ;; esac
  prev=$a
done
case "$dir" in /*) ;; *) dir="$PWD/$dir" ;; esac
echo "fake make: running in $dir"
fail() { echo "fake make: $1 failed" >&2; exit 2; }
program() { printf '#!/bin/sh\necho "%s %s $*"\n' "$2" "$FAKE_MARK" > "$1"; chmod 755 "$1"; }
case "$dir" in
  */SoftFloat-3e/build/Linux-x86_64-GCC|*/SoftFloat-3e/build/Linux-x86_64-GCC/)
    [ "$FAKE_FAIL" = softfloat ] && fail softfloat
    echo "softfloat $FAKE_MARK" > "$dir/softfloat.a" ;;
  */TestFloat-3e/build/Linux-x86_64-GCC|*/TestFloat-3e/build/Linux-x86_64-GCC/)
    [ -f "$dir/../../../SoftFloat-3e/build/Linux-x86_64-GCC/softfloat.a" ] || fail "testfloat (no softfloat.a)"
    [ "$FAKE_FAIL" = testfloat ] && fail testfloat
    program "$dir/testfloat_gen" testfloat_gen ;;
  *)
    if [ -z "$install" ]; then
      [ -f "$FAKE_DIR/qemu.prefix" ] || fail "build (not configured)"
      [ "$FAKE_FAIL" = build ] && fail build
      touch "$FAKE_DIR/qemu.built"
    else
      [ -f "$FAKE_DIR/qemu.built" ] || fail "install (not built)"
      if [ -f "$FAKE_DEST/VERSION" ]; then cat "$FAKE_DEST/VERSION" > "$FAKE_DIR/dest-at-install"
      else echo missing > "$FAKE_DIR/dest-at-install"; fi
      root="$destdir$(cat "$FAKE_DIR/qemu.prefix")"
      mkdir -p "$root/bin" "$root/share/qemu/keymaps"
      echo "en-us $FAKE_MARK" > "$root/share/qemu/keymaps/en-us"
      program "$root/bin/qemu-img" qemu-img
      [ "$FAKE_FAIL" = noprogram ] || program "$root/bin/qemu-system-arm" qemu-system-arm
      [ "$FAKE_FAIL" = install ] && fail install
    fi ;;
esac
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
    """Every entry below path: (relative path, kind, content hash or link target, executable); None when missing."""
    path = pathlib.Path(path)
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


def run_program(path, *args):
    return subprocess.run([str(path), *args], capture_output=True, text=True, timeout=WAIT, check=True).stdout


def add_file(tar, name, data, mode):
    info = tarfile.TarInfo(name)
    info.size, info.mode = len(data), mode
    tar.addfile(info, io.BytesIO(data))


def write_arm(path):
    with tarfile.open(path, "w:xz") as tar:
        for rel, kind, target in ARM_LAYOUT:
            name = f"{ARM_TOP}/{rel}"
            if kind == "hard":
                info = tarfile.TarInfo(name)
                info.type, info.linkname, info.mode = tarfile.LNKTYPE, f"{ARM_TOP}/{target}", 0o755
                tar.addfile(info)
            elif kind == "exe":
                prog = rel.rsplit("/", 1)[1]
                add_file(tar, name, f'#!/bin/sh\necho "{prog} $*"\n'.encode(), 0o755)
            else:
                add_file(tar, name, f"{rel}\n".encode(), 0o644)


def write_qemu(path, version):
    top = f"qemu-{version}"
    with tarfile.open(path, "w:xz") as tar:
        add_file(tar, f"{top}/VERSION", f"{version}\n".encode(), 0o644)
        add_file(tar, f"{top}/configure", FAKE_CONFIGURE.encode(), 0o755)
        add_file(tar, f"{top}/Makefile", b"# fake\n", 0o644)
        add_file(tar, f"{top}/meson.build", b"# fake\n", 0o644)


def write_zip(path, top):
    with zipfile.ZipFile(path, "w") as z:
        for member in (f"{top}/", f"{top}/source/", f"{top}/source/include/", f"{top}/build/",
                       f"{top}/build/Linux-x86_64-GCC/"):
            z.writestr(member, "")
        z.writestr(f"{top}/build/Linux-x86_64-GCC/Makefile", "# fake\n")
        z.writestr(f"{top}/build/Linux-x86_64-GCC/platform.h", "/* fake */\n")
        z.writestr(f"{top}/source/include/softfloat.h" if top.startswith("Soft") else f"{top}/source/testfloat_gen.c",
                   "/* fake */\n")


WRITERS = {
    ARM: lambda path, e: write_arm(path),
    QEMU: lambda path, e: write_qemu(path, e["version"]),
    SOFT: lambda path, e: write_zip(path, "SoftFloat-3e"),
    TEST: lambda path, e: write_zip(path, "TestFloat-3e"),
    "vale-google": lambda path, e: _write_google(path),
    "hunspell-en-us-dic": lambda path, e: path.write_text("hunspell-en-us-dic\n"),
    "hunspell-en-us-aff": lambda path, e: path.write_text("hunspell-en-us-aff\n"),
    **{name: (lambda path, e, name=name: write_tar(path, name)) for name in TOOLS},
}


def _write_google(path):
    with zipfile.ZipFile(path, "w") as z:
        for member in GOOGLE_ZIP:
            z.writestr(member, "" if member.endswith("/") else f"{member}\n")


class DownloadCache:
    """A download cache `dl` of fake archives of NAMES, the versions.toml `versions` with their sha256, and the patch of
    `x.downloads` that reads it; `versions_of` overrides an entry's version."""

    def __init__(self, test, base, names, versions_of=None):
        self.test, self.dl, self.versions = test, base / "dl", base / "versions.toml"
        entries = {d["name"]: d for d in tomllib.loads(FIXTURE.read_text())["download"]}
        self.entries, self.files = {}, {}
        for name in names:
            self.add({**entries[name], **({"version": versions_of[name]} if versions_of and name in versions_of else {})})
        real = x.downloads
        patch = mock.patch.object(x, "downloads", lambda _versions, names: real(self.versions, names))
        patch.start()
        test.addCleanup(patch.stop)

    def add(self, e):
        """Adds (or replaces) the entry `e` with a fresh archive and rewrites versions.toml."""
        d = self.dl / f"{e['name']}-{e['version']}"
        d.mkdir(parents=True, exist_ok=True)
        path = self.files[e["name"]] = d / e["url"].rsplit("/", 1)[1]
        WRITERS[e["name"]](path, e)
        self.entries[e["name"]] = {**e, "sha256": hashlib.sha256(path.read_bytes()).hexdigest()}
        lines = []
        for d in self.entries.values():
            lines += ["[[download]]", f'name = "{d["name"]}"', f'version = "{d["version"]}"', f'url = "{d["url"]}"',
                      f'sha256 = "{d["sha256"]}"', ""]
        self.versions.write_text("\n".join(lines))

    def version(self, name):
        return self.entries[name]["version"]

    def spoil(self, name):
        with open(self.files[name], "ab") as f:
            f.write(b"\0")


class FakeTools:
    """The fake make first on PATH, its record directory FAKE_DIR, and FAKE_MARK, FAKE_FAIL, and FAKE_DEST."""

    def __init__(self, test, base):
        self.dir, fakebin = base / "fake", base / "fakebin"
        self.dir.mkdir()
        fakebin.mkdir()
        (fakebin / "make").write_text(FAKE_MAKE)
        (fakebin / "make").chmod(0o755)
        path = f"{fakebin}{os.pathsep}{os.environ.get('PATH', '/usr/bin:/bin')}"
        patch = mock.patch.dict(os.environ, {"PATH": path, "FAKE_DIR": str(self.dir), "FAKE_MARK": "first",
                                             "FAKE_FAIL": "", "FAKE_DEST": str(base / "unset")})
        patch.start()
        test.addCleanup(patch.stop)

    def reset(self):
        for f in self.dir.iterdir():
            f.unlink()

    def calls(self, name="make"):
        path = self.dir / f"{name}.calls"
        if not path.exists():
            return []
        return [line.split("\0")[:-1] for line in path.read_text().split("\n")[:-1]]

    def configure_args(self):
        path = self.dir / "configure.args"
        return path.read_text().split("\0")[:-1] if path.exists() else None


def logs_named(test, msg, words):
    """Asserts that the message names an existing file holding `words`."""
    logs = [p for p in map(pathlib.Path, re.findall(r"/[^\s:,;()'\"]+", msg)) if p.is_file()]
    test.assertTrue(logs, f"the message names no existing log file: {msg}")
    test.assertTrue(any(words in p.read_text() for p in logs), f"no named log holds the tool's output: {msg}")


def only_dirs(native):
    return sorted(p.name for p in pathlib.Path(native).iterdir() if p.is_dir())


class ArmToolchainTest(unittest.TestCase):
    def setUp(self):
        base = tempdir(self)
        self.cache = DownloadCache(self, base, [ARM])
        self.native, self.bin = base / "native", base / "bin"
        self.dest = self.native / f"arm-gnu-toolchain-{self.cache.version(ARM)}"

    def install(self):
        with contextlib.redirect_stdout(io.StringIO()):
            x.install_arm_toolchain(self.cache.dl, self.native, self.bin)

    def assert_installed(self):
        self.assertEqual((self.dest / "VERSION").read_text(), f"{self.cache.version(ARM)}\n")
        self.assertEqual(sorted(p.name for p in (self.dest / "bin").iterdir()), ARM_PROGRAMS)
        self.assertEqual((self.dest / "lib/gcc/arm-none-eabi/15.2.1/libgcc.a").read_text(),
                         "lib/gcc/arm-none-eabi/15.2.1/libgcc.a\n")
        self.assertEqual(run_program(self.dest / "arm-none-eabi/bin/nm", "-a"), "arm-none-eabi-nm -a\n")
        self.assertEqual(run_program(self.dest / "bin/arm-none-eabi-c++", "-v"), "arm-none-eabi-g++ -v\n")

    def assert_linked(self):
        for prog in ARM_PROGRAMS:
            with self.subTest(program=prog):
                link = self.bin / prog
                self.assertTrue(link.is_symlink(), f"{link} is no symbolic link")
                self.assertEqual(link.resolve(), (self.dest / "bin" / prog).resolve())
        self.assertEqual(run_program(self.bin / "arm-none-eabi-gcc", "--version"), "arm-none-eabi-gcc --version\n")

    def test_the_tree_below_the_top_directory_lands_in_its_versioned_directory(self):
        self.install()
        self.assert_installed()
        self.assertEqual(only_dirs(self.native), [self.dest.name], "a temporary directory is left behind")

    def test_every_program_is_reachable_from_bin(self):
        self.install()
        self.assert_linked()

    def test_a_matching_version_unpacks_nothing_and_links_again(self):
        self.install()
        (self.dest / "kept").write_text("not unpacked again\n")
        (self.bin / "arm-none-eabi-gcc").unlink()
        self.install()
        self.assertTrue((self.dest / "kept").exists(), "the matching version was unpacked again")
        self.assert_linked()

    def test_another_version_stamp_is_replaced_whole(self):
        self.install()
        (self.dest / "VERSION").write_text("15.1.rel1\n")
        (self.dest / "old-only").write_text("old\n")
        self.install()
        self.assertFalse((self.dest / "old-only").exists())
        self.assert_installed()
        self.assertEqual(only_dirs(self.native), [self.dest.name])

    def test_a_stale_link_or_file_in_bin_is_replaced(self):
        self.bin.mkdir()
        (self.bin / "arm-none-eabi-gcc").symlink_to("/usr/bin/arm-none-eabi-gcc")
        (self.bin / "arm-none-eabi-nm").write_text("old\n")
        self.install()
        self.assert_linked()
        self.assertEqual((self.bin / "arm-none-eabi-nm").resolve(), (self.dest / "bin/arm-none-eabi-nm").resolve())

    def test_a_bad_archive_refuses_before_any_change(self):
        for spoil in ("mismatch", "missing"):
            with self.subTest(spoil=spoil):
                self.cache.add(self.cache.entries[ARM])
                if spoil == "missing":
                    self.cache.files[ARM].unlink()
                else:
                    self.cache.spoil(ARM)
                with self.assertRaises(SystemExit) as cm:
                    self.install()
                self.assertIn(ARM, one_line(self, cm.exception))
                self.assertIsNone(snapshot(self.native))
                self.assertIsNone(snapshot(self.bin))

    def test_a_refusal_leaves_an_installed_toolchain_and_bin_as_they_were(self):
        self.install()
        before = snapshot(self.native), snapshot(self.bin)
        self.cache.spoil(ARM)
        with self.assertRaises(SystemExit) as cm:
            self.install()
        self.assertIn(ARM, one_line(self, cm.exception))
        self.assertEqual((snapshot(self.native), snapshot(self.bin)), before)


class QemuBuildTest(unittest.TestCase):
    def setUp(self):
        base = tempdir(self)
        self.cache = DownloadCache(self, base, [QEMU])
        self.fake = FakeTools(self, base)
        self.native, self.bin = base / "native", base / "bin"
        self.version = self.cache.version(QEMU)
        self.dest = self.native / f"qemu-{self.version}"
        os.environ["FAKE_DEST"] = str(self.dest)

    def build(self, mark="first", fail=""):
        self.fake.reset()
        with mock.patch.dict(os.environ, {"FAKE_MARK": mark, "FAKE_FAIL": fail}), \
                contextlib.redirect_stdout(io.StringIO()):
            x.build_qemu(self.cache.dl, self.native, self.bin)

    def assert_built(self, mark):
        self.assertEqual((self.dest / "VERSION").read_text(), f"{self.version}\n")
        self.assertEqual(run_program(self.dest / "bin/qemu-system-arm", "-M", "mps2-an505"),
                         f"qemu-system-arm {mark} -M mps2-an505\n")
        link = self.bin / "qemu-system-arm"
        self.assertTrue(link.is_symlink())
        self.assertEqual(link.resolve(), (self.dest / "bin/qemu-system-arm").resolve())
        self.assertEqual(run_program(link, "--version"), f"qemu-system-arm {mark} --version\n")
        self.assertEqual(only_dirs(self.native), [self.dest.name], "a temporary directory is left behind")

    def failing_build(self, step):
        with self.assertRaises(SystemExit) as cm:
            self.build(mark="second", fail=step)
        msg = one_line(self, cm.exception)
        if step != "noprogram":
            logs_named(self, msg, f"{step} failed")
        self.assertEqual(only_dirs(self.native) if self.native.exists() else [],
                         [self.dest.name] if self.dest.exists() else [], "a temporary directory is left behind")

    def test_a_fresh_build_configures_builds_and_installs(self):
        self.build()
        args = self.fake.configure_args()
        self.assertIsNotNone(args, "configure of the unpacked source did not run")
        for flag in ("--target-list=arm-softmmu", "--enable-plugins", "--disable-docs", "--disable-werror"):
            self.assertIn(flag, args)
        self.assertEqual(len([a for a in args if a.startswith("--prefix=")]), 1)
        build, install = self.fake.calls()
        self.assertNotIn("install", build)
        jobs = str(x.polite_cpus())
        self.assertTrue(f"-j{jobs}" in build or ("-j" in build and build[build.index("-j") + 1] == jobs), build)
        self.assertIn("install", install)
        self.assert_built("first")

    def test_a_matching_version_builds_nothing(self):
        self.build()
        before = snapshot(self.dest), snapshot(self.bin)
        self.build(mark="second")
        self.assertIsNone(self.fake.configure_args())
        self.assertEqual(self.fake.calls(), [])
        self.assertEqual((snapshot(self.dest), snapshot(self.bin)), before)

    def test_another_stamp_is_replaced_after_the_new_build_is_complete(self):
        self.build()
        (self.dest / "VERSION").write_text("11.0.0\n")
        (self.dest / "old-only").write_text("old\n")
        self.build(mark="second")
        self.assertEqual((self.fake.dir / "dest-at-install").read_text().strip(), "11.0.0")
        self.assertFalse((self.dest / "old-only").exists())
        self.assert_built("second")

    def test_a_failed_build_leaves_the_old_one_and_its_link_as_they_were(self):
        self.build()
        (self.dest / "VERSION").write_text("11.0.0\n")
        before = snapshot(self.dest), snapshot(self.bin)
        for step in ("configure", "build", "install", "noprogram"):
            with self.subTest(step=step):
                self.failing_build(step)
                self.assertEqual((snapshot(self.dest), snapshot(self.bin)), before)

    def test_a_failed_first_build_leaves_no_dest_and_no_link(self):
        for step in ("configure", "build", "install", "noprogram"):
            with self.subTest(step=step):
                self.failing_build(step)
                self.assertIsNone(snapshot(self.dest))
                self.assertFalse(os.path.lexists(self.bin / "qemu-system-arm"))

    def test_a_bad_source_refuses_before_any_change(self):
        self.cache.spoil(QEMU)
        with self.assertRaises(SystemExit) as cm:
            self.build()
        self.assertIn(QEMU, one_line(self, cm.exception))
        self.assertIsNone(self.fake.configure_args())
        self.assertEqual(self.fake.calls(), [])
        self.assertIsNone(snapshot(self.native))
        self.assertIsNone(snapshot(self.bin))


class TestfloatBuildTest(unittest.TestCase):
    def setUp(self):
        base = tempdir(self)
        self.cache = DownloadCache(self, base, [SOFT, TEST])
        self.fake = FakeTools(self, base)
        self.native, self.bin = base / "native", base / "bin"
        self.dest = self.native / f"testfloat-{self.cache.version(TEST)}"

    def build(self, mark="first", fail=""):
        self.fake.reset()
        with mock.patch.dict(os.environ, {"FAKE_MARK": mark, "FAKE_FAIL": fail}), \
                contextlib.redirect_stdout(io.StringIO()):
            x.build_testfloat(self.cache.dl, self.native, self.bin)

    def assert_built(self, mark):
        self.assertEqual(run_program(self.dest / "bin/testfloat_gen", "-level", "1", "f32_add"),
                         f"testfloat_gen {mark} -level 1 f32_add\n")
        link = self.bin / "testfloat_gen"
        self.assertTrue(link.is_symlink())
        self.assertEqual(link.resolve(), (self.dest / "bin/testfloat_gen").resolve())
        self.assertEqual(only_dirs(self.native), [self.dest.name], "a temporary directory is left behind")

    def test_softfloat_with_the_arm_nans_then_the_generator(self):
        self.build()
        soft, gen = self.fake.calls()
        self.assertIn("SPECIALIZE_TYPE=ARM-VFPv2", soft)
        self.assertIn("testfloat_gen", gen)
        self.assertNotIn("testfloat_gen", soft)
        self.assert_built("first")

    def test_unchanged_versions_build_nothing(self):
        self.build()
        before = snapshot(self.dest), snapshot(self.bin)
        self.build(mark="second")
        self.assertEqual(self.fake.calls(), [])
        self.assertEqual((snapshot(self.dest), snapshot(self.bin)), before)

    def test_a_changed_softfloat_version_builds_again(self):
        self.build()
        self.cache.add({**self.cache.entries[SOFT], "version": "3f"})
        self.build(mark="second")
        self.assertEqual(len(self.fake.calls()), 2)
        self.assert_built("second")

    def test_a_failed_build_leaves_the_old_one_and_its_link_as_they_were(self):
        self.build()
        self.cache.add({**self.cache.entries[SOFT], "version": "3f"})
        before = snapshot(self.dest), snapshot(self.bin)
        for step in ("softfloat", "testfloat"):
            with self.subTest(step=step):
                with self.assertRaises(SystemExit) as cm:
                    self.build(mark="second", fail=step)
                logs_named(self, one_line(self, cm.exception), f"{step} failed")
                self.assertEqual((snapshot(self.dest), snapshot(self.bin)), before)
                self.assertEqual(only_dirs(self.native), [self.dest.name])

    def test_a_failed_first_build_leaves_no_dest_and_no_link(self):
        with self.assertRaises(SystemExit) as cm:
            self.build(fail="testfloat")
        logs_named(self, one_line(self, cm.exception), "testfloat failed")
        self.assertIsNone(snapshot(self.dest))
        self.assertFalse(os.path.lexists(self.bin / "testfloat_gen"))

    def test_a_bad_zip_refuses_before_any_change(self):
        for name in (SOFT, TEST):
            with self.subTest(name=name):
                self.cache.add(self.cache.entries[name])
                self.cache.spoil(name)
                with self.assertRaises(SystemExit) as cm:
                    self.build()
                self.assertIn(name, one_line(self, cm.exception))
                self.assertEqual(self.fake.calls(), [])
                self.assertIsNone(snapshot(self.native))
                self.assertIsNone(snapshot(self.bin))
                self.cache.add(self.cache.entries[name])


class ToolsCommandTest(unittest.TestCase):
    """`./x tools` through main on a CACHE of fake downloads, with the fake make; Unicorn's build is a stand-in."""

    def setUp(self):
        base = tempdir(self)
        self.base = base / "sim-dev"
        self.cache = DownloadCache(self, self.base, [*TOOLS, *VALE_HOME, ARM, QEMU, SOFT, TEST])
        self.fake = FakeTools(self, base)
        self.unicorn = mock.Mock()
        self.unicorn.unicorn_version.return_value = "2.1.3"
        self.unicorn.unicorn_source.return_value = base / "registry/unicorn-engine-2.1.3"
        for patch in (mock.patch.object(x, "CACHE", self.base),
                      mock.patch.multiple(x, unicorn_version=self.unicorn.unicorn_version,
                                          unicorn_source=self.unicorn.unicorn_source,
                                          build_unicorn=self.unicorn.build_unicorn)):
            patch.start()
            self.addCleanup(patch.stop)

    def run_tools(self):
        self.fake.reset()
        with mock.patch.object(sys, "argv", ["x", "tools"]), contextlib.redirect_stdout(io.StringIO()):
            x.main()

    def outside_dl(self):
        """What CACHE holds besides the downloads and the test's own fake versions.toml."""
        return [p.name for p in self.base.iterdir() if p.name not in ("dl", self.cache.versions.name)]

    def test_every_native_tool_is_reachable_from_bin(self):
        self.run_tools()
        bin_dir = self.base / "bin"
        for prog, want in (("arm-none-eabi-gcc", "arm-none-eabi-gcc -v\n"), ("qemu-system-arm", "qemu-system-arm first -v\n"),
                           ("testfloat_gen", "testfloat_gen first -v\n"), ("cargo-nextest", "cargo-nextest -v\n"),
                           ("vale", "vale -v\n")):
            with self.subTest(program=prog):
                self.assertEqual(run_program(bin_dir / prog, "-v"), want)
        native = self.base / "native"
        self.assertTrue((native / f"arm-gnu-toolchain-{self.cache.version(ARM)}/VERSION").is_file())
        self.assertTrue((native / f"qemu-{self.cache.version(QEMU)}/bin/qemu-system-arm").is_file())
        self.assertTrue((native / f"testfloat-{self.cache.version(TEST)}/bin/testfloat_gen").is_file())
        self.assertTrue((self.base / "vale/styles/Google/Latin.yml").is_file())
        self.unicorn.build_unicorn.assert_called_once_with(self.unicorn.unicorn_source.return_value,
                                                           self.base / "native/unicorn", "2.1.3")

    def test_a_second_run_builds_nothing(self):
        self.run_tools()
        for prog in ("arm-none-eabi-gcc", "qemu-system-arm", "testfloat_gen"):
            self.assertTrue((self.base / "bin" / prog).is_file(), f"the first run installed no {prog}")
        before = snapshot(self.base / "bin"), snapshot(self.base / "native")
        self.run_tools()
        self.assertEqual(self.fake.calls(), [])
        self.assertIsNone(self.fake.configure_args())
        self.assertEqual((snapshot(self.base / "bin"), snapshot(self.base / "native")), before)

    def test_a_bad_download_refuses_before_the_first_change(self):
        for name in (ARM, QEMU, SOFT, TEST):
            with self.subTest(name=name):
                self.cache.add(self.cache.entries[name])
                self.cache.spoil(name)
                with self.assertRaises(SystemExit) as cm:
                    self.run_tools()
                self.assertIn(name, one_line(self, cm.exception))
                self.assertEqual(self.outside_dl(), [], "./x tools changed the cache before refusing")
                self.assertEqual(self.fake.calls(), [])
                self.unicorn.build_unicorn.assert_not_called()
                self.cache.add(self.cache.entries[name])

    def test_a_missing_download_refuses_before_the_first_change(self):
        self.cache.files[TEST].unlink()
        with self.assertRaises(SystemExit) as cm:
            self.run_tools()
        self.assertIn(TEST, one_line(self, cm.exception))
        self.assertEqual(self.outside_dl(), [])


class GateCommandTest(unittest.TestCase):
    def setUp(self):
        base = tempdir(self)
        meminfo = base / "meminfo"
        meminfo.write_text("MemTotal:       33554432 kB\n")  # 32 GiB
        for patch in (mock.patch.object(x.polite_memory_bytes, "__defaults__", (str(meminfo),)),
                      mock.patch.object(x.os, "cpu_count", return_value=16)):
            patch.start()
            self.addCleanup(patch.stop)

    def test_the_gate_runs_under_uv_in_the_scope_of_x_cargo(self):
        args = ["--tier", "task", "--base", "HEAD~1", "--plan", "p.md"]
        cmd = x.gate_command(args, "sim-gate-test")
        scope = x.cargo_command([], "sim-gate-test")[:-1]  # up to and including POLITE_PREFIX
        self.assertEqual(cmd[:len(scope)], scope)
        self.assertEqual(cmd[len(scope):], ["uv", "run", "--no-project", "--script",
                                            str(x.ROOT / "tools/gate/gate.py"), *args])

    def test_the_gate_never_names_the_container(self):
        source = inspect.getsource(x.gate_code)
        for word in ("podman", "run_in_env", "env_command", "image("):
            self.assertNotIn(word, source)


# A fake systemd-run: records its arguments (NUL-separated) and its environment's PATH, then exits with FAKE_EXIT or,
# without it, writes its PID and sleeps until killed. A fake systemctl kills it; a fake podman records that it ran
# and fails (an image it says exists, so nothing builds one).
FAKE_SYSTEMD_RUN = """#!/bin/sh
printf '%s\\0' "$@" > "$FAKE_DIR/systemd-run.args"
printf '%s\\n' "$PATH" > "$FAKE_DIR/systemd-run.env"
if [ -n "$FAKE_EXIT" ]; then exit "$FAKE_EXIT"; fi
echo $$ > "$FAKE_DIR/pid.tmp" && mv "$FAKE_DIR/pid.tmp" "$FAKE_DIR/pid"
exec sleep 600
"""
FAKE_SYSTEMCTL = """#!/bin/sh
printf '%s\\0' "$@" > "$FAKE_DIR/systemctl.args"
[ -f "$FAKE_DIR/pid" ] && kill "$(cat "$FAKE_DIR/pid")"
exit 0
"""
FAKE_PODMAN = """#!/bin/sh
printf '%s\\0' "$@" >> "$FAKE_DIR/podman.args"
[ "$1 $2" = "image exists" ] && exit 0
exit 125
"""


class GateRunTest(unittest.TestCase):
    """`./x gate` as a process, with fake systemd-run, systemctl, and podman first on PATH and HOME in a temporary
    directory."""

    def setUp(self):
        self.home = tempdir(self)
        self.fake, fakebin = self.home / "fake", self.home / "fakebin"
        self.fake.mkdir()
        fakebin.mkdir()
        for name, text in (("systemd-run", FAKE_SYSTEMD_RUN), ("systemctl", FAKE_SYSTEMCTL), ("podman", FAKE_PODMAN)):
            (fakebin / name).write_text(text)
            (fakebin / name).chmod(0o755)
        self.env = {**os.environ, "HOME": str(self.home), "FAKE_DIR": str(self.fake),
                    "PATH": f"{fakebin}{os.pathsep}{os.environ.get('PATH', '/usr/bin:/bin')}"}
        self.proc = None
        self.addCleanup(self.kill_leftovers)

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
        self.proc = subprocess.Popen([sys.executable, str(ROOT / "x"), "gate", *argv], cwd=self.home,
                                     env={**self.env, **env}, stdin=subprocess.DEVNULL, stdout=subprocess.PIPE,
                                     stderr=subprocess.PIPE, text=True)
        return self.proc

    def recorded(self, name):
        path = self.fake / f"{name}.args"
        return path.read_text().split("\0")[:-1] if path.exists() else None

    def test_the_arguments_reach_the_native_gate_and_its_exit_code_comes_back(self):
        args = ["--tier", "task", "--plan", "p.md", "q.md"]
        proc = self.start(*args, FAKE_EXIT="3")
        out, err = proc.communicate(timeout=WAIT)
        self.assertIsNone(self.recorded("podman"), "the gate ran podman")
        sd = self.recorded("systemd-run")
        self.assertIsNotNone(sd, f"the gate ran no scope: {err.strip()}")
        self.assertEqual(proc.returncode, 3)
        self.assertEqual(sd[:3], ["--user", "--scope", "--unit"])
        self.assertEqual(sd[-len(args) - 5:], ["uv", "run", "--no-project", "--script",
                                               str(ROOT / "tools/gate/gate.py"), *args])
        path = (self.fake / "systemd-run.env").read_text().splitlines()[0]
        self.assertEqual(path.split(os.pathsep)[0], str(self.home / ".cache/sim-dev/bin"))

    def test_a_signal_stops_the_scope_and_exits_nonzero(self):
        proc = self.start("--tier", "milestone")
        deadline = time.monotonic() + WAIT
        while not (self.fake / "pid").exists():
            if self.recorded("podman") is not None:
                self.fail("the gate ran podman")
            if proc.poll() is not None:
                self.fail(f"x ended before the scope started (exit {proc.returncode}): {proc.communicate()[1].strip()}")
            if time.monotonic() > deadline:
                self.fail("the scope did not start")
            time.sleep(0.05)
        proc.send_signal(signal.SIGTERM)
        try:
            proc.communicate(timeout=WAIT)
        except subprocess.TimeoutExpired:
            self.fail("x did not end after SIGTERM")
        self.assertNotEqual(proc.returncode, 0)
        sd = self.recorded("systemd-run")
        unit = sd[sd.index("--unit") + 1]
        self.assertEqual(self.recorded("systemctl"), ["--user", "stop", f"{unit}.scope"])
        self.assertIsNone(self.recorded("podman"))


def git(cwd, *args):
    return subprocess.run(["git", "-c", "user.name=t", "-c", "user.email=t@x", "-c", "commit.gpgsign=false", *args],
                          cwd=cwd, check=True, capture_output=True, text=True, timeout=60).stdout.strip()


# The fake `ch` mirrors `ch guide` "Locks" as tools/hw/test_hw.py's does: `lock run <name> <reason> --no-wait -- <cmd>`
# holds the lock while cmd runs and exits with cmd's code; when another workspace holds it, it prints the JSON error
# naming the holder on stderr, exits 5, and runs nothing. Each call appends its arguments (JSON) to $FAKE_STATE/ch.jsonl.
# State: $FAKE_STATE/holder, the holding workspace (`me` while this fake holds it for the caller);
# $FAKE_STATE/refusals, how many calls more find the lock held by `other-ws` (then it's free); $FAKE_ON_TAKE, a shell
# command run once the lock is taken, before cmd (another workspace's merge that landed while this one waited).
FAKE_CH = f"""#!{sys.executable}
import json, os, pathlib, subprocess, sys
state = pathlib.Path(os.environ["FAKE_STATE"])
args = sys.argv[1:]
with open(state / "ch.jsonl", "a") as f:
    f.write(json.dumps(args) + "\\n")
if args[:2] != ["lock", "run"] or "--" not in args or "--no-wait" not in args[:args.index("--")]:
    print(json.dumps({{"error": "usage: ch lock run <name> [<reason>] [--no-wait] [-- <cmd...>]", "exitCode": 2}}),
          file=sys.stderr)
    sys.exit(2)
name, cmd = args[2], args[args.index("--") + 1:]
holder, refusals = state / "holder", state / "refusals"
if refusals.exists() and int(refusals.read_text()) > 0:
    refusals.write_text(str(int(refusals.read_text()) - 1))
    holder.write_text("other-ws")
elif refusals.exists():
    holder.unlink(missing_ok=True)
if holder.exists() and holder.read_text() != "me":
    print(json.dumps({{"error": f"lock {{name}} is held by workspace {{holder.read_text()}}", "exitCode": 5}}),
          file=sys.stderr)
    sys.exit(5)
holder.write_text("me")
try:
    if on_take := os.environ.get("FAKE_ON_TAKE"):
        subprocess.run(["sh", "-c", on_take], check=True)
    code = subprocess.call(cmd)
finally:
    holder.unlink(missing_ok=True)
sys.exit(code)
"""
# A fake systemd-run, the gate's scope: records its arguments and, at the moment the gate runs, the lock's holder and
# the HEAD and status of the repository $FAKE_REPO; exits with $FAKE_GATE_EXIT.
FAKE_GATE_SCOPE = f"""#!{sys.executable}
import json, os, pathlib, subprocess, sys
state = pathlib.Path(os.environ["FAKE_STATE"])
holder = state / "holder"
def git(*a):
    return subprocess.run(["git", "-C", os.environ["FAKE_REPO"], *a], capture_output=True, text=True).stdout.strip()
with open(state / "gate.jsonl", "a") as f:
    f.write(json.dumps({{"argv": sys.argv[1:], "holder": holder.read_text() if holder.exists() else None,
                        "head": git("rev-parse", "HEAD"), "status": git("status", "--porcelain")}}) + "\\n")
sys.exit(int(os.environ.get("FAKE_GATE_EXIT", "0")))
"""
FAKE_RECORDING_PODMAN = f"""#!{sys.executable}
import json, os, pathlib, sys
with open(pathlib.Path(os.environ["FAKE_STATE"]) / "podman.jsonl", "a") as f:
    f.write(json.dumps(sys.argv[1:]) + "\\n")
sys.exit(125)
"""
# origin's pre-receive hook: records the lock's holder at the moment of the push.
PRE_RECEIVE = """#!/bin/sh
if [ -f "$FAKE_STATE/holder" ]; then cat "$FAKE_STATE/holder" > "$FAKE_STATE/push.holder"
else echo none > "$FAKE_STATE/push.holder"; fi
cat > /dev/null
exit 0
"""
MILESTONE = "specs/milestone.md"


class MergeTest(unittest.TestCase):
    """`./x merge MILESTONE_FILE` as a process: a copy of x committed in a temporary repository whose origin is a bare
    local repository, with a second clone `other` for another workspace's merges, and the fakes `ch`, `systemd-run`
    (the gate), and `podman` first on PATH; HOME is a temporary directory."""

    def setUp(self):
        base = tempdir(self)
        self.origin, self.work, self.other = base / "origin.git", base / "work", base / "other"
        self.state, self.bin, home = base / "state", base / "bin", base / "home"
        for d in (self.state, self.bin, home):
            d.mkdir()
        git(base, "init", "-q", "--bare", "-b", "main", str(self.origin))
        hook = self.origin / "hooks/pre-receive"
        hook.write_text(PRE_RECEIVE)
        hook.chmod(0o755)
        git(base, "clone", "-q", str(self.origin), str(self.work))
        git(self.work, "checkout", "-q", "-b", "main")
        (self.work / "x").write_bytes((ROOT / "x").read_bytes())
        (self.work / "a.txt").write_text("start\n")
        (self.work / MILESTONE).parent.mkdir(parents=True)
        (self.work / MILESTONE).write_text("# Milestone\n\nPlan: specs/plan.md\n")
        (self.work / ".gitignore").write_text("target/\n")  # as the real repository: the gate's builds and links
        git(self.work, "add", "-A")
        git(self.work, "commit", "-q", "-m", "start")
        git(self.work, "push", "-q", "origin", "main")
        git(self.work, "checkout", "-q", "-b", "topic")
        git(base, "clone", "-q", "-b", "main", str(self.origin), str(self.other))
        self.start = self.main()
        for name, text in (("ch", FAKE_CH), ("systemd-run", FAKE_GATE_SCOPE), ("podman", FAKE_RECORDING_PODMAN)):
            (self.bin / name).write_text(text)
            (self.bin / name).chmod(0o755)
        ident = {"GIT_AUTHOR_NAME": "t", "GIT_AUTHOR_EMAIL": "t@x", "GIT_COMMITTER_NAME": "t",
                 "GIT_COMMITTER_EMAIL": "t@x"}
        self.env = {"PATH": f"{self.bin}{os.pathsep}/usr/bin:/bin", "HOME": str(home), "FAKE_STATE": str(self.state),
                    "FAKE_REPO": str(self.work), **ident}

    def main(self):
        return git(self.origin, "rev-parse", "main")

    def commit(self, repo, name, text):
        (repo / name).write_text(text)
        git(repo, "add", "-A")
        git(repo, "commit", "-q", "-m", name)
        return git(repo, "rev-parse", "HEAD")

    def landed_elsewhere(self, name, text):
        """FAKE_ON_TAKE: another workspace's merge of NAME with TEXT reaches origin/main once the lock is taken."""
        return (f"cd {shlex.quote(str(self.other))} && printf %s {shlex.quote(text)} > {shlex.quote(name)} && "
                f"git add -A && git commit -q -m other && git push -q origin main")

    def x(self, *argv, **env):
        """(exit code, stdout, stderr) of `./x ARGV` in the work repository."""
        proc = subprocess.run([sys.executable, str(self.work / "x"), *argv], cwd=self.work,
                              env={**self.env, **env}, stdin=subprocess.DEVNULL, capture_output=True, text=True,
                              timeout=WAIT)
        return proc.returncode, proc.stdout, proc.stderr

    def records(self, name):
        path = self.state / f"{name}.jsonl"
        return [json.loads(line) for line in path.read_text().splitlines()] if path.exists() else []

    def assert_released(self):
        self.assertFalse((self.state / "holder").exists() and (self.state / "holder").read_text() == "me",
                         "the lock main-merge is still held")

    def assert_lock_calls(self):
        calls = self.records("ch")
        self.assertTrue(calls, "x merge took no lock")
        for call in calls:
            self.assertEqual(call[:3], ["lock", "run", "main-merge"])
            self.assertIn("--no-wait", call[:call.index("--")])
        return calls

    def assert_gate_argv(self, argv):
        """The gate ran natively at the milestone tier with the milestone file as its plan."""
        tier = argv.index("--tier")
        self.assertEqual(argv[tier - 5:tier], ["uv", "run", "--no-project", "--script",
                                               str(self.work / "tools/gate/gate.py")])
        tail = argv[tier:]
        self.assertEqual(tail[:3], ["--tier", "milestone", "--plan"])
        self.assertIn(tail[3:], ([MILESTONE], [str(self.work / MILESTONE)]))

    def test_without_the_milestone_file_it_refuses_with_one_line(self):
        code, out, err = self.x("merge")
        self.assertEqual(code, 1)
        lines = (out + err).splitlines()
        self.assertEqual(len(lines), 1, out + err)
        self.assertIn("MILESTONE_FILE", lines[0])
        self.assertEqual((self.records("ch"), self.records("gate")), ([], []))
        self.assertEqual(self.main(), self.start)

    def test_without_ch_it_refuses_with_one_line(self):
        (self.bin / "ch").unlink()
        self.commit(self.work, "b.txt", "change\n")
        code, out, err = self.x("merge", MILESTONE)
        self.assertEqual(code, 1)
        lines = (out + err).splitlines()
        self.assertEqual(len(lines), 1, out + err)
        self.assertIn("ch", lines[0])
        self.assertEqual(self.records("gate"), [])
        self.assertEqual(self.main(), self.start)

    def test_main_comes_in_under_the_lock_and_the_gate_and_the_push_hold_it(self):
        topic = self.commit(self.work, "b.txt", "change\n")
        code, out, err = self.x("merge", MILESTONE, FAKE_ON_TAKE=self.landed_elsewhere("c.txt", "other\n"))
        self.assertEqual(code, 0, out + err)
        self.assertEqual(out.splitlines(), [f"merged {self.main()}"])
        self.assert_lock_calls()
        [gate] = self.records("gate")
        self.assert_gate_argv(gate["argv"])
        self.assertEqual((gate["holder"], gate["status"]), ("me", ""), "the gate runs under the lock on a clean tree")
        self.assertEqual(gate["head"], self.main(), "the gate ran on exactly the tree that was pushed")
        other = git(self.other, "rev-parse", "HEAD")
        git(self.work, "fetch", "-q", "origin")
        for commit in (other, topic):  # main as it was when the lock was taken, and the branch's work
            git(self.work, "merge-base", "--is-ancestor", commit, "origin/main")
        self.assertEqual((self.state / "push.holder").read_text().strip(), "me", "the push holds the lock")
        self.assertEqual(self.records("podman"), [], "the merge's gate went to the container")
        self.assert_released()

    def test_a_red_gate_pushes_nothing_and_releases_the_lock(self):
        self.commit(self.work, "b.txt", "change\n")
        code, out, _err = self.x("merge", MILESTONE, FAKE_GATE_EXIT="1")
        self.assertEqual((code, out.splitlines()), (1, ["merge refused: gate failed (exit 1); nothing pushed"]))
        self.assertEqual(len(self.records("gate")), 1)
        self.assertEqual(self.main(), self.start)
        self.assertFalse((self.state / "push.holder").exists())
        self.assert_released()

    def test_a_conflict_with_main_refuses_and_leaves_the_branch_as_it_was(self):
        topic = self.commit(self.work, "a.txt", "mine\n")
        code, out, _err = self.x("merge", MILESTONE, FAKE_ON_TAKE=self.landed_elsewhere("a.txt", "theirs\n"))
        self.assertEqual(code, 1)
        self.assertEqual(len(out.splitlines()), 1, out)
        self.assertTrue(out.startswith("merge refused: "), out)
        self.assertEqual(self.records("gate"), [], "the gate ran on a conflicted tree")
        self.assertEqual(self.main(), git(self.other, "rev-parse", "HEAD"))
        self.assertEqual(git(self.work, "rev-parse", "HEAD"), topic)
        self.assertEqual(git(self.work, "status", "--porcelain"), "")
        self.assertFalse((self.work / ".git/MERGE_HEAD").exists() or (self.work / ".git/rebase-merge").exists())
        self.assert_released()

    def test_a_held_lock_waits_reporting_the_holder_then_merges(self):
        self.commit(self.work, "b.txt", "change\n")
        (self.state / "refusals").write_text("2")
        code, out, err = self.x("merge", MILESTONE)
        self.assertEqual(code, 0, out + err)
        self.assertEqual(out.splitlines(), [f"merged {self.main()}"])
        self.assertGreaterEqual(len(self.assert_lock_calls()), 3)
        self.assertIn("other-ws", err, "the wait names the holder")
        self.assertIn("main-merge", err)
        self.assert_released()

    def test_a_lock_held_past_the_timeout_ends_in_one_line(self):
        """In this process, with MERGE_LOCK_TIMEOUT and MERGE_LOCK_POLL (seconds) shortened."""
        self.commit(self.work, "b.txt", "change\n")
        (self.state / "holder").write_text("other-ws")
        for sig in (signal.SIGTERM, signal.SIGINT, signal.SIGHUP):  # a gate's run sets its handlers
            self.addCleanup(signal.signal, sig, signal.getsignal(sig))
        out, err = io.StringIO(), io.StringIO()
        began = time.monotonic()
        with mock.patch.dict(os.environ, self.env), mock.patch.object(x, "ROOT", self.work), \
                mock.patch.multiple(x, MERGE_LOCK_TIMEOUT=1, MERGE_LOCK_POLL=0.1), \
                mock.patch.object(sys, "argv", ["x", "merge", str(self.work / MILESTONE)]), \
                contextlib.redirect_stdout(out), contextlib.redirect_stderr(err), \
                self.assertRaises(SystemExit) as done:
            x.main()
        self.assertLess(time.monotonic() - began, WAIT)
        self.assertEqual(done.exception.code, 1)
        lines = out.getvalue().splitlines()
        self.assertEqual(len(lines), 1, out.getvalue())
        self.assertTrue(lines[0].startswith("merge refused: "), lines[0])
        for word in ("main-merge", "other-ws"):
            self.assertIn(word, lines[0])
        self.assertGreaterEqual(len(self.assert_lock_calls()), 2, "x merge tried again while it waited")
        self.assertEqual(self.records("gate"), [])
        self.assertEqual(self.main(), self.start)


if __name__ == "__main__":
    unittest.main()
