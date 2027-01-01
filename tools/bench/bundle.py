"""What `./x bench-reference` measures on the cloud machine, the bundle, and the built parts it is put together from
(specs/architecture/benchmarks.md, "The build").

A part is a directory `<kind>-<hash of its inputs>` of the tool cache (Parts), its files at their place in the bundle:
  sim      bin/bench, sim's runner
  numbers  numbers.json, sim's numbers of `./x bench` (bench.tree_numbers)
  library  lib/libbench_peripherals.so, which Renode's peripheral calls
  qemu     bin/qemu-system-arm, without debug information

The bundle (make), one directory that needs no other file of this machine:
  core.py        the measuring script
  jobs.json      a job per entry, all of one simulator before those of the next: the adapter's (sims/), with the names
                 and the cores
  elf/<target>/  the competitor build's ELFs
  the rest       the parts, and each adapter's files

On the ssh-runner this is the command that builds parts, each into OUT/KIND:

  uv run --no-project python tools/bench/bundle.py OUT KIND=HASH,...

It stops where a part's inputs there have another hash. A failure is one line on stderr and exit 1."""
import hashlib, json, os, pathlib, re, shutil, sys

sys.dont_write_bytecode = True
sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
import bench  # noqa: E402
import build  # noqa: E402
import common  # noqa: E402
import core  # noqa: E402
import tool.bench_peripherals  # noqa: E402
import tool.qemu  # noqa: E402
from sims import qemu, renode, sim  # noqa: E402
from tool import fetch, mold  # noqa: E402

SIMULATORS = {a.NAME: a for a in (sim, qemu, renode)}
PARTS = ("sim", "numbers", "library", "qemu")  # in the order of their build: the likeliest to fail first
PARTS_OF = {sim.NAME: ("sim", "numbers"), qemu.NAME: ("qemu",), renode.NAME: ("library",)}
KEPT = 3  # parts per kind, the last used
# What the build of sim's runner reads, whole directories where no file of them is shown to be unread: the crates, the
# linker and cargo's settings, the toolchain, the build's command, and how the ssh-runner is set up. mold's pin stands
# beside them (Parts.inputs). check_read fails a build that read another file of the repository.
SOURCES = ("crates", ".cargo", "tools/linker", ".github/actions/setup", "Cargo.toml", "Cargo.lock",
           "rust-toolchain.toml", ".ssh-runner.yml", "tools/bench/sims/sim.py", "tools/tool/mold.py")
NOT_SYNCED = ("target", "__pycache__")  # directories that the ssh-runner doesn't get (.ssh-runner.yml)
COUNTING = ("tools/bench/bench.py", "tools/bench/common.py", "tools/bench/build.py", "tools/gate/workspace.py")


def digest(value):
    """The sha256 of the JSON of VALUE."""
    return hashlib.sha256(json.dumps(value, sort_keys=True).encode()).hexdigest()


def sources(root, names=SOURCES):
    """{path below ROOT: sha256} of the files NAMES and of every file in the directories NAMES, tracked, untracked, and
    ignored ones alike."""
    found = {}
    for name in names:
        top = root / name
        files = [top] if top.is_file() else [f for f in top.rglob("*") if f.is_file()
                                             and not set(f.relative_to(top).parts) & set(NOT_SYNCED)]
        if not files:
            raise common.BenchError(f"{name}: no file of the build of sim's runner")
        found |= {str(f.relative_to(root)): common.sha256(f) for f in files}
    return found


def check_read(listing, root):
    """Fails where the dependency file LISTING of a cargo build names a file of ROOT that no hash of SOURCES holds: a
    change of it would reuse a stale runner."""
    known = sources(root)
    # a space in a path has a backslash before it
    paths = [pathlib.Path(p.replace("\\ ", " "))
             for p in re.split(r"(?<!\\)\s+", listing.read_text().split(": ", 1)[1].strip())]
    read = [str(p.relative_to(root)) for p in paths if p.is_relative_to(root)]
    if not read:
        raise common.BenchError(f"{listing.name} names no file of the repository")
    if unknown := [p for p in read if p not in known]:
        raise common.BenchError(f"{listing.stem}: its build read {unknown[0]}, not in bundle.SOURCES")


class Parts:
    """The built parts below the tool cache, each by the hash of its inputs, taken once: a part is a snapshot."""

    def __init__(self):
        self.hashes, self.root = {}, build.CACHE / "bench-reference/parts"

    def inputs(self, kind):
        """What the part KIND depends on. Of a competitor's parts it's what their keys hold (sims/, key_parts)."""
        if kind == "sim":
            return {"files": sources(common.ROOT), "mold": fetch.pin(mold.NAME)}
        if kind == "numbers":
            elfs = elf_dir(None)
            return {"sim": self.hash("sim"), "files": {f: common.sha256(common.ROOT / f) for f in COUNTING},
                    "elfs": {b: common.elf_hash(elfs / f"{b}.elf") for b in common.BENCHMARKS}}
        if kind == "library":
            return {"stamp": tool.qemu.library_stamp(), "module": common.sha256(tool.bench_peripherals.__file__)}
        return {"stamp": tool.qemu.stamp(tool.qemu.version()), "module": common.sha256(tool.qemu.__file__)}

    def hash(self, kind):
        if kind not in self.hashes:
            self.hashes[kind] = digest(self.inputs(kind))
        return self.hashes[kind]

    def path(self, kind):
        return self.root / f"{kind}-{self.hash(kind)}"

    def kept(self, kind):
        """Whether the part KIND is there; its use is noted for `prune`."""
        try:
            os.utime(self.path(kind))
        except FileNotFoundError:
            return False
        return True

    def keep(self, built):
        """Moves the complete parts BUILT {kind: directory on this file system} into their places."""
        for kind, directory in built.items():
            try:
                directory.rename(self.path(kind))
            except OSError:
                if not self.kept(kind):  # else another command moved the same part in first
                    raise

    def prune(self):
        """Deletes all but the last KEPT used parts of each kind. Each moves aside first, so none is ever there in
        part."""
        for kind in PARTS:
            found = [p for p in self.root.glob(f"{kind}-*") if re.fullmatch(rf"{kind}-[0-9a-f]{{64}}", p.name)]
            for old in sorted(found, key=lambda p: p.stat().st_mtime, reverse=True)[KEPT:]:
                aside = old.with_name(f".old-{old.name}-{os.getpid()}")
                old.rename(aside)
                shutil.rmtree(aside)


def elf_dir(target):
    """build.elf_dir(TARGET), its failure a BenchError."""
    try:
        return build.elf_dir(target)
    except (build.BuildError, OSError) as e:
        raise common.BenchError(f"bench build: {e}") from None


def build_part(kind, out):
    """Builds the part KIND into the directory OUT."""
    if kind == "sim":
        sim.build_runner()
        check_read(sim.RUNNER.with_suffix(".d"), common.ROOT)
        copy(sim.RUNNER, out / "bin/bench")
    elif kind == "numbers":
        numbers = bench.tree_numbers()
        check_read(sim.RUNNER.with_name("profile.d"), common.ROOT)
        out.mkdir(parents=True)
        (out / "numbers.json").write_text(json.dumps(numbers))
    elif kind == "library":
        copy(tool.bench_peripherals.path(), out / "lib/libbench_peripherals.so")
    else:
        copy(tool.qemu.path(), out / "bin/qemu-system-arm")
        common.run(["strip", "--strip-debug", out / "bin/qemu-system-arm"])


def elf_path(simulator, benchmark):
    """The path in the bundle of the ELF that SIMULATOR runs for BENCHMARK."""
    return f"elf/{SIMULATORS[simulator].TARGET}/{benchmark}.elf"


def copy(source, dest):
    dest.parent.mkdir(parents=True, exist_ok=True)
    if source.is_dir():
        shutil.copytree(source, dest, symlinks=True)
    else:
        shutil.copy2(source, dest)


def make(out, entries, parts):
    """The bundle of ENTRIES [(simulator, benchmark)] in the directory OUT, from PARTS (Parts), all of them there, and
    the ELFs of this machine."""
    copy(pathlib.Path(core.__file__), out / "core.py")
    jobs = []
    for s, a in SIMULATORS.items():  # one after another: Renode's process lives across its jobs (core.Simulator)
        benchmarks = [b for name, b in entries if name == s]
        if not benchmarks:
            continue
        for kind in PARTS_OF[s]:
            shutil.copytree(parts.path(kind), out, dirs_exist_ok=True)
        for name, source in a.files().items():
            copy(pathlib.Path(source), out / name)
        elfs = elf_dir(a.TARGET)
        for index, b in enumerate(benchmarks):
            elf, at = elfs / f"{b}.elf", elf_path(s, b)
            copy(elf, out / at)
            jobs.append({"benchmark": b, "simulator": s, "cores": a.CORES,
                         **a.job(elf, f"{core.BUNDLE}/{at}", index)})
    (out / "jobs.json").write_text(json.dumps(jobs))


def main(argv):
    out, wanted = pathlib.Path(argv[0]), dict(part.split("=") for part in argv[1].split(","))
    os.environ["PATH"] = os.pathsep.join([*mold.env(), *filter(None, [os.environ.get("PATH")])])
    parts = Parts()
    for kind, want in wanted.items():
        if parts.hash(kind) != want:
            raise common.BenchError(f"{kind}: its inputs here differ from those of the command's machine: a file changed "
                                    "since the command began, or this machine builds another ELF file")
    shutil.rmtree(out, ignore_errors=True)
    for kind in wanted:
        build_part(kind, out / kind)


if __name__ == "__main__":
    common.command(main, "bench-reference", sys.argv[1:])
