#!/usr/bin/env python3
# /// script
# requires-python = ">=3.13"
# ///
"""`./x bench-reference`: our simulator, sim, against QEMU with -icount and Renode in wall time, on a cloud machine
(specs/architecture/benchmarks.md, "./x bench-reference").

  tools/bench/reference.py [--force] [--simulator S,...] [--benchmark B,...]
  tools/bench/reference.py --against FILE|REF [--benchmark B,...]

bench/reference/reference.json holds an entry per simulator and benchmark: its key, its date, its runs, the kernel and
the microcode of the machine, and sim's guest cycles and instructions: the window's host instructions of the gate
build (bench.tree_numbers), from which `./x bench` scales the realtime factor. A key has the machine's type, its
image, and its CPU model (MACHINE), core.py's sha256, the adapter's and what it names (a competitor's inputs, sim's
binary), the hash of the ELF's loaded segments, the rule of the runs (core.RUNS), and a competitor's rate of an ELF
of the bench peripherals. The command runs the entries that are missing or whose key changed (--force: every one), of the named simulators
and benchmarks: an ssh-runner builds the parts that the tool cache lacks (bundle.py), then a machine of `cloudlift`
measures the bundle (core.py), a JSON line per run. An entry is written as soon as its last run is in and each passed its
verdict; one whose times haven't settled is named at the end. The command names each combination not measured with its
reason, keeps its old entry, and exits 1. --against compares sim's entries with those of FILE or of REF's committed file,
running nothing. A failure is one line on stderr and exit 1."""
import argparse, contextlib, datetime, json, os, pathlib, re, shlex, shutil, signal, statistics, subprocess, sys, \
    tempfile, threading, time

sys.dont_write_bytecode = True
sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
import bench  # noqa: E402
import build  # noqa: E402
import bundle  # noqa: E402
import common  # noqa: E402
import core  # noqa: E402
from bundle import SIMULATORS  # noqa: E402
from common import BENCHMARKS, CLOCK_HZ, BenchError, RunFailed  # noqa: E402
from sims import renode, sim  # noqa: E402

PATH = common.REFERENCE
OUT = common.ROOT / "target/bench/reference"  # per run, what its verdict read and the ends of its output
PRECISION = ("Precision: between two full runs on two machines, a time differs by 0.2 % in the median benchmark, 1.4 % in nine "
             "of ten, and 3.5 % at most for sim; by 0.2, 0.6, and 2.7 % for QEMU; and by 1.7, 4.8, and 12.7 % for Renode.")
#   measured on 2027-01-02

# The cloud machine: no run needs more than 2 cores. The image is uv's on Debian 13.
MACHINE = {"instance": "c8a.large", "cpu": "AMD EPYC 9R45",
           "image": "ghcr.io/astral-sh/uv@sha256:c6596cb2d83b5631eadfed47fc0e764ff04410627982464a773739d93a8a23a6"}
LIBRARIES = ("libglib2.0-0t64 libpixman-1-0 libudev1 libncursesw6 libusb-1.0-0 libgcrypt20 libcurl4t64 liblzma5 libzstd1 "
             "libstdc++6 libicu76")  # QEMU's, GDB's, and Renode's
MEASURE = ("export DEBIAN_FRONTEND=noninteractive; apt-get update -qq >/dev/null && "
           f"apt-get install -y -qq --no-install-recommends {LIBRARIES} >/dev/null && "
           "uv run --no-project --python 3.13 core.py ")

# The ssh-runner: the client of the skill, the packages that a part's build needs, and the parts' place there
CLIENT = pathlib.Path.home() / ".claude/skills/ssh-runner/ssh-runner.ts"
PACKAGES = {"numbers": "valgrind",
            "qemu": "ninja-build pkg-config libglib2.0-dev libpixman-1-dev python3-venv flex bison"}
REMOTE = "target/bench/parts"
INSTALL = ("sudo apt-get update -qq >/dev/null && sudo DEBIAN_FRONTEND=noninteractive NEEDRESTART_SUSPEND=1 "
           "apt-get install -y -qq {} >/dev/null && ")
BUILD = f"uv run --no-project python tools/bench/bundle.py {REMOTE} "

START_TIMEOUT, SYNC_TIMEOUT, BUILD_TIMEOUT, STOP_TIMEOUT = 1800, 900, 3600, 35  # seconds, of the client's commands
SESSION_END_TIMEOUT = 70  # seconds of a session's whole stop, within the 90 s of `x`
MEASURE_MINUTES = 90  # cloudlift's own limit, from the launch
MEASURE_TIMEOUT = (MEASURE_MINUTES + 20) * 60  # of cloudlift: 10 min for its results, and its search for a machine
END_TIMEOUT = 60  # seconds a stopped command has, cloudlift to delete its machine, within the 90 s of `x`
SIGNALS = (signal.SIGINT, signal.SIGTERM, signal.SIGHUP)


class StepFailed(BenchError):
    """An external command that failed or took too long."""


def entry_key(machine, adapter, parts, elf, runs):
    """An entry's key: MACHINE, the sha256 of core.py, of ADAPTER (its file), its PARTS, the hash of ELF's
    loaded segments, and the rule RUNS of their number; and the "rate" of the bench board's clock where ADAPTER applies one
    to ELF (build.bench_rate), no part of a key without one."""
    rate = adapter.rate(elf.stem) if hasattr(adapter, "rate") else None
    return {"machine": dict(machine), "measuring": common.sha256(core.__file__),
            "adapter": common.sha256(adapter.__file__), "simulator": parts, "elf": common.elf_hash(elf), "runs": runs,
            **({"rate": dict(zip(("cycles", "instructions"), rate))} if rate else {})}


def parse(text, where):
    """{(simulator, benchmark): entry} of a reference file's TEXT; BenchError naming WHERE when it is none."""
    try:
        return {(e["simulator"], e["benchmark"]): e for e in json.loads(text)}
    except (ValueError, TypeError, KeyError):
        raise BenchError(f"{where}: no reference file") from None


def load(path=PATH):
    """{(simulator, benchmark): entry} of the file PATH, empty when there is none."""
    return parse(path.read_text(), path) if path.exists() else {}


def against(name, root=common.ROOT):
    """The entries of the file NAME, else of the reference file committed at the git revision NAME."""
    if pathlib.Path(name).is_file():
        return load(pathlib.Path(name))
    rel = PATH.relative_to(common.ROOT)
    r = common.finished(["git", "show", f"{name}:{rel}"], timeout=60, cwd=root)
    if r.returncode:
        raise BenchError(f"{name}: no file and no {rel} at that revision")
    return parse(r.stdout, f"{name}:{rel}")


def stale(held, keys):
    """{entry: why it must run} of KEYS {entry: key}: "missing", or the parts of its key that differ from HELD's."""
    why = {}
    for e, key in keys.items():
        if e not in held:
            why[e] = "missing"
        elif differ := [p for p in key if held[e]["key"].get(p) != key[p]]:
            why[e] = ", ".join(f"machine ({', '.join(m for m, v in key[p].items() if held[e]['key'][p].get(m) != v)})"
                               if p == "machine" and p in held[e]["key"] else p for p in differ)
    return why


def to_run(why, keys, every, simulators, benchmarks):
    """The entries of KEYS to run: the stale ones of WHY (EVERY: all) of SIMULATORS and BENCHMARKS."""
    return [(s, b) for s, b in keys if (every or (s, b) in why) and s in simulators and b in benchmarks]


def schedule(entries):
    """The combinations [(simulator, benchmark)] of ENTRIES as announced: benchmark by benchmark, ours first."""
    order = list(SIMULATORS)
    return sorted(entries, key=lambda e: (BENCHMARKS.index(e[1]) if e[1] in BENCHMARKS else len(BENCHMARKS), e[1],
                                          order.index(e[0]) if e[0] in order else len(order)))


def utc_now():
    return datetime.datetime.now(datetime.timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ")


# The entries of a command

def judged(benchmark, run, directory):
    """The entry's part of the line RUN of BENCHMARK (core.measure): {"window_s", "memory"}, no "memory"
    where the line has none (Renode's); RunFailed unless it passes common.verdict, for which it is written to
    DIRECTORY."""
    shutil.rmtree(directory, ignore_errors=True)
    directory.mkdir(parents=True)
    for name, data in (("out.bin", run["bench_out"]), ("stdout.txt", run["stdout"]), ("log.txt", run["log"])):
        if data is not None:
            (directory / name).write_bytes(data.encode())
    if run["r0"] is not None:
        (directory / "r0.bin").write_bytes(bytes.fromhex(run["r0"]))
    try:
        common.verdict(benchmark, list(run["stops"]), directory, build.BENCH_COREMARK_ITERATIONS)
    except RunFailed as e:
        raise RunFailed(f"{e}; {run['error']}" if run["error"] else str(e)) from None
    if not run["window_s"] or not run.get("memory", True):
        raise RunFailed(f"{benchmark}: no time or no peak memory")
    return {k: run[k] for k in ("window_s", "memory") if k in run}


def cycles_of(benchmark, runs):
    """sim's guest cycles, equal in the lines RUNS of BENCHMARK; RunFailed where one has none or they differ."""
    found = {m and int(m[1]) for m in (re.search(r"^cycles ([1-9]\d*)$", r["stdout"], re.M) for r in runs)}
    if len(found) != 1 or None in found:
        raise RunFailed(f"{benchmark}: sim's runs print no guest cycles or different ones")
    return found.pop()


class Entries:
    """The entries HELD and those of TODO as their runs come in, each written to PATH with its key of KEYS and, sim's,
    its instructions of NUMBERS: `entries`, `failed` {entry: its reason}, and `unsettled`, the written ones whose times
    didn't settle (core.settled)."""

    def __init__(self, held, todo, keys, numbers, path):
        self.entries, self.todo, self.keys, self.numbers, self.path = held, todo, keys, numbers, path
        self.lines, self.written, self.failed, self.machine = {e: [] for e in todo}, [], {}, None
        self.unsettled = []

    def line(self, text):
        """A line of the cloud machine: the machine, a run, or other output, which is printed."""
        try:
            line = json.loads(text)
        except ValueError:
            line = None
        if not isinstance(line, dict):
            print(text, flush=True)
        elif "machine" in line:
            self.machine = line["machine"]
        else:
            self.run((line["simulator"], line["benchmark"]), line)

    def run(self, entry, line):
        """The run LINE of ENTRY; its last one, where every one passed, writes the entry."""
        s, b = entry
        if entry in self.failed:
            return
        try:
            line |= {"judged": judged(b, line, OUT / s / b)}
            runs = self.lines[entry] = [*self.lines[entry], line]
            times = [r["window_s"] for r in runs]
            if not core.finished(times):
                return
            result = {"runs": [r["judged"] for r in runs], "machine": self.machine}
            if s == sim.NAME:
                result |= {"cycles": cycles_of(b, runs), "instructions": bench.window(self.numbers["benchmarks"][b])}
        except RunFailed as e:
            self.failed[entry] = str(e)
            print(f"# {b} {s}: {e}", flush=True)
            return
        self.entries = write(self.entries, {entry: {"key": self.keys[entry], **result}}, self.path)
        self.written.append(entry)
        if not core.settled(times):
            self.unsettled.append(entry)
        print(f"{b} {s}: {common.ratio_time(result['runs']):.3f} s", flush=True)

    def end(self, reason):
        """No more lines, for REASON: every entry not written failed."""
        for e in self.todo:
            if e not in self.written and e not in self.failed:
                self.failed[e] = f"{len(self.lines[e])} runs, not finished: {reason}"


def write(held, results, path):
    """HELD with the entries of RESULTS {entry: its fields}, written to PATH. Returns the entries."""
    date = utc_now()
    entries = {**held, **{(s, b): {"simulator": s, "benchmark": b, "date": date, **r} for (s, b), r in results.items()}}
    path.parent.mkdir(parents=True, exist_ok=True)
    part = path.with_suffix(".part")
    part.write_text(json.dumps(sorted(entries.values(), key=lambda e: (e["benchmark"], e["simulator"])), indent=1,
                               sort_keys=True) + "\n")
    part.replace(path)
    return entries


# The tables

def table(entries, why):
    """The ratios of ENTRIES, a stale one (WHY) with its reason."""
    head = (f"{'benchmark':<15} {'simulator':<11} {'ratio':>8} {'time s':>8} {'rt':>7} {'memory MB':>9}  "
            f"{'measured':<10}  note")
    lines, older = [head, "-" * len(head)], []
    for b in BENCHMARKS:
        ours = entries.get((sim.NAME, b))
        our_time = common.ratio_time(ours["runs"]) if ours else None
        for s in SIMULATORS:
            if (e := entries.get((s, b))) is None:
                lines.append(f"{b if s == sim.NAME else '':<15} {s:<11} {'-':>8}  not measured")
                continue
            time_s = common.ratio_time(e["runs"])
            ratio = f"{time_s / our_time:.2f}" if ours else "-"
            rt = f"{ours['cycles'] / CLOCK_HZ / time_s:.2f}" if ours else "-"
            # Renode's runs share a process, whose memory is no benchmark's; older entries still hold it
            memory = "-" if s == renode.NAME else f"{max(r['memory'] for r in e['runs']) / 1e6:.1f}"
            notes = [f"stale: {why[s, b]}"] if (s, b) in why else []
            if s != sim.NAME and ours and e["date"] < ours["date"]:
                older.append(b)
            lines.append(f"{b if s == sim.NAME else '':<15} {s:<11} {ratio:>8} {time_s:>8.3f} {rt:>7} "
                         f"{memory:>9}  {e['date'][:10]:<10}  {'; '.join(notes)}")
    if older:
        lines.append(f"rivals from an older date than ours: {', '.join(dict.fromkeys(older))}")
    return "\n".join(lines)


def current_name(benchmark):
    """BENCHMARK's name in BENCHMARKS: an Embench kernel's name of a file from before its "embench-" prefix gets it."""
    prefixed = f"embench-{benchmark}"
    return prefixed if benchmark not in BENCHMARKS and prefixed in build.EMBENCH_KERNELS else benchmark


def compare(ours, theirs, benchmarks=BENCHMARKS):
    """--against: sim's time per benchmark of OURS beside THEIRS (common.ratio_time each, an older name matched by
    current_name), and the change."""
    theirs = {(s, current_name(b)): e for (s, b), e in theirs.items()}
    head = f"{'benchmark':<30} {'time s':>8} {'against s':>9} {'change':>8}  {'measured':<10}  {'against':<10}"
    lines, changes = [head, "-" * len(head)], []
    for b in benchmarks:
        a, t = ours.get((sim.NAME, b)), theirs.get((sim.NAME, b))
        mine, other = (f"{common.ratio_time(e['runs']):.3f}" if e else "-" for e in (a, t))
        if not a or not t:
            lines.append(f"{b:<30} {mine:>8} {other:>9}  not in both")
            continue
        mine, other = common.ratio_time(a["runs"]), common.ratio_time(t["runs"])
        changes.append(mine / other - 1)
        lines.append(f"{b:<30} {mine:>8.3f} {other:>9.3f} {changes[-1]:>+8.1%}  {a['date'][:10]:<10}  "
                     f"{t['date'][:10]:<10}")
    if changes:
        lines.append(f"change of sim's time: median {statistics.median(changes):+.1%}, from {min(changes):+.1%} to "
                     f"{max(changes):+.1%}, over {len(changes)} benchmarks")
    return "\n".join(lines)


# The machines

def say(text):
    print(text, flush=True)


@contextlib.contextmanager
def signals_noted():
    """Notes a signal instead of handling it; at the end, the first one goes to the handler from before."""
    noted = []
    before = {sig: signal.signal(sig, lambda signum, _frame: noted.append(signum)) for sig in SIGNALS}
    try:
        yield
    finally:
        for sig, handler in before.items():
            signal.signal(sig, handler)
        if noted:
            signal.raise_signal(noted[0])


def follow(cmd, what, timeout, on_line=say, end=signal.SIGKILL):
    """CMD to its end, each line of its stdout to ON_LINE as it comes. StepFailed naming WHAT where it fails or takes
    over TIMEOUT seconds; then, and on a signal, its process group gets the signal END, and SIGKILL after END_TIMEOUT."""
    proc, late = None, threading.Event()

    def kill(signum):
        with contextlib.suppress(ProcessLookupError):
            os.killpg(proc.pid, signum)

    def expire():
        late.set()
        kill(end)
    timers = [threading.Timer(timeout, expire), threading.Timer(timeout + END_TIMEOUT, kill, [signal.SIGKILL])]
    try:
        with signals_noted():  # a signal raises once the finally below knows the process
            try:
                proc = subprocess.Popen(list(map(str, cmd)), cwd=common.ROOT, stdin=subprocess.DEVNULL,
                                        stdout=subprocess.PIPE, text=True, errors="replace", start_new_session=True)
            except OSError as e:
                raise StepFailed(f"{what}: {cmd[0]}: {e.strerror or e}") from None
            for timer in timers:
                timer.start()
        for line in proc.stdout:
            on_line(line.rstrip("\n"))
        proc.wait()
    finally:
        with signals_noted():
            for timer in timers:
                timer.cancel()
            if proc and proc.poll() is None:
                kill(end)
                try:
                    proc.wait(END_TIMEOUT)
                except subprocess.TimeoutExpired:
                    kill(signal.SIGKILL)
                    proc.wait()
            if proc:
                proc.stdout.close()
    if late.is_set():
        raise StepFailed(f"{what}: no end within {timeout / 60:.0f} min")
    if proc.returncode:
        raise StepFailed(f"{what}: exit {proc.returncode}")


def client(command, *args, timeout, on_line=say):
    """The ssh-runner client's COMMAND with ARGS."""
    follow(["node", CLIENT, command, *args], f"ssh-runner {command}", timeout, on_line)


@contextlib.contextmanager
def ssh_runner():
    """The id of an ssh-runner session, stopped at the end, however it ends."""
    found = []

    def line(text):  # the client names the session before it waits for the runner
        if (m := re.search(r"\bsession ([0-9a-f]{8})$", text)) and not found:
            found.append(m[1])
        say(text)
    try:
        client("start", timeout=START_TIMEOUT, on_line=line)
        if not found:
            raise StepFailed("ssh-runner start: it named no session")
        yield found[0]
    finally:
        if found:
            with signals_noted():
                stop(found[0])


def stop(session):
    """Ends SESSION: by the client, else, where it doesn't know the session, as one whose start was cut off, by
    cancelling its run, which carries the session's id in its title; all within SESSION_END_TIMEOUT."""
    deadline = time.monotonic() + SESSION_END_TIMEOUT

    def left():
        return min(20, max(1, deadline - time.monotonic()))
    with contextlib.suppress(StepFailed):
        return client("stop", session, timeout=STOP_TIMEOUT)
    for _ in range(5):  # GitHub lists a run some seconds after its dispatch
        if time.monotonic() >= deadline:
            break
        with contextlib.suppress(BenchError, ValueError):
            runs = json.loads(common.run(["gh", "run", "list", "--limit", "50", "--json",
                                          "databaseId,displayTitle,status"], timeout=left()))
            if run := next((r for r in runs if r["displayTitle"].endswith(session)), None):
                if run["status"] != "completed":
                    common.run(["gh", "run", "cancel", run["databaseId"]], timeout=left())
                return None
        time.sleep(2)
    print(f"bench-reference: ssh-runner session {session} may still run; it ends by itself after 30 idle minutes",
          file=sys.stderr, flush=True)
    return None


def need(*programs):
    for program in programs:
        if not shutil.which(program):
            raise BenchError(f"no {program} on the PATH (env/README.md)")


class Machines:
    """This machine with its kept parts, the ssh-runner, and the cloud machine."""

    def __init__(self):
        self.parts = bundle.Parts()

    def rival_keys(self, simulators):
        """{entry: key} of the competitors SIMULATORS on every benchmark, from their inputs; only the ELFs are built."""
        elfs = {s: bundle.elf_dir(SIMULATORS[s].TARGET) for s in simulators}
        parts = {s: SIMULATORS[s].key_parts() for s in simulators}
        return {(s, b): entry_key(MACHINE, SIMULATORS[s], parts[s], elfs[s] / f"{b}.elf", dict(core.RUNS))
                for b in BENCHMARKS for s in simulators}

    def sim_keys(self):
        """{entry: key} of sim on every benchmark, from its kept runner."""
        parts, elfs = sim.key_parts(self.parts.path("sim") / "bin/bench"), bundle.elf_dir(sim.TARGET)
        return {(sim.NAME, b): entry_key(MACHINE, sim, parts, elfs / f"{b}.elf", dict(core.RUNS)) for b in BENCHMARKS}

    def kept(self, kind):
        return self.parts.kept(kind)

    def provide(self, kinds):
        """Has every part of KINDS here: the missing ones are built on an ssh-runner, which starts only for them."""
        need("cloudlift")  # before a build for it
        missing = [k for k in bundle.PARTS if k in kinds and not self.kept(k)]
        if not missing:
            return
        need("node")
        if not CLIENT.is_file():
            raise BenchError(f"no ssh-runner client at {CLIENT} (env/README.md)")
        print(f"built on an ssh-runner: {', '.join(missing)}", flush=True)
        wanted = ",".join(f"{k}={self.parts.hash(k)}" for k in missing)
        packages = " ".join(PACKAGES[k] for k in missing if k in PACKAGES)
        self.parts.root.mkdir(parents=True, exist_ok=True)
        with tempfile.TemporaryDirectory(dir=self.parts.root, prefix=".new-") as directory:
            with ssh_runner() as session:
                client("sync", session, "./", ":", timeout=SYNC_TIMEOUT, on_line=lambda text: None)
                client("exec", session, f"{INSTALL.format(packages) if packages else ''}{BUILD}{wanted}",
                       timeout=BUILD_TIMEOUT)
                client("sync", session, f":{REMOTE}/", f"{directory}/", timeout=SYNC_TIMEOUT, on_line=lambda text: None)
            self.parts.keep({k: pathlib.Path(directory) / k for k in missing})

    @contextlib.contextmanager
    def bundle(self, entries):
        """The directory of the bundle of ENTRIES, whose parts are here. It lies in the tool cache: cloudlift uploads the
        whole repository of a directory inside one."""
        with tempfile.TemporaryDirectory(dir=self.parts.root.parent) as directory:
            bundle.make(pathlib.Path(directory), entries, self.parts)
            yield pathlib.Path(directory)

    def prune(self):
        self.parts.prune()

    def measure(self, directory, on_line):
        """The jobs of the bundle DIRECTORY on a cloud machine, each line of its stdout to ON_LINE. cloudlift deletes its
        machine on SIGINT."""
        follow(["cloudlift", "run", "--instance", MACHINE["instance"], "--image", MACHINE["image"], "--timeout",
                f"{MEASURE_MINUTES}m", "--workdir", directory, "--", MEASURE + shlex.quote(MACHINE["cpu"])],
               "cloudlift", MEASURE_TIMEOUT, on_line, signal.SIGINT)


def named(value, known, what):
    """The names of the comma-separated VALUE (None: all KNOWN), each checked, and once."""
    names = list(known) if value is None else list(dict.fromkeys(value.split(",")))
    if bad := [n for n in names if n not in known]:
        raise BenchError(f"unknown {what} {bad[0]!r}, one of {', '.join(known)}")
    return names


def main(argv, machines=Machines, path=PATH):
    ap = argparse.ArgumentParser(prog="bench-reference")
    ap.add_argument("--force", action="store_true",
                    help="run every selected entry, not only the missing or stale ones")
    ap.add_argument("--simulator", metavar="S,...", help=f"only these, of {', '.join(SIMULATORS)}")
    ap.add_argument("--benchmark", metavar="B,...", help="only these")
    ap.add_argument("--against", metavar="FILE|REF",
                    help="compare sim's entries with FILE's or with the file committed at REF; runs nothing")
    a = ap.parse_args(argv)
    simulators = named(a.simulator, SIMULATORS, "simulator")
    benchmarks = named(a.benchmark, BENCHMARKS, "benchmark")
    if a.against:
        print(compare(load(path), against(a.against), benchmarks))
        return
    held, here, ours = load(path), machines(), sim.NAME in simulators
    rivals = [s for s in simulators if s != sim.NAME]

    def current(with_sim):
        return here.rival_keys(rivals) | (here.sim_keys() if with_sim else {})

    def selected():
        return schedule(to_run(why, keys, a.force, simulators, benchmarks))
    known = not ours or here.kept("sim")  # sim's keys need its runner
    keys = current(ours and known)
    why = stale(held, keys)
    todo = selected()
    if needed := {k for s, _ in todo for k in bundle.PARTS_OF[s]} | (set() if known else set(bundle.PARTS_OF[sim.NAME])):
        here.provide(needed)
    if not known:
        keys |= here.sim_keys()  # the rivals' keys stay those of the parts' hashes
        why = stale(held, keys)
        todo = selected()
    announce(todo, keys, why)
    done = Entries(held, todo, keys, None, path)
    if todo:
        with here.bundle(todo) as directory:
            now = current(ours)  # the keys hold what the bundle got, though a build may lie between
            if changed := [e for e in todo if now[e] != keys[e]]:
                raise BenchError(f"{changed[0][1]} {changed[0][0]}: an input has changed since the start; run it again")
            if any(s == sim.NAME for s, _ in todo):
                done.numbers = json.loads((directory / "numbers.json").read_text())
            reason = "the machine sent no more"
            try:
                here.measure(directory, done.line)
            except StepFailed as e:
                reason = str(e)
            done.end(reason)
    if done.written:
        print(f"wrote {path} ({len(done.written)} entries); commit it")
    print(table(done.entries, {e: w for e, w in why.items() if e not in done.written}))
    if unchecked := [s for s in SIMULATORS if s not in simulators]:
        print(f"not checked whether stale: {', '.join(unchecked)}")
    print(PRECISION)
    for s, b in done.unsettled:
        print(f"not settled after {core.RUNS['most']} runs: {b} {s}")
    if done.failed:
        for (s, b), reason in done.failed.items():
            print(f"not measured: {b} {s}: {reason}")
        raise BenchError(f"{len(done.failed)} of {len(todo)} combinations not measured, their old entries kept")
    here.prune()


def announce(todo, keys, why):
    """What runs, and WHY."""
    print(f"{len(todo)} of {len(keys)} entries run", flush=True)
    for e in todo:
        print(f"  {e[1]} {e[0]}: {why.get(e, 'forced')}", flush=True)


def on_signal(signum, _frame):
    """A signal raises in this thread, so what runs is stopped first; later ones are ignored."""
    for sig in SIGNALS:
        signal.signal(sig, signal.SIG_IGN)
    raise BenchError(f"stopped by signal {signum}")


if __name__ == "__main__":
    for sig in SIGNALS:
        signal.signal(sig, on_signal)
    common.command(main, "bench-reference")
