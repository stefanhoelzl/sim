"""The rename of the architecture's crate and identifiers: rules 1 and 3 of architecture-crate.md.

  uv run --no-project python -I specs/planned/interrupts/rename-arch.py

From the root of a tree without uncommitted changes, in this order; a second run changes nothing:

1. The script moves crates/sim-isa-armv8m to crates/sim-arch-armv8m by `git mv`; where the new directory exists, as
   after a rebase, it moves each file left in the old one, and fails where one is in both.
2. The script applies PATTERNS to the tracked text files, each to its paths, and leaves the matches of KEPT alone.
3. `./x cargo fmt`: the new names sort otherwise, and one import wraps.
4. `./x cargo metadata --offline --format-version 1 > /dev/null`: it orders Cargo.lock.
5. `TRYBUILD=overwrite ./x cargo test -p sim-engine --test compile`: it writes the one expected output whose
   underline is as wide as its source line, crates/sim-engine/tests/compile/fail/core_literal.stderr.
   The step rewrites every expected output of that test that differs, so read `git diff -- '*.stderr'` after it.
"""
import pathlib
import re
import subprocess
import sys

OLD, NEW = "crates/sim-isa-armv8m/", "crates/sim-arch-armv8m/"

# (the paths, the paths left out, the pattern, its replacement): paths are prefixes of a tracked file's path.
PATTERNS = [
    # Rule 1, the crate's name. The designs of built milestones keep it, as text of their time.
    ([""], ["legacy/", "specs/planned/"], rb"\bsim-isa-armv8m\b", b"sim-arch-armv8m"),
    ([""], ["legacy/", "specs/planned/"], rb"\bsim_isa_armv8m\b", b"sim_arch_armv8m"),
    # Rule 3, the identifiers of `Translate`'s implementor and its value. `sim-macros`, `sim::desc`, and the vector
    # files' format name the instruction set.
    (["crates/"], ["crates/sim-macros/", "crates/sim/src/desc/", "crates/sim-vectors-format/"],
     rb"\b(set_)?isa(_mut|_with|_resolving|_of_ones|_config)?\b", rb"\1arch\2"),
    # The static of the standing predicate, and its one citation.
    (["crates/sim-vectors/src/cases.rs"], [], rb"(?<=&)ISA\b|(?<=\bstatic )ISA\b", b"ARCH"),
    (["specs/architecture/isa-vectors.md"], [], rb"(?<=`)ISA(?=`)", b"ARCH"),
]

# What the third pattern meets and leaves: the attribute in both spellings, the legacy crate's name, the file
# isa-vectors.md, and the test directory tests/isa.
KEPT = re.compile(rb"\binstruction\(isa\b|\bsim-isa-thumb\b|\bisa-vectors\b|\btests/isa\b")


def git(*args):
    return subprocess.run(["git", *args], check=True, stdout=subprocess.PIPE).stdout.decode()


def tracked(prefix="."):
    return [path for path in git("ls-files", "-z", "--", prefix).split("\0") if path]


def move():
    if not pathlib.Path(NEW).exists():
        git("mv", OLD, NEW)
        return
    for path in tracked(OLD):
        target = pathlib.Path(NEW + path.removeprefix(OLD))
        if target.exists():
            sys.exit(f"rename-arch: {path} is in both directories")
        target.parent.mkdir(parents=True, exist_ok=True)
        git("mv", path, str(target))


def renamed(path, text):
    for paths, left_out, pattern, new in PATTERNS:
        if path.startswith(tuple(paths)) and not path.startswith(tuple(left_out)):
            kept = [match.span() for match in KEPT.finditer(text)]
            text = re.sub(pattern, lambda match: match.group() if any(
                start <= match.start() and match.end() <= end for start, end in kept) else match.expand(new), text)
    return text


def main():
    if not pathlib.Path("crates").is_dir():
        sys.exit("rename-arch: run it from the root of the tree")
    move()
    for path in tracked():
        file = pathlib.Path(path)
        if file.is_symlink() or not file.is_file():
            continue
        text = file.read_bytes()
        if b"\0" not in text and (new := renamed(path, text)) != text:
            file.write_bytes(new)
            print(path)


main()
