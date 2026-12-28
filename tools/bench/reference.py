#!/usr/bin/env python3
# /// script
# requires-python = ">=3.13"
# dependencies = ["jeepney==0.9.0"]  # pinned: the D-Bus client of the platform profile's hold (pure Python)
# ///
"""`./x bench-reference`: our simulator, sim, against QEMU, QEMU with -icount, Renode, and Unicorn in wall time,
on a quiet machine (specs/architecture/benchmarks.md, "./x bench-reference"). The measurement and its gates are core.py's.

  tools/bench/reference.py [--force] [--simulator S,...] [--benchmark B,...] [--check] [--timeout MIN]
  tools/bench/reference.py --against FILE|REF [--benchmark B,...]
  tools/bench/reference.py --sim-runner FILE --out FILE [--benchmark B,...] [--timeout MIN]

bench/reference/reference.json holds an entry per simulator and benchmark: its key, its date, its run with what the
gates saw, and sim's guest cycles and instructions: the window's host instructions of the gate build
(bench.tree_numbers, counted once before the runs where sim runs), from which `./x bench` scales the realtime factor. A
key has the machine (core.machine_key), core.py's sha256, the adapter's and what it names (binary, libraries, harness
inputs), the hash of the ELF's loaded segments, the number of runs, and a competitor's rate of an ELF of the bench peripherals. The
command runs the entries that are missing or whose key changed (--force: every one), of the named simulators and
benchmarks, benchmark by benchmark, each simulator alone. Each combination is tried in turn until an attempt passes: a
pre-check, then one run to its end, watched (core.Monitor), then the gates' check of what it saw (core.check);
the first that passes is written to the file at once. Only a gate's refusal is tried again, until --timeout; any other
failure ends its combination at once. Every attempt, accepted or not, is a line of
target/bench-reference/attempts.jsonl. The command then names each combination not accepted with its last reason and its
attempts, and exits 1. --check runs each accepted combination once more and flags a time that differs by more than
CHECK_LIMIT. --against compares sim's entries with those of FILE or of REF's committed file, running nothing.
--sim-runner measures sim alone with another tree's runner on every benchmark whose ELF equals that of the reference
file's sim entry, into the --out file, without instruction counts; the runner must run the bench machine, as a tree at
connections feature 6c or later builds it (an earlier tree's runs the CPU-only machine, where membench-registers fails
its run). Before any run, one call of sigbench's K1 on plain QEMU must stop at its first access to the bench peripherals'
window (sig_guard). A failure is one line on stderr and exit 1.
"""
import argparse, contextlib, datetime, json, os, pathlib, re, signal, statistics, sys, time, types

sys.dont_write_bytecode = True
sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
import bench  # noqa: E402
import build  # noqa: E402
import common  # noqa: E402
import core  # noqa: E402
from common import BENCHMARKS, CLOCK_HZ, BenchError, RunFailed, best  # noqa: E402
from sims import qemu, qemu_icount, renode, sim, unicorn  # noqa: E402
from tool import mold  # noqa: E402
from tool.install import ToolError  # noqa: E402

SIMULATORS = {a.NAME: a for a in (sim, qemu, qemu_icount, renode, unicorn)}
RUNS = 1  # an entry's: the first run that passes the gates
# The limits below are the human's (2026-12-07); their evidence: the runs of bench/reference/reference.json (core.py).
TIMEOUT_MIN = 60  # the whole command, the only end of the attempts. Every combination's best quiet window adds up to
#   10.5 min (sim 0.4, qemu 1.2, qemu-icount 1.6, renode 3.0, unicorn 4.2), with a start and a pre-check each. The
#   gates of 2026-12-11 accept 119 of the 124 real attempts of that day (core.py), so a refused attempt is rare.
CHECK_LIMIT = 0.08  # --check: two consecutive quiet runs of sim (2026-12-07, windows of 50 ms or more, 233 pairs
#   under the gates) differ by 1.5 % in the median, 7.8 % in nine of ten, 64.8 % at worst; the competitors' 4.6 %.


def simulators_of(benchmark):
    """The simulators that run BENCHMARK: all but Unicorn for irqbench's and for fpbench's switch kernel, since it has
    no exception model (specs/architecture/benchmarks.md, "irqbench"); sim, QEMU -icount, and Renode for irqbench's
    SysTick kernels, since plain QEMU's ticks are host time (specs/architecture/benchmarks.md, "Decisions"), and for
    membench-registers', sigbench's, and dmabench's, since plain QEMU and Unicorn have no instant for the bench
    peripherals (specs/architecture/bench-board.md, "The guest's time")."""
    if benchmark in [*build.IRQBENCH_SYSTICK, *build.BENCH_BOARD]:
        return [s for s in SIMULATORS if s in (sim.NAME, qemu_icount.NAME, renode.NAME)]
    exceptions = [*build.IRQBENCH, *build.IRQBENCH_PENDSV, "fpbench-switch"]
    return [s for s in SIMULATORS if not (s == unicorn.NAME and benchmark in exceptions)]


PATH = common.REFERENCE
OUT = core.ROOT / "target/bench/reference"
ATTEMPTS = pathlib.Path("target/bench-reference/attempts.jsonl")  # under core.ROOT; every attempt's line. Why (the
#   human's, 2026-12-11): a refused run's time beside the accepted ones judges a limit from data, the siblings' first.
PRECISION = ("Precision: one run against one, under the gates: an accepted run is within about 7.5 % of a quiet run's "
             "time in nine of ten cases and about 11 % at most, where QEMU's embench-nsichneu varies by about 10 % on "
             "its own; recent heavy load adds 1 to 4 %, which no gate sees. Which simulator is faster, and by how "
             "much, not 3 %.")
# Its evidence: the experiment of 2026-12-11 under the gates of that day (core.py; the tables in
#   specs/planned/vectors-and-speed/data/gates-2026-12-11/ at 983c36404): the accepted runs' slowdown over the median of the quiet
#   runs, p90 +6.0 to +7.9 % and at most +8.2 to +11.2 % per workload; QEMU embench-nsichneu's quiet runs alone spread
#   from -2.1 to +11.0 % (loose_chosen.txt, loose.txt). Recent heavy load: the experiment's quiet control runs,
#   interleaved with its loaded ones and passing every gate from a cool start, were +1.2 to +2.4 % slower in the median
#   than its block of quiet runs before (QEMU embench-nsichneu +4.8 %, within its spread).


def entry_key(machine, adapter, parts, elf, runs, module=core.__file__):
    """An entry's key: MACHINE, the sha256 of the measuring MODULE, of ADAPTER (its file), its PARTS, the hash of ELF's
    loaded segments, and the number of RUNS; and the "rate" of the bench peripherals' time base where ADAPTER applies one to ELF
    (build.bench_rate), no part of a key without one."""
    rate = adapter.rate(elf.stem) if hasattr(adapter, "rate") else None
    return {"machine": machine, "measuring": common.sha256(module), "adapter": common.sha256(adapter.__file__),
            "simulator": parts, "elf": common.elf_hash(elf), "runs": runs,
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


def against(name, root=core.ROOT):
    """The entries of the file NAME, else of the reference file committed at the git revision NAME."""
    if pathlib.Path(name).is_file():
        return load(pathlib.Path(name))
    rel = PATH.relative_to(core.ROOT)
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
    """The combinations [(simulator, benchmark)] of ENTRIES in order: benchmark by benchmark, ours first."""
    order = list(SIMULATORS)
    return sorted(entries, key=lambda e: (BENCHMARKS.index(e[1]) if e[1] in BENCHMARKS else len(BENCHMARKS), e[1],
                                          order.index(e[0]) if e[0] in order else len(order)))


def cycles_of(benchmark, r):
    """sim's guest cycles in the output of its run R; RunFailed where there are none."""
    found = re.search(r"^cycles ([1-9]\d*)$", r["stdout"], re.M)
    if not found:
        raise RunFailed(f"{benchmark}: sim printed no guest cycles")
    return int(found[1])


def utc_now():
    return datetime.datetime.now(datetime.timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ")


def log_attempt(log, entry, attempt, run, over, reason):
    """A line of the attempts log LOG (None: none): ENTRY's ATTEMPT, its verdict ("accepted", else its REASON and the
    gates OVER, core.check's, that it "exceeded"), and the measurement RUN without its output ("window_s" None where
    there is none)."""
    if log is None:
        return
    s, b = entry
    line = {"time": utc_now(), "benchmark": b, "simulator": s, "attempt": attempt, "accepted": reason is None,
            "reason": reason, "exceeded": list(over), "window_s": None,
            **{k: v for k, v in (run or {}).items() if k != "stdout"}}
    log.parent.mkdir(parents=True, exist_ok=True)
    with open(log, "a") as f:
        f.write(json.dumps(line) + "\n")


def attempt_line(entry, attempt, run, reason):
    """ENTRY's ATTEMPT on the console, accepted or not: the measurement RUN's window time, gate values (the siblings'
    mean share, the other threads' highest), mean clock, and temperatures; a refused one (REASON, the check's or a
    failure's) starts with `# `."""
    s, b = entry
    g = (run or {}).get("gates") or {}

    def value(key, unit, fmt="{:.0f}"):
        return "-" if g.get(key) is None else fmt.format(g[key]) + unit

    window = (run or {}).get("window_s")
    line = (f"{b} {s}: {'-' if window is None else f'{window:.3f} s'}, "
            f"siblings {value('siblings_mean_percent', ' %', '{:.1f}')}, "
            f"other threads {value('other_threads_percent', ' %', '{:.1f}')}, clock {value('clock_mhz_mean', ' MHz')}, "
            f"{value('temperature_go', '')}-{value('temperature', ' °C')}, attempt {attempt}")
    return line if reason is None else f"# {line}: {reason}"


def accepted(entry, run_one, stop_at, clock=time.monotonic, log=None):
    """(the first run of ENTRY by RUN_ONE(simulator, benchmark) that passes, with its "attempt", or None; the failed
    attempts' reasons; the number of attempts): a run's record of the gates is checked after its end (core.check); one
    refused, or a gate's refusal before or around it (core.GateExceeded), is tried again until one passes or STOP_AT
    (CLOCK's) comes; any other failure (a wrong verdict, no guest cycles, a crash, no debugger banner) ends it at once.
    An attempt the timeout cuts counts; with none, the reason is the timeout. Each attempt is a line of LOG."""
    s, b = entry
    reasons, k = [], 0
    while clock() < stop_at:
        k += 1
        try:
            r = run_one(s, b)
            if s == sim.NAME:
                r = {**r, "cycles": cycles_of(b, r)}
            over = core.check(r.get("gates") or {})
            reason = f"{b}: {'; '.join(over.values())}" if over else None
        except core.GateExceeded as e:
            r, over, reason = e.run, {}, str(e)
        except RunFailed as e:
            log_attempt(log, entry, k, None, {}, str(e))
            print(attempt_line(entry, k, None, f"failed, not a gate: {e}"), flush=True)
            return None, [*reasons, str(e)], k
        log_attempt(log, entry, k, r, over, reason)
        print(attempt_line(entry, k, r, reason), flush=True)
        if reason is None:
            return {**{name: v for name, v in r.items() if name != "stdout"}, "attempt": k}, reasons, k
        reasons.append(reason)
    return None, reasons or ["the overall timeout, not started"], k


def measured(entries, run_one, stop_at, clock=time.monotonic, on_accept=lambda e, r: None, log=None):
    """({entry: {"runs": [the accepted run], and sim's "cycles"}}, {entry: (its last reason, its attempts)}) of ENTRIES
    (accepted, each attempt a line of LOG), each in turn; ON_ACCEPT(entry, its result) as each is accepted."""
    results, failed = {}, {}
    for e in schedule(entries):
        run, reasons, attempts = accepted(e, run_one, stop_at, clock, log)
        if run is None:
            failed[e] = reasons[-1], attempts
            continue
        results[e] = {"runs": [run]}
        if "cycles" in run:
            results[e]["cycles"] = run.pop("cycles")
        on_accept(e, results[e])
    return results, failed


def checked(results, run_one, stop_at, clock=time.monotonic, log=None):
    """--check: {entry: the time of a second accepted run over the first, less 1, or the text why there is none} of
    RESULTS (each attempt a line of LOG); sim's guest cycles must agree."""
    found = {}
    for e in schedule(results):
        run, reasons, _ = accepted(e, run_one, stop_at, clock, log)
        if run is None:
            found[e] = f"no second run: {reasons[-1]}"
        elif run.get("cycles", results[e].get("cycles")) != results[e].get("cycles"):
            found[e] = f"guest cycles {run['cycles']}, not {results[e]['cycles']}"
        else:
            found[e] = run["window_s"] / results[e]["runs"][0]["window_s"] - 1
    return found


def check_lines(found):
    """The lines of --check's FOUND (checked): each difference over CHECK_LIMIT or reason, then a count."""
    flagged = [f"  {b} {s}: {d:+.1%}" if isinstance(d, float) else f"  {b} {s}: {d}"
               for (s, b), d in found.items() if not isinstance(d, float) or abs(d) > CHECK_LIMIT]
    return [f"check: {len(found) - len(flagged)} of {len(found)} within {CHECK_LIMIT:.0%} of a second run", *flagged]


def write(held, keys, results, path=PATH):
    """HELD with the entries of RESULTS {entry: {"runs", ...}}, written to PATH; BenchError, nothing written, unless each
    has RUNS runs. Returns the entries."""
    if any(len(r["runs"]) != RUNS for r in results.values()):
        raise BenchError("an entry without its run; nothing written")
    date = utc_now()
    entries = {**held, **{(s, b): {"simulator": s, "benchmark": b, "date": date, "key": keys[s, b], **r}
                          for (s, b), r in results.items()}}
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
        for s in simulators_of(b):
            if (e := entries.get((s, b))) is None:
                lines.append(f"{b if s == sim.NAME else '':<15} {s:<11} {'-':>8}  not measured")
                continue
            time_s = our_time if s == sim.NAME else best(e["runs"])
            ratio = f"{time_s / our_time:.2f}" if ours else "-"
            rt = f"{ours['cycles'] / CLOCK_HZ / time_s:.2f}" if ours else "-"
            notes = [f"stale: {why[s, b]}"] if (s, b) in why else []
            if s != sim.NAME and ours and e["date"] < ours["date"]:
                older.append(b)
            lines.append(f"{b if s == sim.NAME else '':<15} {s:<11} {ratio:>8} {time_s:>8.3f} {rt:>7} "
                         f"{max(r['memory'] for r in e['runs']) / 1e6:>9.1f}  {e['date'][:10]:<10}  {'; '.join(notes)}")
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


# The platform profile (the human's, 2026-12-08): core.PROFILE is held through power-profiles-daemon's D-Bus
#   HoldProfile, unprivileged, once from the first attempt (after the builds) to the end of the command (the human's,
#   2026-12-11; from 2026-12-09 it was held per run, so that a wait didn't run the chip hotter); an attempt whose profile
#   reads another (the daemon dropped the hold) takes it again. The connection stays open for the whole command, and a
#   crash releases the hold by closing it; the daemon then restores the profile before.
#   At the close, ProfileHold.restore sets the profile from before the command again where the
#   daemon left core.PROFILE with no hold. Why (2026-12-11, tuned-ppd's PPD interface): the daemon sometimes drops a
#   hold by itself about 50 ms after it switched to the profile, without restoring (in 2 of 3 short commands of 2 to 5 runs), and
#   the next hold then takes core.PROFILE for the profile before; a command left the human's balanced at performance.
#   Without the daemon on the system bus, the command fails at once unless the profile reads core.PROFILE
#   (core.require_performance), and the pre-check requires it too.
PROFILE_DAEMONS = (("org.freedesktop.UPower.PowerProfiles", "/org/freedesktop/UPower/PowerProfiles"),
                   ("net.hadess.PowerProfiles", "/net/hadess/PowerProfiles"))  # the current name, then the old one
PROFILE_WAIT_S = 5  # after the hold, until the profile file reads core.PROFILE
APPLICATION = "sim-bench-reference"
PROPERTIES = "org.freedesktop.DBus.Properties"


class SystemBus:
    """The system bus through jeepney (the package pinned in this script's metadata): call() returns a method's reply
    body, or raises BusError with the error's text."""

    def __init__(self):
        from jeepney.io.blocking import open_dbus_connection  # only a real command needs the package
        self.connection = open_dbus_connection(bus="SYSTEM")

    def call(self, name, path, interface, method, signature, args):
        from jeepney import DBusAddress, MessageType, new_method_call
        reply = self.connection.send_and_get_reply(
            new_method_call(DBusAddress(path, bus_name=name, interface=interface), method, signature, args), timeout=10)
        if reply.header.message_type == MessageType.error:
            raise BusError(f"{name}.{method}: {reply.body[0] if reply.body else 'error'}")
        return reply.body

    def close(self):
        self.connection.close()


class BusError(Exception):
    pass


class ProfileHold:
    """core.PROFILE from after the builds to the close, taken again where the daemon dropped it (open, attempt, close).
    BUS() opens the system bus (SystemBus), PROFILE() reads the profile (core.platform_profile), CHECK() is
    core.require_performance."""

    def __init__(self, bus=SystemBus, profile=core.platform_profile, check=core.require_performance, sleep=time.sleep):
        self.open_bus, self.profile, self.check, self.sleep = bus, profile, check, sleep
        self.bus = self.daemon = self.before = self.cookie = None  # before: the daemon's profile at the open

    def open(self):
        """The daemon found on the system bus (read-only), else the check at once: BenchError unless the profile reads
        core.PROFILE or there is none."""
        try:
            self.bus = self.open_bus()
        except (OSError, ImportError, BusError):
            self.bus = None  # no system bus: the check alone
        for name, path in PROFILE_DAEMONS if self.bus else ():
            try:
                self.before = self.bus.call(name, path, PROPERTIES, "Get", "ss", (name, "ActiveProfile"))[0][1]
            except BusError:
                continue  # this name isn't on the bus: the next, else the check alone
            self.daemon = name, path
            break
        if not self.daemon:
            try:
                self.check()
            except BenchError as e:
                self.close()
                raise BenchError(f"{e}, and no power-profiles-daemon on the system bus can hold it: set it as root") \
                    from None
        return self

    @contextlib.contextmanager
    def attempt(self):
        """core.PROFILE for one run (with the daemon): held from the first attempt to the close; a hold the daemon
        dropped (the profile reads another) is taken again. core.GateExceeded unless the profile reads it within
        PROFILE_WAIT_S."""
        if self.daemon and (self.cookie is None or self.profile() not in (None, core.PROFILE)):
            self.release()
            name, path = self.daemon
            self.cookie = self.bus.call(name, path, name, "HoldProfile", "sss",
                                        (core.PROFILE, "bench-reference measures wall time", APPLICATION))[0]
            for _ in range(round(PROFILE_WAIT_S / 0.1)):
                if self.profile() in (None, core.PROFILE):
                    break
                self.sleep(0.1)
            try:
                self.check()
            except BenchError as e:
                raise core.GateExceeded(f"{e}, {PROFILE_WAIT_S} s after power-profiles-daemon's hold") from None
        yield

    def release(self):
        """The hold given back, if any (closing the connection gives it back too)."""
        if self.cookie is None:
            return
        name, path = self.daemon
        try:
            self.bus.call(name, path, name, "ReleaseProfile", "u", (self.cookie,))
        except (OSError, BusError):
            pass
        self.cookie = None

    def restore(self):
        """The daemon's profile from the open set again where it reads core.PROFILE and no one holds it."""
        if not self.daemon or self.before in (None, core.PROFILE):
            return
        name, path = self.daemon
        try:
            active = self.bus.call(name, path, PROPERTIES, "Get", "ss", (name, "ActiveProfile"))[0][1]
            holds = self.bus.call(name, path, PROPERTIES, "Get", "ss", (name, "ActiveProfileHolds"))[0][1]
            if active == core.PROFILE and not holds:
                self.bus.call(name, path, PROPERTIES, "Set", "ssv", (name, "ActiveProfile", ("s", self.before)))
        except (OSError, BusError):
            pass  # the daemon's own restore is all there is

    def close(self):
        if self.bus:
            if self.daemon:
                self.release()
            self.restore()
            self.bus.close()
            self.bus = None



def same_elfs(reference, keys, benchmarks, where):
    """BenchError unless each of BENCHMARKS has an ELF in KEYS equal to that of sim's entry in REFERENCE (from WHERE):
    another runner is compared on the same guest code."""
    for b in benchmarks:
        e = reference.get((sim.NAME, b))
        if e is None or e["key"].get("elf") != keys[sim.NAME, b]["elf"]:
            raise BenchError(f"{b}: its ELF is not that of sim's entry in {where}" if e else
                             f"{b}: no sim entry in {where} to compare its ELF with")


# The guard of the bench peripherals on plain QEMU (specs/architecture/bench-competitors.md, "Decisions"): plain QEMU's
#   time is the host's, so its bench-peripherals device answers every access to their window with a bus error, and
#   an ELF that uses them stops at its first access, after its start trigger, with no output. One call of K1 for the an505
#   shows it, once per command, before any run; a device that answers would let them print host-time lines.
SIG_GUARD = "sigbench-periodic"
SIG_GUARD_FAULT = f"{SIG_GUARD}: stops 1f, not 120"  # common.verdict's message for that stop


def sig_guard_elf(elf):
    """ELF: one call of sigbench's K1, built for plain QEMU's platform layer. Raises BuildError or OSError."""
    fw, target = build.FW, qemu.TARGET
    build.link(elf, target, [fw / "common/startup.c", fw / "common/bench.c", fw / "targets" / target / "trigger.c",
                             fw / "membench/main_kernel.c", fw / "sigbench/periodic.c",
                             fw / "membench/membench_common.c"],
               [], [fw / "sigbench", fw / "membench", fw / "common"],
               ["-DMEMBENCH_SCALE=1", f"-DMEMBENCH_ELF={build.SIGBENCH[SIG_GUARD][0]}", "-DMEMBENCH_CALLS=1"])


def faults_on_plain_qemu(run, run_dir):
    """BenchError unless RUN(), the guard's run on plain QEMU in RUN_DIR, stops at its first access to the bench
    window: RunFailed with SIG_GUARD_FAULT, and nothing in RUN_DIR's out.bin."""
    try:
        run()
    except RunFailed as e:
        output = (run_dir / "out.bin").read_text(errors="replace") if (run_dir / "out.bin").exists() else ""
        if str(e) == SIG_GUARD_FAULT and not output:
            return
        found = f"{e}" + (f", its output {output[:200]!r}" if output else "")
    else:
        found = "it passed its verdict"
    raise BenchError(f"plain QEMU: one call of {SIG_GUARD} did not fault at its first access to the bench window "
                     f"({found}); its bench-peripherals device would give the bench board the host's time")


def sig_guard(out, cpus):
    """The guard of sigbench on plain QEMU (faults_on_plain_qemu), its ELF built and run in OUT, pinned to CPUS."""
    out.mkdir(parents=True, exist_ok=True)
    elf, run_dir = out / f"{SIG_GUARD}.elf", out / qemu.NAME
    try:
        sig_guard_elf(elf)
    except (build.BuildError, OSError) as e:
        raise BenchError(f"bench build: {e}") from None

    def run():
        argv, gdb, env = qemu.command(elf, run_dir, 0)
        core.measure(argv, run_dir, benchmark=SIG_GUARD, cpus=cpus, iterations=build.BENCH_COREMARK_ITERATIONS,
                     gdb=gdb, env=env)
    faults_on_plain_qemu(run, run_dir)


def runner_adapter(runner):
    """sim's adapter with RUNNER, the runner of another tree's build, on the bench machine: its key's simulator part is
    the hash of that runner and of its libraries."""
    runner = pathlib.Path(runner).resolve()
    if not runner.is_file():
        raise BenchError(f"{runner}: no runner")

    def key_parts():
        return {"files": {n: common.sha256(p) for n, p in sorted({runner.name: runner,
                                                                    **core.libraries(runner)}.items())}}
    return types.SimpleNamespace(NAME=sim.NAME, TARGET=sim.TARGET, CORES=sim.CORES, __file__=sim.__file__,
                                 key_parts=key_parts, command=lambda elf, run_dir, index: ([runner, elf], None, None))


class Context:
    """The CPUs by an adapter's cores, the ELFs, sim's runner (RUNNER: another tree's, sim alone, no instruction count),
    every entry's key (its machine part of the CPUs its simulator runs on), the gates' monitor, and the overall
    timeout's STOP_AT (monotonic, set by main); run_one, an attempt, and numbers, the tree's of `./x bench`. With
    QEMU among its adapters, the guard of sigbench on plain QEMU (sig_guard) passes first."""
    stop_at = None

    def __init__(self, runner=None, hold=ProfileHold):
        self.hold = hold().open()  # the daemon, or the profile checked, before anything is built; closed by close
        try:
            self.prepare(runner)
        except BaseException:
            self.hold.close()
            raise

    def prepare(self, runner):
        self.runner = runner
        self.adapters = {sim.NAME: runner_adapter(runner)} if runner else SIMULATORS
        self.cpus = {n: core.choose_cpus(n) for n in sorted({a.CORES for a in self.adapters.values()})}
        try:
            self.elfs = {a.TARGET: build.elf_dir(a.TARGET) for a in self.adapters.values()}
        except (build.BuildError, OSError) as e:
            raise BenchError(f"bench build: {e}") from None
        if not runner:
            sim.build_runner()
        with self.hold.attempt():  # the key records the EPP of the runs, which the held profile sets
            machines = {n: core.machine_key(cpus) for n, cpus in self.cpus.items()}
        parts = {s: a.key_parts() for s, a in self.adapters.items()}  # builds QEMU, which the guard runs
        if qemu.NAME in self.adapters:
            sig_guard(OUT / "sig-guard", self.cpus[qemu.CORES])
        self.keys = {(s, b): entry_key(machines[a.CORES], a, parts[s], self.elfs[a.TARGET] / f"{b}.elf", RUNS)
                     for b in BENCHMARKS for s, a in self.adapters.items()
                     if s in simulators_of(b)}
        self.index = iter(range(1, 1 << 30))
        self.monitor = core.Monitor(sorted(set().union(*self.cpus.values())), profile_quiet=not self.hold.daemon)

    def run_one(self, simulator, benchmark):
        if self.monitor.thread is None:  # after the builds and the count: they keep every CPU
            self.monitor.start()
        a = self.adapters[simulator]
        return core.run_adapter(a, benchmark, OUT, next(self.index), cpus=self.cpus, elf_dir=self.elfs[a.TARGET],
                                monitor=self.monitor, stop_at=self.stop_at, hold=self.hold.attempt)

    def close(self):
        try:
            self.monitor.close()
        finally:
            self.hold.close()

    def numbers(self):
        return None if self.runner else bench.tree_numbers()


def named(value, known, what):
    """The names of the comma-separated VALUE (None: all KNOWN), each checked."""
    names = list(known) if value is None else value.split(",")
    if bad := [n for n in names if n not in known]:
        raise BenchError(f"unknown {what} {bad[0]!r}, one of {', '.join(known)}")
    return names


def main(argv, context=Context, path=PATH, clock=time.monotonic):
    ap = argparse.ArgumentParser(prog="bench-reference")
    ap.add_argument("--force", action="store_true",
                    help="run every selected entry, not only the missing or stale ones")
    ap.add_argument("--simulator", metavar="S,...", help=f"only these, of {', '.join(SIMULATORS)}")
    ap.add_argument("--benchmark", metavar="B,...", help="only these")
    ap.add_argument("--check", action="store_true",
                    help=f"run each accepted combination once more; flag a difference over {CHECK_LIMIT * 100:g} %%")
    ap.add_argument("--timeout", type=float, default=TIMEOUT_MIN, metavar="MIN",
                    help=f"of the whole command, in minutes (default {TIMEOUT_MIN})")
    ap.add_argument("--against", metavar="FILE|REF",
                    help="compare sim's entries with FILE's or with the file committed at REF; runs nothing")
    ap.add_argument("--sim-runner", metavar="FILE",
                    help="sim alone with this runner of another tree's build, on the benchmarks whose ELF is that "
                         "of the reference file's sim entry; a runner of the bench machine, of a tree at connections "
                         "feature 6c or later; no instruction count; needs --out")
    ap.add_argument("--out", metavar="FILE", help="the entries' file instead of the reference file")
    a = ap.parse_args(argv)
    simulators = named(a.simulator, SIMULATORS, "simulator")
    benchmarks = named(a.benchmark, BENCHMARKS, "benchmark")
    if a.against:
        print(compare(load(path), against(a.against), benchmarks))
        return
    if a.sim_runner and (not a.out or a.simulator not in (None, sim.NAME)):
        raise BenchError("--sim-runner measures sim alone and needs --out")
    simulators = [sim.NAME] if a.sim_runner else simulators
    out = pathlib.Path(a.out).resolve() if a.out else path
    ctx, held = (context(runner=a.sim_runner) if a.sim_runner else context()), load(out)
    if a.sim_runner:
        same_elfs(load(path), ctx.keys, benchmarks, path)
    path = out
    ctx.stop_at = stop_at = clock() + a.timeout * 60
    why = stale(held, ctx.keys)
    todo = to_run(why, ctx.keys, a.force, simulators, benchmarks)
    print(f"{len(todo)} of {len(ctx.keys)} entries run", flush=True)
    for e in todo:
        print(f"  {e[1]} {e[0]}: {why.get(e, 'forced')}", flush=True)
    failed, check, written, log = {}, None, [held], core.ROOT / ATTEMPTS
    try:
        if todo:
            numbers = ctx.numbers() if any(s == sim.NAME for s, _ in todo) else None

            def record(e, r):  # as each is accepted: a stopped run loses none
                if e[0] == sim.NAME and numbers:
                    r["instructions"] = bench.window(numbers["benchmarks"][e[1]])
                written[0] = write(written[0], ctx.keys, {e: r}, path)
            results, failed = measured(todo, ctx.run_one, stop_at, clock, record, log)
            if a.check:
                check = checked(results, ctx.run_one, stop_at, clock, log)
            if results:
                print(f"wrote {path} ({len(results)} entries)" + ("" if a.out else "; commit it"))
    finally:
        if close := getattr(ctx, "close", None):
            close()
    held = written[0]
    print(f"{table(held, {e: w for e, w in why.items() if e not in todo or e in failed})}\n{PRECISION}")
    if check is not None:
        print("\n".join(check_lines(check)))
    if failed:
        for (s, b), (reason, attempts) in failed.items():
            print(f"not accepted: {b} {s}: {reason} ({attempts} attempts)")
        raise BenchError(f"{len(failed)} of {len(todo)} combinations not accepted, nothing recorded for them")


def on_signal(signum, _frame):
    """A signal raises in this thread, so the run in progress kills its processes first; later ones are ignored."""
    for sig in core.CLEANUP_SIGNALS:
        signal.signal(sig, signal.SIG_IGN)
    raise BenchError(f"stopped by signal {signum}")


if __name__ == "__main__":
    for sig in core.CLEANUP_SIGNALS:
        signal.signal(sig, on_signal)
    try:
        os.environ["PATH"] = os.pathsep.join([*mold.env(), *filter(None, [os.environ.get("PATH")])])
    except ToolError as e:
        sys.exit(f"x bench-reference: {e}")
    common.command(main, "bench-reference")
