#!/usr/bin/env python3
"""Assembles the test firmware of a test directory for 0x0800_0000 and writes its Rust image beside it.

Run in the dev container:
    ./x env python3 crates/sim-machine/tests/firmware.py crates/sim-machine/tests/machine
    ./x env python3 crates/sim-machine/tests/firmware.py --check crates/sim-machine/tests/model

The directory holds `firmware.s`; the script writes `firmware.rs` there: the image bytes, and the address of each
label that a `@ labels:` line of `firmware.s` names, in that order. With `--check` it writes nothing and fails if
`firmware.rs` differs from what it would write.
"""
import pathlib
import subprocess
import sys
import tempfile

BIN = "/opt/arm-gnu-toolchain/bin/arm-none-eabi-"
NAME = "firmware.py"


class Failure(Exception):
    """A one-line error for the user."""


def exported(source):
    """The labels the `@ labels:` lines of `source` name, in order."""
    names = []
    for line in source.read_text().splitlines():
        if line.startswith("@ labels:"):
            names.extend(line.removeprefix("@ labels:").split())
    return names


def run(*args):
    """The output of a tool of the Arm toolchain; a `Failure` with the last line of its error output if it fails
    (the exception's text if that is blank)."""
    try:
        return subprocess.run(args, check=True, capture_output=True, text=True).stdout
    except (OSError, subprocess.CalledProcessError) as e:
        lines = (getattr(e, "stderr", None) or "").strip().splitlines()
        detail = lines[-1] if lines else str(e)
        raise Failure(f"{pathlib.Path(args[0]).name} failed: {detail}") from e


def assemble(source):
    """The image of `source` at 0x0800_0000 and the address of each of its symbols."""
    with tempfile.TemporaryDirectory() as tmp:
        tmp = pathlib.Path(tmp)
        run(BIN + "as", "-mcpu=cortex-m33", "-mthumb", str(source), "-o", str(tmp / "fw.o"))
        run(BIN + "ld", "-Ttext=0x08000000", "-e", "0x08000000", str(tmp / "fw.o"), "-o", str(tmp / "fw.elf"))
        run(BIN + "objcopy", "-O", "binary", str(tmp / "fw.elf"), str(tmp / "fw.bin"))
        image = (tmp / "fw.bin").read_bytes()
        symbols = run(BIN + "nm", str(tmp / "fw.elf"))
    addrs = {}
    for line in symbols.splitlines():
        parts = line.split()
        if len(parts) == 3:
            addrs[parts[2]] = int(parts[0], 16)
    return image, addrs


def render(image, labels, addrs):
    """The text of `firmware.rs`."""
    out = ["//! The test firmware: `firmware.s` assembled for `0x0800_0000` by `crates/sim-machine/tests/firmware.py`",
           "//! (generated, do not edit).", ""]
    for name in labels:
        if name not in addrs:
            raise Failure(f"firmware.s has no label {name}")
        a = addrs[name]
        out.append(f"/// The address of `{name}`.")
        out.append(f"pub(crate) const {name.upper()}: u32 = 0x{a >> 16:04x}_{a & 0xFFFF:04x};")
    if labels:
        out.append("")
    out.append("/// The image, loaded at `0x0800_0000`.")
    out.append("pub(crate) const IMAGE: &[u8] = &[")
    for i in range(0, len(image), 16):
        out.append("    " + ", ".join(f"0x{b:02x}" for b in image[i:i + 16]) + ",")
    out.append("];")
    return "\n".join(out) + "\n"


def generate(args):
    """Writes or checks the `firmware.rs` of the directory `args` names."""
    check = args[:1] == ["--check"]
    if check:
        args = args[1:]
    if len(args) != 1:
        raise Failure("usage: firmware.py [--check] <directory with firmware.s>")
    directory = pathlib.Path(args[0])
    source = directory / "firmware.s"
    if not source.is_file():
        raise Failure(f"{source} does not exist")
    image, addrs = assemble(source)
    text = render(image, exported(source), addrs)
    target = directory / "firmware.rs"
    if check:
        if not target.is_file() or target.read_text() != text:
            raise Failure(f"{target} differs from its generator's output: run firmware.py {directory}")
        return
    target.write_text(text)
    print(f"{target}: {len(image)} bytes")


def main():
    try:
        generate(sys.argv[1:])
    except Failure as e:
        print(f"{NAME}: {e}", file=sys.stderr)
        return 1
    except BrokenPipeError:
        return 0
    return 0


if __name__ == "__main__":
    sys.exit(main())
