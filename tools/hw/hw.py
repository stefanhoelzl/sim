# /// script
# requires-python = ">=3.13"
# dependencies = ["pyusb==1.3.1"]
# ///
"""The hardware tool of the driver-module firmware (hardware/fw/README.md); runs under `./x hw`,
by uv with pyusb pinned in hw.py.lock (`uv lock --script tools/hw/hw.py` after a change of its version).

  hw.py flash   build the tree's firmware `fw` with its build ID, then load it into the module with picotool; a
                module running this firmware is restarted into its boot ROM first and followed there by its USB
                serial number
  hw.py test    flash, check the module's USB descriptors against fw-core's example `identity`, build the target
                test image `fw-target-test`, then run `fw-host-cli test`, its bridge steps and its SWD steps on the
                target, and compare the build ID and protocol version that the module reports in its answer to
                SessionStart with the identity's (hardware/fw/hardware-test.md "The hardware test")

Every child runs with a timeout in its own process group. After the end of its output, hw.py waits for its exit code
up to EOF_WAIT seconds; a child that hangs, and every child when hw.py exits, loses its whole group. A failure is one
line on stderr, the first divergence; the full output of each step is in target/fw/hw-test/.
"""
import json, os, pathlib, re, selectors, signal, subprocess, sys, tempfile, time

import usb.core
import usb.util

ROOT = pathlib.Path(__file__).resolve().parents[2]
FW_DIR = "hardware/fw/"
LOG_DIR = "target/fw/hw-test"
FW_TARGET = "thumbv8m.main-none-eabihf"
USB_DEVICES = pathlib.Path("/sys/bus/usb/devices")
BOOTSEL = ("2e8a", "000f")  # the RP2350B boot ROM
FIRMWARE = ("1209", "0001")  # this firmware (hardware/fw/README.md "USB device")
BUILD_TIMEOUT = 1800  # seconds, of the firmware build
REBOOT_TIMEOUT = 60  # seconds, of picotool reboot (the restart of the running firmware into the boot ROM)
LOAD_TIMEOUT = 120  # seconds, of picotool load
BOOTSEL_WAIT = 30  # seconds the boot ROM has to appear on USB after the restart
POLL = 0.1  # seconds between two scans of sysfs while waiting for the boot ROM
GIT_TIMEOUT = 60  # seconds, of each git command of the build ID
EOF_WAIT = 10  # seconds a child has to exit after closing its output
FIRMWARE_WAIT = 30  # seconds the firmware has to appear on USB after the load
RUN_TIMEOUT = 60  # seconds, of the identity example and of arm-none-eabi-nm
CLI_TIMEOUT = 60  # seconds, of fw-host-cli test: its longest step, the 64 KiB flash load at 9 MHz, took 4137 ms in the
# recorded run (testdata/fw-host-cli-test.txt)
TARGET_IMAGE = "fw-target-test"
TRANSFERS = ("control", "isochronous", "bulk", "interrupt")  # by bmAttributes bits 1..0 of an endpoint
# The keys of the identity example's JSON that no descriptor holds: the length of the serial number, which
# check_identity checks apart, and the protocol version and the build ID, which check_session compares with what the
# module reports in its answer to SessionStart.
NOT_DESCRIPTORS = ("serial_number_digits", "protocol", "build_id")
SESSION = re.compile(r"^session: build ID (\S+), protocol (\d+),", re.MULTILINE)  # the first line of fw-host-cli test


class Failure(Exception):
    """A step failed; the message is the one line for stderr."""


def git(root, *args, env=None, stdin=b""):
    """stdout of one git plumbing command, in its own process group and with a timeout."""
    try:
        r = subprocess.run(["git", *args], cwd=root, env=env, input=stdin, capture_output=True, timeout=GIT_TIMEOUT,
                           start_new_session=True)
    except subprocess.TimeoutExpired:
        raise Failure(f"git {args[0]} timed out after {GIT_TIMEOUT} s") from None
    if r.returncode:
        raise Failure(f"git {args[0]} failed: {last_line(r.stderr)}")
    return r.stdout


def build_id(root):
    """The git tree hash of hardware/fw/ as it is in the working tree: the tracked files plus the untracked files that
    are not ignored, computed on a temporary index (hardware/fw/hardware-test.md "The hardware test")."""
    with tempfile.TemporaryDirectory(prefix="hw-index-") as tmp:
        env = {**os.environ, "GIT_INDEX_FILE": str(pathlib.Path(tmp) / "index")}
        git(root, "read-tree", "HEAD", env=env)
        files = git(root, "ls-files", "-z", "--cached", "--others", "--exclude-standard", "--", FW_DIR, env=env)
        git(root, "update-index", "-z", "--add", "--remove", "--stdin", env=env, stdin=files)
        return git(root, "write-tree", f"--prefix={FW_DIR}", env=env).decode().strip()


def last_line(output):
    lines = output.decode(errors="replace").strip().splitlines()
    return lines[-1] if lines else "no output"


def kill_group(pgid):
    try:
        os.killpg(pgid, signal.SIGKILL)
    except ProcessLookupError:  # the group has ended
        pass


def read_until_eof(stream, log, deadline):
    """The whole output of stream, copied to log; None when the deadline passes first."""
    chunks = []
    with selectors.DefaultSelector() as sel:
        sel.register(stream, selectors.EVENT_READ)
        while True:
            left = deadline - time.monotonic()
            if left <= 0 or not sel.select(left):
                return None
            chunk = os.read(stream.fileno(), 1 << 16)
            if not chunk:
                return b"".join(chunks)
            log.write(chunk)
            chunks.append(chunk)


def spawn(argv, cwd, env):
    """The started child of run_child in its own process group, and the pipe of its output."""
    proc = subprocess.Popen(argv, cwd=cwd, env=env, stdin=subprocess.DEVNULL, stdout=subprocess.PIPE,
                            stderr=subprocess.STDOUT, start_new_session=True)
    return proc, proc.stdout


def run_child(argv, log, timeout, cwd=None, env=None):
    """(exit code, output) of argv, its stdout and stderr together, copied to the file log. Its process group is killed
    when it ends, when it hangs, and when hw.py leaves on a signal or an error."""
    name = pathlib.Path(argv[0]).name
    with open(log, "wb") as out:
        try:
            proc, stream = spawn(argv, cwd, env)
        except OSError as e:
            raise Failure(f"{name} did not start: {e.strerror}") from None
        try:
            output = read_until_eof(stream, out, time.monotonic() + timeout)
            if output is None:
                raise Failure(f"{name} timed out after {timeout} s (log: {log})")
            try:
                return proc.wait(timeout=EOF_WAIT), output
            except subprocess.TimeoutExpired:
                raise Failure(f"{name} closed its output but did not exit within {EOF_WAIT} s (log: {log})") from None
        finally:
            kill_group(proc.pid)
            stream.close()
            proc.wait()


def run_checked(argv, log, timeout, cwd=None, env=None):
    """The output of argv (run_child); a nonzero exit is a failure with its last line."""
    code, output = run_child(argv, log, timeout, cwd=cwd, env=env)
    if code:
        name = " ".join([pathlib.Path(argv[0]).name, *(a for a in argv[1:2] if not a.startswith("-"))])
        raise Failure(f"{name} exited {code}: {last_line(output)} (log: {log})")
    return output


def executable(output, name):
    """The path of the executable `name` in cargo's JSON messages, or None."""
    for line in output.decode(errors="replace").splitlines():
        try:
            msg = json.loads(line)
        except ValueError:
            continue
        if isinstance(msg, dict) and msg.get("reason") == "compiler-artifact" and msg.get("executable") \
                and msg.get("target", {}).get("name") == name:
            return pathlib.Path(msg["executable"])
    return None


def build(root, logs, ident, name, *what):
    """Build `what` (cargo build arguments that select the executable `name`) with FW_BUILD_ID=ident into
    $CARGO_TARGET_DIR/fw, the gate's directory of the firmware workspace; the path of the executable."""
    log = logs / f"build-{name}.log"
    target = pathlib.Path(os.environ.get("CARGO_TARGET_DIR", root / "target")) / "fw"
    env = {**os.environ, "FW_BUILD_ID": ident, "CARGO_TARGET_DIR": str(target)}
    output = run_checked(["cargo", "build", *what, "--message-format=json-render-diagnostics"], log, BUILD_TIMEOUT,
                         cwd=root / FW_DIR, env=env)
    if (path := executable(output, name)) is None:
        raise Failure(f"cargo build named no `{name}` executable (log: {log})")
    return path


def build_firmware(root, logs, ident, package):
    """Build the firmware binary `package`, release, for the triple of the module and the target."""
    return build(root, logs, ident, package, "--release", "-p", package, "--target", FW_TARGET)


def usb_devices(devices):
    """(vendor, product, serial number or None) of each USB device in the sysfs directory `devices`, in name order."""
    found = []
    for dev in sorted(devices.iterdir()):
        try:
            ids = ((dev / "idVendor").read_text().strip(), (dev / "idProduct").read_text().strip())
        except OSError:  # an interface or a hub port, not a device
            continue
        try:
            serial = (dev / "serial").read_text().strip() or None
        except OSError:  # a device without a serial number string
            serial = None
        found.append((*ids, serial))
    return found


def serials(found, ids):
    """The serial numbers (None for a device without one) of the devices in `found` with the IDs `ids`."""
    return [serial for vid, pid, serial in found if (vid, pid) == ids]


def picotool(argv, log, timeout):
    """Run one picotool step; a nonzero exit is a failure with its last line."""
    run_checked(["picotool", *argv], log, timeout)


def load_argv(elf, serial):
    """picotool's load command line for a module in its boot ROM, selected by its serial number where it has one."""
    argv = ["load", "-x", "-t", "elf", str(elf)]
    return [*argv, "--ser", serial] if serial else argv


def reboot_argv():
    """picotool's command line that restarts a module running this firmware into its boot ROM through the reset
    interface. picotool forces a device outside its own vendor IDs only when --vid and --pid select it, and it takes
    them only after -u."""
    return ["reboot", "-u", "--vid", f"0x{FIRMWARE[0]}", "--pid", f"0x{FIRMWARE[1]}", "-f"]


NAMES = {BOOTSEL: "the boot ROM", FIRMWARE: "this firmware"}


def wait_for(devices, ids, serial, timeout, event):
    """Scan sysfs until the device `ids` with the serial number `serial` is on USB, up to `timeout` seconds after
    `event`."""
    deadline = time.monotonic() + timeout
    while serial not in serials(usb_devices(devices), ids):
        if time.monotonic() >= deadline:
            raise Failure(f"{NAMES[ids]} ({':'.join(ids)}) with serial number {serial} did not appear within "
                          f"{timeout} s after {event}")
        time.sleep(POLL)


def load(elf, devices, logs):
    """Load elf into the module; its USB serial number. Directly when it is in its boot ROM. When it runs this
    firmware, restart it into the boot ROM first, wait for the boot ROM with the firmware's serial number, and load
    into that device; picotool load with -f would wait for the firmware's VID:PID after the restart, which the boot ROM
    does not have."""
    found = usb_devices(devices)
    if boot := serials(found, BOOTSEL):
        picotool(load_argv(elf, boot[0]), logs / "picotool-load.log", LOAD_TIMEOUT)
        return boot[0]
    if not (running := serials(found, FIRMWARE)):
        raise Failure(f"no module: neither the boot ROM ({':'.join(BOOTSEL)}) nor this firmware "
                      f"({':'.join(FIRMWARE)}) is on USB")
    if (serial := running[0]) is None:
        raise Failure(f"this firmware ({':'.join(FIRMWARE)}) has no USB serial number, so its restart into the boot "
                      "ROM cannot be followed")
    picotool(reboot_argv(), logs / "picotool-reboot.log", REBOOT_TIMEOUT)
    wait_for(devices, BOOTSEL, serial, BOOTSEL_WAIT, "the restart")
    picotool(load_argv(elf, serial), logs / "picotool-load.log", LOAD_TIMEOUT)
    return serial


def log_dir(root):
    logs = root / LOG_DIR
    logs.mkdir(parents=True, exist_ok=True)
    return logs


def flash(root, devices):
    """Build the tree's firmware and load it into the module; its build ID and the module's USB serial number."""
    logs = log_dir(root)
    ident = build_id(root)
    print(f"building fw {ident} (log: {logs / 'build-fw.log'})", flush=True)
    elf = build_firmware(root, logs, ident, "fw")
    serial = load(elf, devices, logs)
    print(f"flashed fw {ident}", flush=True)
    return ident, serial


def identity(root, logs, ident):
    """The USB identity and build ID that fw-core's example `identity` prints for the build ID `ident`."""
    example = build(root, logs, ident, "identity", "-p", "fw-core", "--example", "identity")
    log = logs / "identity.log"
    try:
        return json.loads(run_checked([str(example)], log, RUN_TIMEOUT))
    except ValueError:
        raise Failure(f"the example identity printed no JSON (log: {log})") from None


def read_module(serial):
    """The USB seam of `test`: the descriptors of the module with the USB serial number `serial` in the shape of the
    identity example's JSON, with the serial number itself in place of its length."""
    try:
        dev = usb.core.find(idVendor=int(FIRMWARE[0], 16), idProduct=int(FIRMWARE[1], 16),
                            custom_match=lambda d: d.serial_number == serial)
        if dev is None:
            raise Failure(f"no module ({':'.join(FIRMWARE)}) with serial number {serial} on USB")
        try:
            return descriptors(dev)
        finally:
            usb.util.dispose_resources(dev)
    except (usb.core.USBError, usb.core.NoBackendError, ValueError) as e:
        raise Failure(f"reading the module's descriptors failed: {e}") from None


def descriptors(dev):
    """The descriptors of the open device `dev` (read_module)."""
    config = dev.get_active_configuration()
    return {"vid": dev.idVendor, "pid": dev.idProduct, "manufacturer": dev.manufacturer, "product": dev.product,
            "serial_number": dev.serial_number, "max_power_ma": config.bMaxPower * 2,  # in units of 2 mA (USB 2.0)
            "interfaces": [interface_json(dev, interface) for interface in config]}


def interface_json(dev, interface):
    return {"number": interface.bInterfaceNumber, "class": interface.bInterfaceClass,
            "subclass": interface.bInterfaceSubClass, "protocol": interface.bInterfaceProtocol,
            "string": usb.util.get_string(dev, interface.iInterface),
            "endpoints": [{"transfer": TRANSFERS[e.bmAttributes & 3],
                           "direction": "in" if e.bEndpointAddress & 0x80 else "out",
                           "max_packet_size": e.wMaxPacketSize} for e in interface]}


def first_difference(want, have, path=()):
    """(path, wanted, found) of the first value in which `have` differs from `want`, keys in `want`'s order first;
    None when they are equal."""
    if isinstance(want, dict) and isinstance(have, dict):
        keys = [*want, *(key for key in have if key not in want)]
        return next(filter(None, (first_difference(want.get(k), have.get(k), (*path, k)) for k in keys)), None)
    if isinstance(want, list) and isinstance(have, list) and len(want) == len(have):
        return next(filter(None, (first_difference(w, h, (*path, i)) for i, (w, h) in enumerate(zip(want, have)))),
                    None)
    return None if want == have else (path, want, have)


def check_difference(want, have, what):
    """Raise a Failure that names the first value in which `have` differs from `want` (first_difference), a value of
    `what`."""
    if difference := first_difference(want, have):
        path, wanted, got = difference
        name = "".join(f"[{p}]" if isinstance(p, int) else f".{p}" for p in path).lstrip(".")
        raise Failure(f"the {what}'s {name} is {got!r}, the identity of fw-core says {wanted!r}")


def check_identity(expected, found):
    """Compare the module's descriptors (read_module) with the descriptors of the identity example's JSON."""
    digits = expected.get("serial_number_digits")
    want = {key: value for key, value in expected.items() if key not in NOT_DESCRIPTORS}
    have = {key: value for key, value in found.items() if key != "serial_number"}
    check_difference(want, have, "module")
    if not re.fullmatch(f"[0-9A-F]{{{digits}}}", found["serial_number"] or ""):
        raise Failure(f"the module's serial number {found['serial_number']!r} is not {digits} uppercase hex digits")


def symbols(output):
    """The addresses of COUNTER (its mangled name contains it) and of the reset handler `Reset`, Thumb bit clear, in
    arm-none-eabi-nm's output."""
    found = {"COUNTER": [], "Reset": []}
    for fields in (line.split() for line in output.decode(errors="replace").splitlines()):
        if len(fields) == 3:
            name = "COUNTER" if "COUNTER" in fields[2] else fields[2]
            found.get(name, []).append(int(fields[0], 16))
    for name, addresses in found.items():
        if len(addresses) != 1:
            raise Failure(f"the target test image has {len(addresses)} symbols {name}, not 1")
    return found["COUNTER"][0], found["Reset"][0] & ~1


def cli_argv(cli, serial, elf, counter, reset):
    """The command line of `fw-host-cli test` on the module `serial` with the target test image `elf`."""
    return [str(cli), "test", "--serial", serial, "--target-image", str(elf), "--counter", f"0x{counter:08x}",
            "--reset", f"0x{reset:08x}"]


def cli_test(root, logs, ident, serial):
    """Build the target test image and fw-host-cli for the host, and run `fw-host-cli test` on the module with the USB
    serial number `serial`; its output."""
    elf = build_firmware(root, logs, ident, TARGET_IMAGE)
    counter, reset = symbols(run_checked(["arm-none-eabi-nm", str(elf)], logs / "nm.log", RUN_TIMEOUT))
    cli = build(root, logs, ident, "fw-host-cli", "-p", "fw-host-cli")
    return run_checked(cli_argv(cli, serial, elf, counter, reset), logs / "fw-host-cli.log", CLI_TIMEOUT).decode(
        errors="replace")


def check_session(expected, ident, output, log):
    """Compare the session line of `fw-host-cli test`'s output, which the module reported in its answer to
    SessionStart: its build ID with the tree's, `ident`, and its protocol version with the identity example's."""
    if (match := SESSION.search(output)) is None:
        raise Failure(f"fw-host-cli test printed no session line (log: {log})")
    if match[1] != ident:
        raise Failure(f"the module's build ID is {match[1]!r}, the tree's is {ident!r}")
    check_difference({"protocol": expected.get("protocol")}, {"protocol": int(match[2])}, "module")


def test(root, devices):
    """Flash the tree's firmware, check its descriptors, then run the bridge and SWD steps and check the build ID and
    protocol version the module reports."""
    ident, serial = flash(root, devices)
    if serial is None:
        raise Failure("the module's boot ROM has no USB serial number, so the test cannot find the module")
    wait_for(devices, FIRMWARE, serial, FIRMWARE_WAIT, "the load")
    logs = log_dir(root)
    expected = identity(root, logs, ident)
    check_identity(expected, read_module(serial))
    print(f"module {serial}: descriptors match fw-core", flush=True)
    output = cli_test(root, logs, ident, serial)
    print(output, end="", flush=True)
    check_session(expected, ident, output, logs / "fw-host-cli.log")
    print(f"hardware test of fw {ident} passed", flush=True)


COMMANDS = {"flash": flash, "test": test}


def main(args):
    def on_signal(signum, _frame):
        sys.exit(128 + signum)  # run_child's finally kills the running child's group

    for sig in (signal.SIGTERM, signal.SIGINT, signal.SIGHUP):
        signal.signal(sig, on_signal)
    if len(args) != 1 or args[0] not in COMMANDS:
        print("hw.py: usage: hw.py flash | test", file=sys.stderr)
        return 1
    try:
        COMMANDS[args[0]](ROOT, USB_DEVICES)
    except Failure as e:
        print(f"hw.py {args[0]}: {e}", file=sys.stderr)
        return 1
    except BrokenPipeError:  # a closed output pipe ends the command quietly
        os.dup2(os.open(os.devnull, os.O_WRONLY), sys.stdout.fileno())  # so that the flush at the exit succeeds
        return 1
    except OSError as e:  # of a file or directory of hw.py's own, such as a log
        print(f"hw.py {args[0]}: {os_error(e)}", file=sys.stderr)
        return 1
    return 0


def os_error(e):
    """The one line of an OSError: its file, where it names one, and its cause."""
    cause = e.strerror or str(e)
    return cause if e.filename is None else f"{e.filename}: {cause}"


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
