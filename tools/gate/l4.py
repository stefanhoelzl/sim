"""L4 firmware runner (testing.md "L4, firmware"; acceptance-boot S8, S10, S15): corpus images run on a board
binary (`u585-full`, or `armcm33` for the CMSIS CoreValidation images) with a simulated-time budget. Two kinds of verdict:
- console: the semihosting console the image prints is compared with the pass criteria of the image's corpus manifest
  entry (`pass_fail`, from the Zephyr twister `harness_config`; the ztest protocol; the CoreValidation XML report);
- pins: an image that prints nothing (the STM32CubeU5 HAL examples) is judged by what it drives on its LED pins, the
  level changes `u585-full --gpio=gpioh.pin` traces (the example's documented indication), and by the clock it reached;
  both also by the end state of the core (`SIM-CORE`: not locked up, not in a fault handler).

The verdict code of gate statement 3: the caller gives the cases (`run_cases`); the legacy boards' cases are under
legacy/tools/gate/l4_legacy.py."""
import json, pathlib, re, subprocess, time
from typing import NamedTuple, Optional


class Pins(NamedTuple):
    """The pin rule of a Cube example on the `--gpio=` trace of the pin array `port` (`gpioh.pin`), its masks keyed by
    pin number:
    - each pin of `outputs` shows a change;
    - each pin of `toggling` shows at least three changes, and each spacing of two of its changes from its second change
      on lies in [period_ms - 1, period_ms + 1) ms. `period_ms` is the spacing the example's source gives in SysTick
      ticks: a `HAL_Delay(d)` waits d + 1 ticks (HAL adds `uwTickFreq`), and the loop's own time and the phase of a
      tick move a change by less than 1 ms. The first change is no spacing: it may be a set-up edge before the loop,
      or the loop's first toggle after a delay that started at any phase of a tick;
    - with `alternate_ms`, the changes of the `toggling` pins, merged in time order from the second change of each,
      alternate pins, no two in the same instant, and each two consecutive ones lie [alternate_ms - 1,
      alternate_ms + 1) ms apart."""
    port: str
    outputs: int
    toggling: int = 0
    period_ms: int = 0
    alternate_ms: int = 0


FULL = "u585-full"


class Case(NamedTuple):
    """An image that runs on a board: the corpus suite, the manifest test name and the --for= budget
    (simulated time; the image idles after its output, the manifest's `timeout_s` bounds the wall-clock time of the
    run). `pins`: judged by the pin rule, not the
    console. `min_mhz`: the clock the run must have reached (`--stats` cpu_cycles over the budget: the PLL runs the
    core at the board's 160 MHz after a boot of a few ms)."""
    suite: str
    name: str
    budget: str
    pins: Optional[Pins] = None
    min_mhz: int = 0
    board: str = FULL  # the board binary (in the target directory) the image runs on


ZTEST_HARNESSES = ("ztest (twister default)", "ztest", "test")  # the manifest's names of the ztest console protocol
COREVALIDATION = "cmsis-corevalidation"  # the manifest's name of the CMSIS CoreValidation XML report protocol


def console_verdict(pass_fail, text):
    """None if the console `text` meets the manifest's `pass_fail` (harness console, `harness_config` of type
    one_line: every regex matches some line; multi_line: the regexes match lines in order; a ztest image: the line
    `PROJECT EXECUTION SUCCESSFUL` and no `PROJECT EXECUTION FAILED`), else the reason."""
    lines = text.splitlines()
    if pass_fail.get("harness") == COREVALIDATION:
        return corevalidation_verdict(text)
    if pass_fail.get("harness") in ZTEST_HARNESSES:
        if "PROJECT EXECUTION FAILED" in lines:
            return "ztest reports PROJECT EXECUTION FAILED"
        return None if "PROJECT EXECUTION SUCCESSFUL" in lines else "no PROJECT EXECUTION SUCCESSFUL line"
    if pass_fail.get("harness") != "console":
        return f"harness {pass_fail.get('harness')!r} is neither console nor ztest"
    config = pass_fail["harness_config"]
    if config["type"] == "one_line":
        for regex in config["regex"]:
            if not any(re.search(regex, line) for line in lines):
                return f"no console line matches /{regex}/"
        return None
    if config["type"] == "multi_line":
        at = 0
        for regex in config["regex"]:
            at = next((i for i in range(at, len(lines)) if re.search(regex, lines[i])), None)
            if at is None:
                return f"no console line matches /{regex}/ in order"
        return None
    return f"harness_config type {config['type']!r} is not supported"


GPIO_LINE = re.compile(r"^SIM-GPIO pin=(\S+)\[(\d+)\] level=(high|low) at=(\d+)\.(\d{6})ms$", re.M)


def gpio_trace(stderr, port):
    """The level changes of the pin array `port` in the `SIM-GPIO` lines of the stderr of a `--gpio=` run: pin number ->
    [(nanoseconds, level)] in time order (the lines come in time order); a malformed line is no change."""
    trace = {}
    for m in GPIO_LINE.finditer(stderr):
        if m[1] == port:
            trace.setdefault(int(m[2]), []).append((int(m[4]) * 1_000_000 + int(m[5]), m[3]))
    return trace


def ms_text(ns):
    """`ns` nanoseconds as milliseconds with six decimals, as the trace prints them."""
    return f"{ns // 1_000_000}.{ns % 1_000_000:06d}"


def mask_pins(mask):
    """The pin numbers of `mask`, in ascending order."""
    return [pin for pin in range(16) if mask >> pin & 1]


def spacing_verdict(what, before, after, ms):
    """None if the changes of `what` at `before` and `after` (nanoseconds) lie [ms - 1, ms + 1) milliseconds apart,
    else the reason."""
    if (ms - 1) * 1_000_000 <= after - before < (ms + 1) * 1_000_000:
        return None
    return (f"{what} change at {ms_text(before)} ms and {ms_text(after)} ms, {ms_text(after - before)} ms apart, "
            f"outside [{ms - 1}, {ms + 1}) ms")


def toggle_verdict(pins, trace):
    """None if each `toggling` pin of the trace shows at least three changes, `period_ms` apart from its second on
    (`Pins`), else the reason."""
    for pin in mask_pins(pins.toggling):
        name = f"{pins.port}[{pin}]"
        times = [at for at, _ in trace.get(pin, [])]
        if len(times) < 3:
            return f"{name} shows {len(times)} change(s), fewer than 3"
        for before, after in zip(times[1:], times[2:]):
            reason = spacing_verdict(name, before, after, pins.period_ms)
            if reason:
                return reason
    return None


def alternate_verdict(pins, trace):
    """None if the changes of the `toggling` pins, from the second of each, alternate pins `alternate_ms` apart
    (`Pins`), else the reason."""
    merged = sorted((at, pin) for pin in mask_pins(pins.toggling) for at, _ in trace[pin][1:])
    for (before, first), (after, second) in zip(merged, merged[1:]):
        if before == after:
            return f"{pins.port}[{first}] and {pins.port}[{second}] change in the same instant, at {ms_text(after)} ms"
        if first == second:
            return f"{pins.port}[{first}] changes twice in a row, at {ms_text(before)} ms and {ms_text(after)} ms"
        reason = spacing_verdict(f"{pins.port}[{first}] and {pins.port}[{second}]", before, after, pins.alternate_ms)
        if reason:
            return reason
    return None


def pins_verdict(pins, trace):
    """None if the `--gpio=` `trace` of the pin array `pins.port` (`gpio_trace`) meets the pin rule `pins`, else the
    reason."""
    for pin in mask_pins(pins.outputs):
        if not trace.get(pin):
            return f"{pins.port}[{pin}] shows no change"
    reason = toggle_verdict(pins, trace)
    if reason is None and pins.alternate_ms:
        reason = alternate_verdict(pins, trace)
    return reason


FAULT_HANDLERS = range(3, 8)  # IPSR of HardFault, MemManage, BusFault, UsageFault, SecureFault


def core_verdict(stderr):
    """None if the `SIM-CORE exception=<IPSR> lockup=<0|1>` line of a run says the core ended running, not locked up and
    outside a fault handler (a firmware that faults after its set-up must not pass on the clock or pins it reached
    before), else the reason; a `SIM-CORE unreadable: <why>` line gives its own reason."""
    unreadable = re.search(r"^SIM-CORE unreadable: (.*)$", stderr, re.M)
    if unreadable is not None:
        return f"the core was unreadable: {unreadable[1]}"
    m = re.search(r"^SIM-CORE exception=(\d+) lockup=([01])$", stderr, re.M)
    if m is None:
        return "no SIM-CORE line"
    if m[2] == "1":
        return "the core ended locked up"
    if int(m[1]) in FAULT_HANDLERS:
        return f"the core ended in a fault handler (exception {m[1]})"
    return None


def clock_verdict(min_mhz, cycles, budget_ms):
    """None if `cycles` (`--stats` cpu_cycles) in `budget_ms` of simulated time average at least `min_mhz`, else the reason."""
    mhz = cycles / (budget_ms * 1000)
    return None if mhz >= min_mhz else f"the core averaged {mhz:.1f} MHz, below the {min_mhz} MHz of the booted clock tree"


def milliseconds(budget):
    """The whole milliseconds of a budget in ms (`--for=` text)."""
    return int(budget.removesuffix("ms"))


def board_run(binary, elf, budget, timeout_s, extra=()):
    """(result, failure): the finished `subprocess.CompletedProcess` of `binary --for=budget --stats extra... elf`, and
    the reason it failed (the wall-clock timeout, or an exit status other than 0: the guest's, 2 for a halted,
    locked-up or failed run) or None."""
    try:
        r = subprocess.run([binary, f"--for={budget}", "--stats", *extra, elf], capture_output=True, text=True,
                           timeout=timeout_s)
    except subprocess.TimeoutExpired:
        return None, f"no end within {timeout_s} s of wall-clock time"
    if r.returncode:
        stderr = [line for line in r.stderr.splitlines() if line.strip() and not line.startswith("SIM-")]
        return r, f"exit status {r.returncode}: {stderr[-1] if stderr else 'no message'}"
    return r, None


def cycles_of(r):
    """The `--stats` cpu_cycles of a finished run, or None."""
    m = re.search(r"cpu_cycles=(\d+)", r.stderr)
    return int(m[1]) if m else None


def corevalidation_verdict(text):
    """None if `text` holds a complete CMSIS CoreValidation XML report (from `<report>` to `</report>`) whose summary
    says `<tres>PASSED</tres>` and `<fail>0</fail>` and that has no test case `<res>FAILED</res>`, else the reason."""
    if "<report>" not in text or "</report>" not in text:
        return "no complete CoreValidation XML report"
    if "<res>FAILED</res>" in text:
        return "a CoreValidation test case is FAILED"
    summary = re.search(r"<summary>.*?</summary>", text, re.S)
    if summary is None:
        return "no <summary> in the CoreValidation report"
    if "<fail>0</fail>" not in summary[0] or "<tres>PASSED</tres>" not in summary[0]:
        return "CoreValidation summary is not <fail>0</fail> <tres>PASSED</tres>"
    return None


def run_case(binary, corpus, name, budget):
    """(failure, cost) of the console image `name` of the corpus directory `corpus` on the board binary `binary`
    within the simulated-time `budget`. failure is None if it passes, else the reason: a missing entry, a failed run
    (`board_run`), or a console that misses the criteria. cost is the run's cost as text (`--stats` cpu_cycles and
    wall-clock seconds), None without a run."""
    tests = json.loads((pathlib.Path(corpus) / "manifest.json").read_text())["tests"]
    test = next((t for t in tests if t["name"] == name), None)
    if test is None:
        return f"{name}: not in the corpus manifest of {corpus}", None
    start = time.monotonic()
    r, failure = board_run(binary, pathlib.Path(corpus) / test["elf"], budget, test["pass_fail"]["timeout_s"])
    if r is None:
        return f"{name}: {failure}", None
    cycles = cycles_of(r)
    cost = f"{f'{cycles} cycles, ' if cycles else ''}{time.monotonic() - start:.2f} s wall"
    if failure:
        return f"{name}: {failure}", cost
    reason = console_verdict(test["pass_fail"], r.stdout)
    return (f"{name}: {reason}; console: {r.stdout[-200:]!r}" if reason else None), cost


PINS_TIMEOUT_S = 60  # wall-clock bound of one run of a Cube example (its manifest entry has no console criteria)


def run_pins_case(binary, corpus, case):
    """(failure, cost) of the Cube example `case` (a `Case` with `pins` or `min_mhz`): one run to its budget, with
    `--gpio=` of the rule's pin array for a pin rule, whose core ends running (`core_verdict`), whose trace meets the
    pin rule (`Pins`) and whose clock meets `min_mhz`. failure and cost as for `run_case`."""
    tests = json.loads((pathlib.Path(corpus) / "manifest.json").read_text())["tests"]
    test = next((t for t in tests if t["name"] == case.name), None)
    if test is None:
        return f"{case.name}: not in the corpus manifest of {corpus}", None
    start = time.monotonic()
    extra = [f"--gpio={case.pins.port}"] if case.pins else []
    r, failure = board_run(binary, pathlib.Path(corpus) / test["elf"], case.budget, PINS_TIMEOUT_S, extra)
    if failure:
        return f"{case.name}: {failure}", None
    cycles = cycles_of(r)
    cost = f"{f'{cycles} cycles, ' if cycles else ''}{time.monotonic() - start:.2f} s wall"
    reason = core_verdict(r.stderr)
    if reason is None and case.pins:
        reason = pins_verdict(case.pins, gpio_trace(r.stderr, case.pins.port))
    if reason is None and case.min_mhz:
        reason = (clock_verdict(case.min_mhz, cycles, milliseconds(case.budget)) if cycles
                  else "no cpu_cycles in the --stats line")
    return (f"{case.name}: {reason}" if reason else None), cost


def run_cases(boards, corpora, cases):
    """(failures, costs): the failure strings of the `cases` (`Case`s) on the board binaries in the directory `boards`
    (each case its own `board`) and one line `name: cost` per case that ran; `corpora` maps each suite to its corpus directory. A suite without a built
    corpus is a failure, not a skip."""
    failures, costs = [], []
    for case in cases:
        if case.suite not in corpora:
            failures.append(f"{case.name}: corpus of suite {case.suite} not built (run ./x corpus)")
            continue
        binary = pathlib.Path(boards) / case.board
        if case.pins or case.min_mhz:
            failure, cost = run_pins_case(binary, corpora[case.suite], case)
        else:
            failure, cost = run_case(binary, corpora[case.suite], case.name, case.budget)
        if failure:
            failures.append(failure)
        if cost:
            costs.append(f"{case.name}: {cost}")
    return failures, costs
