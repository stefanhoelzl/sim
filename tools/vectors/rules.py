# /// script
# requires-python = ">=3.13"
# ///
"""rules.py DUMP: holds the statements of tests/vectors/programs/rules.txt against the manual, for a reader by hand, since
the manual isn't in the repository. DUMP is the text of part B of DDI0553 rB.z, under target/:

    pdftotext -f 55 -l 300 -layout ~/.cache/sim-dev/sources/ddi0553-bz/DDI0553B_z_armv8m_arm.pdf target/part-b.txt
    uv run --no-project tools/vectors/rules.py target/part-b.txt

It prints the count of the rules (R) and of the information statements (I) of each section that the table names, then each
statement of the manual without a line, and each line without a statement; those end it with exit code 1."""
import collections, pathlib, re, sys

TABLE = pathlib.Path(__file__).resolve().parents[2] / "tests/vectors/programs/rules.txt"
# A section's heading, not its line of the table of contents, which ends in a page number after dots; and a statement:
# its label at the line's start, then its text.
HEADING = re.compile(r"(B\d+\.\d+)\s+\S.*(?<!\.)$")
LABEL = re.compile(r"([RI][A-Z]{4})\s{2,}\S")


def fail(why):
    sys.exit(f"rules.py: {why}")


def read(path):
    try:
        return pathlib.Path(path).read_text(encoding="utf-8")
    except (OSError, UnicodeDecodeError) as e:
        fail(f"{path}: {e}")


def statements(dump):
    """The label of each statement of the manual's text `dump`, with its section."""
    section = None
    for line in dump.splitlines():
        if m := HEADING.match(line.rstrip()):
            section = m[1]
        elif section and (m := LABEL.match(line)):
            yield section, m[1]


def main(args):
    if len(args) != 1:
        fail("one argument, the manual's text (its docstring)")
    lines = [line for line in read(TABLE).splitlines() if not line.startswith("#")]
    table = collections.Counter(tuple(line.split("|")[:2]) for line in lines)
    sections = list(dict.fromkeys(section for section, _ in table))
    manual = collections.Counter(s for s in statements(read(args[0])) if s[0] in sections)
    for section in sections:
        kinds = [sum(s == section and label[0] == kind for s, label in manual) for kind in "RI"]
        print(f"{section:6} R {kinds[0]:3}  I {kinds[1]:3}")
    print(f"{'all':6} R {sum(l[0] == 'R' for _, l in manual):3}  I {sum(l[0] == 'I' for _, l in manual):3}")
    wrong = [f"no line: {s} {label}" for s, label in manual if (s, label) not in table]
    wrong += [f"no statement: {s} {label}" for s, label in table if (s, label) not in manual]
    wrong += [f"{n} lines: {s} {label}" for (s, label), n in table.items() if n != 1]
    if wrong:
        print("\n".join(wrong))
        fail(f"{len(wrong)} differences")


if __name__ == "__main__":
    main(sys.argv[1:])
