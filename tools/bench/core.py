"""The measuring script of `./x bench-reference` (specs/architecture/benchmarks.md): it runs on the cloud machine, in the
bundle's directory (bundle.py), with no file of the repository beside it, so it imports only the standard library.
Every reference entry's key holds its sha256.

  core.py CPU

It fails where the machine's CPU isn't the model CPU or a program of the bundle lacks a library. Then it runs each job of
jobs.json alone, pinned to the job's cores, until the times settle (RUNS) or a run fails, and prints one JSON line per
run, after one with the machine; the verdict on a run is reference.py's. The stop protocol: the simulator writes '1',
'2', '0', or 'f' to the FIFO `stop` at the triggers (BKPT #1, #2), its end (BKPT #0), or another stop, and waits for a
byte on `go`."""
import contextlib, json, os, pathlib, re, select, shutil, signal, socket, subprocess, sys, tempfile, time

BUNDLE, RUN = "@BUNDLE@", "@RUN@"  # in a job's texts: the bundle's directory, and the run's, its working directory
# Each job repeats until the slower of its last two runs takes at most `within` times the faster one's time, from `least`
# to `most` runs; the fastest of them all counts (common.ratio_time). The entries' keys hold it.
RUNS = {"within": 1.05, "least": 2, "most": 10}
RUN_TIMEOUT, ACK_TIMEOUT, START_TIMEOUT = 300, 30, 30  # seconds
PASSED = "01000000"  # r0.bin of a benchmark that passed its own verdict, in hex
TAIL = 2000  # characters kept of a run's output


def host(cpu, root=pathlib.Path("/")):
    """{"cpu", "microcode", "kernel"} of the machine, by ROOT's /proc; exits where its CPU isn't the model CPU."""
    info = dict(re.findall(r"^([^\t:]+?)\s*: (.*)$", (root / "proc/cpuinfo").read_text().split("\n\n")[0], re.M))
    if info.get("model name") != cpu:
        sys.exit(f"bench-reference: the machine's CPU is {info.get('model name')!r}, not {cpu!r}")
    return {"cpu": cpu, "microcode": info.get("microcode"), "kernel": os.uname().release}


def check_libraries(bundle):
    """Exits where a program or the library of BUNDLE lacks a shared library."""
    for path in [*(bundle / "bin").glob("*"), *(bundle / "lib").glob("*"), *(bundle / "renode").glob("renode")]:
        r = subprocess.run(["ldd", path], stdin=subprocess.DEVNULL, capture_output=True, text=True, timeout=60)
        if missing := re.findall(r"^\s*(\S+) => not found", r.stdout, re.M):
            sys.exit(f"bench-reference: {path.name} lacks {', '.join(missing)}")


def read_byte(fd, timeout, alive):
    """One byte from FD within TIMEOUT seconds while ALIVE() holds, else None."""
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        if select.select([fd], [], [], 0.2)[0]:
            return os.read(fd, 1)
        if not alive():
            return None
    return None


def peak_memory(pid):
    """The peak resident memory of the process PID in bytes (VmHWM), or None."""
    try:
        found = re.search(r"^VmHWM:\s+(\d+) kB$", pathlib.Path(f"/proc/{pid}/status").read_text(errors="replace"), re.M)
    except (FileNotFoundError, ProcessLookupError):
        return None
    return int(found[1]) * 1024 if found else None


def kill(proc):
    """Ends the process group of PROC, a process of its own session that isn't reaped yet."""
    if proc.poll() is None:
        os.killpg(proc.pid, signal.SIGKILL)
    proc.wait()


class Simulator:
    """The simulator's process `proc`, one at most. A job with "again" leaves it for the next such job, which has it
    begin anew through its monitor; any other job, and a run that fails, ends it."""

    def __init__(self):
        self.proc = self.port = self.monitor = None

    def reusable(self, job):
        return job["again"] is not None and self.proc is not None and self.proc.poll() is None

    def again(self, command):
        """Has the process begin anew by the monitor's COMMAND."""
        if self.monitor is None:
            self.monitor = socket.create_connection(("127.0.0.1", self.port), ACK_TIMEOUT)
        self.monitor.sendall(f"{command}\n".encode())

    def end(self):
        if self.monitor:
            self.monitor.close()
        if self.proc:
            kill(self.proc)
        self.proc = self.port = self.monitor = None


def measure(job, bundle, run_dir, simulator):
    """One run of JOB in RUN_DIR, pinned to its cores, in the process of SIMULATOR (a Simulator) or a new one, which
    finds RUN_DIR emptied: {"stops", "window_s" (the wall time from the go of the stop '1' to the stop '2') and "memory"
    (the simulator's peak at '2'; no key where the job has "again", since a shared process's peak is no run's), both
    None without that stop, "bench_out" (out.bin's text) and "r0" (r0.bin in hex),
    None without the file, the ends of the run's "stdout" and "log" (stderr and the debugger), and "error", why it ended
    early, or None}."""
    def at(text):
        return text.replace(BUNDLE, str(bundle)).replace(RUN, str(run_dir))
    reuse = simulator.reusable(job)
    if not reuse:
        simulator.end()
        shutil.rmtree(run_dir, ignore_errors=True)
        run_dir.mkdir(parents=True)
    for name in ("stop", "go", "out.bin", "r0.bin"):
        (run_dir / name).unlink(missing_ok=True)
    for name, text in job["files"].items():
        (run_dir / name).write_text(at(text))
    fds = {}
    for name in ("stop", "go"):
        os.mkfifo(run_dir / name)
        fds[name] = os.open(run_dir / name, os.O_RDWR)  # never blocks; the far side may open and close it
    cpus = sorted(os.sched_getaffinity(0), reverse=True)[:job["cores"]]
    pin, env = ["taskset", "-c", ",".join(map(str, cpus))], {**os.environ, **{k: at(v) for k, v in job["env"].items()}}
    stops, times, memory, error, gdb, ended = "", {}, None, None, None, False
    stdout, log = run_dir / "stdout.txt", run_dir / "log.txt"
    before = {p: p.stat().st_size if p.exists() else 0 for p in (stdout, log)}  # the output of the process's other runs

    def output(path):
        return path.read_bytes()[before[path]:].decode(errors="replace") if path.exists() else ""

    def popen(argv, out):  # taskset execs the program: its pid is the program's
        with open(out, "a") as so, open(log, "a") as err:
            return subprocess.Popen([*pin, *map(at, argv)], cwd=run_dir, env=env, stdin=subprocess.DEVNULL, stdout=so,
                                    stderr=err, start_new_session=True)

    def alive():
        return simulator.proc.poll() is None and (gdb is None or gdb.poll() is None)
    try:
        if reuse:
            try:
                simulator.again(at(job["again"]["command"]))
            except OSError as e:
                error = f"the simulator's monitor: {e}"
        else:
            simulator.proc, simulator.port = popen(job["argv"], stdout), job["again"] and job["again"]["port"]
        if job["gdb"] and not error:
            deadline = time.monotonic() + START_TIMEOUT
            while not (ready := job["ready"] in output(stdout)):
                if not alive() or time.monotonic() > deadline:
                    error = f"no {job['ready']!r} within {START_TIMEOUT} s"
                    break
                time.sleep(0.05)
            if ready:
                gdb = popen(job["gdb"], log)
        deadline = time.monotonic() + RUN_TIMEOUT
        while not error and stops[-1:] not in ("0", "f"):
            byte = read_byte(fds["stop"], deadline - time.monotonic(), alive)
            now = time.perf_counter()
            if byte is None:
                error = "the run took too long" if alive() else "a process ended"
                break
            stops += byte.decode(errors="replace")
            if stops[-1] == "2":
                times["2"], memory = now, peak_memory(simulator.proc.pid)
            elif stops[-1] == "1":
                times["1"] = time.perf_counter()
            os.write(fds["go"], b"g")
        if not error:
            with contextlib.suppress(subprocess.TimeoutExpired):
                (gdb or simulator.proc).wait(timeout=ACK_TIMEOUT)
                ended = True
    finally:
        if gdb:
            kill(gdb)
        if not (job["again"] and ended and stops == "120"):
            simulator.end()
        for fd in fds.values():
            os.close(fd)

    def left(name):
        return (run_dir / name).read_bytes() if (run_dir / name).exists() else None
    out, r0 = left("out.bin"), left("r0.bin")
    return {"stops": stops, "window_s": times["2"] - times["1"] if len(times) == 2 else None,
            **({} if job["again"] else {"memory": memory}),
            "bench_out": None if out is None else out.decode(errors="replace"), "r0": None if r0 is None else r0.hex(),
            "stdout": output(stdout)[-TAIL:], "log": output(log)[-TAIL:],
            "error": error}


def finished(times):
    """Whether a benchmark whose runs took TIMES runs no more: the last two are close, or the limit is reached."""
    return settled(times) or len(times) >= RUNS["most"]


def settled(times):
    return len(times) >= RUNS["least"] and max(times[-2:]) <= RUNS["within"] * min(times[-2:])


def failed(run):
    """Whether RUN (measure) can't pass the command's verdict, which also reads its output (reference.judged)."""
    return run["stops"] != "120" or run["r0"] != PASSED or not run["window_s"] or not run.get("memory", True)


def main(cpu):
    bundle = pathlib.Path(__file__).resolve().parent
    print(json.dumps({"machine": host(cpu)}), flush=True)
    check_libraries(bundle)
    with tempfile.TemporaryDirectory() as work:  # outside the bundle, whose new files cloudlift brings back
        simulator = Simulator()
        try:
            for job in json.loads((bundle / "jobs.json").read_text()):
                times = []
                while not finished(times):
                    run = measure(job, bundle, pathlib.Path(work) / "run", simulator)
                    print(json.dumps({"benchmark": job["benchmark"], "simulator": job["simulator"], **run}), flush=True)
                    if failed(run):
                        break
                    times.append(run["window_s"])
        finally:
            simulator.end()


if __name__ == "__main__":
    main(sys.argv[1])
