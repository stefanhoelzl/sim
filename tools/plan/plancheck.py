#!/usr/bin/env python3
"""`./x plan-check PLAN...`: the mechanical checks of a plan (specs/process/README.md "The plan's form"), run by
its author before each plan review, so that reviewers spend their reading on what no tool can see.

    python3 -I tools/plan/plancheck.py PLAN...

PLAN is the plan file and any files it is split into; together they are one plan. What it finds:
- a part (a heading whose text starts `Part `) without a `Files:` field, or without a `Tests:` field that names a test
  or says `none` with a reason;
- a symbol of a part's `Removes:` field that a tracked file names as a word, where that file is in the `Files:` of
  neither this part nor an earlier one: the part that removes the symbol must change each of its users;
- a deviation ID (`DV<phase>-<slug>`) named in the plan or in a tracked file, without an entry in the plan's section
  `Deviations` (a heading that starts with that word), or with more than one entry. An entry is a top-level bullet
  that starts with its ID, bold and as code.

A field is a line `Name:` with its values in backticks on that line and on the bullets right below it. A `Files:`
value is a path, a directory ending in `/`, or a glob. Tracked files come from `git ls-files`. Some keep old names or
example IDs on purpose and are not searched: `FAILED_APPROACHES.md`, the frozen fixture copies under any `testdata/`
directory, the process text in `specs/process/`, and this tool with its tests in `tools/plan/`. Exit 0 with a summary line, 1 with one line per finding, or 1 with one
line on stderr when a plan file can't be read. Standard library only.
"""
import dataclasses, fnmatch, pathlib, re, subprocess, sys

PROG = "plan-check"
ROOT = pathlib.Path(__file__).resolve().parents[2]
HEADING = re.compile(r"^(#{1,6})\s+(.*?)\s*$")
PART = re.compile(r"^Part\b")
DEVIATIONS = re.compile(r"^Deviations\b")
FIELD = re.compile(r"^(Files|Removes|Tests):(.*)$")
BULLET = re.compile(r"^\s*[-*]\s+(.*)$")
CODE = re.compile(r"`([^`]+)`")
DEVIATION = re.compile(r"(?<![\w-])(DV\d+[a-z]?-[a-z0-9]+(?:-[a-z0-9]+)*)(?![\w-])")
ENTRY = re.compile(r"^[-*]\s+\*\*`(DV\d+[a-z]?-[a-z0-9]+(?:-[a-z0-9]+)*)`\*\*")
NO_TESTS = re.compile(r"^none\b.*\S", re.I)
NOT_SEARCHED = re.compile(r"^(FAILED_APPROACHES\.md$|specs/process/|tools/plan/)|(^|/)testdata/")


def searched(tree):
    """The tracked files the checks search: those that don't keep old names or example IDs on purpose."""
    return {p: text for p, text in tree.items() if not NOT_SEARCHED.search(p)}


@dataclasses.dataclass
class Part:
    title: str
    where: str  # `<plan file>:<line>` of its heading
    fields: dict  # field name -> list of values (backtick tokens), or the text of a `Tests: none ...` line


def sections(lines):
    """(level, title, line number, body lines) per heading; a body runs to the next heading of the same or a higher
    level, so it holds its subsections."""
    heads = [(n, len(m.group(1)), m.group(2)) for n, line in enumerate(lines, 1) if (m := HEADING.match(line))]
    out = []
    for i, (number, level, title) in enumerate(heads):
        end = next((n for n, lv, _ in heads[i + 1:] if lv <= level), len(lines) + 1)
        out.append((level, title, number, lines[number:end - 1]))
    return out


def fields(body):
    """Field name -> values: the backtick tokens on the field's line and on the bullets right below it. A field line
    keeps its text under the key `<name>-text`. Any line that is no bullet, a blank one too, ends a field."""
    out, name = {}, None
    for line in body:
        m = FIELD.match(line)
        if m:
            name = m.group(1)
            out[name] = CODE.findall(m.group(2))
            out[name + "-text"] = m.group(2).strip()
            continue
        b = BULLET.match(line)
        if name and b:
            out[name] += CODE.findall(b.group(1))[:1]  # a bullet's first token is its value; the rest is its text
        else:
            name = None
    return out


def parse(plans):
    """(parts in plan order, deviation entries as (ID, where)) of the plan files, given as (name, text) pairs."""
    parts, entries = [], []
    for name, text in plans:
        for level, title, number, body in sections(text.splitlines()):
            if PART.match(title):
                parts.append(Part(title, f"{name}:{number}", fields(body)))
            elif DEVIATIONS.match(title):
                for offset, line in enumerate(body, number + 1):
                    m = ENTRY.match(line)
                    if m:
                        entries.append((m.group(1), f"{name}:{offset}"))
    return parts, entries


def part_findings(part):
    out = []
    if not part.fields.get("Files"):
        out.append(f"{part.where}: {part.title}: no `Files:` field with a file")
    if not part.fields.get("Tests") and not NO_TESTS.match(part.fields.get("Tests-text", "")):
        out.append(f"{part.where}: {part.title}: no `Tests:` field with a test, or `none` with its reason")
    return out


def covered(path, patterns):
    return any(path.startswith(p) if p.endswith("/") else fnmatch.fnmatchcase(path, p) for p in patterns)


def word(symbol):
    return re.compile(rf"(?<!\w){re.escape(symbol.removesuffix('()'))}(?!\w)")


def removal_findings(parts, tree):
    """A tracked file that names a removed symbol and is in no `Files:` of the removing part or an earlier one."""
    out, files = [], []
    for part in parts:
        files += part.fields.get("Files", [])
        for symbol in part.fields.get("Removes", []):
            pattern = word(symbol)
            users = [p for p, text in tree.items() if pattern.search(text)]
            out += [f"{part.where}: {part.title}: `{p}` names `{symbol}`, which the part removes, and is in no "
                    f"`Files:` up to it" for p in users if not covered(p, files)]
    return out


def deviation_findings(plans, entries, tree):
    """An ID named in the plan or the tree without exactly one entry."""
    counts, out = {}, []
    for ident, where in entries:
        counts.setdefault(ident, []).append(where)
    for ident, wheres in sorted(counts.items()):
        if len(wheres) > 1:
            out.append(f"{wheres[1]}: deviation `{ident}` has a second entry (first at {wheres[0]})")
    named = {}
    for name, text in [*plans, *sorted(tree.items())]:
        for number, line in enumerate(text.splitlines(), 1):
            for ident in DEVIATION.findall(line):
                named.setdefault(ident, f"{name}:{number}")
    out += [f"{where}: deviation `{ident}` has no entry in the plan's section `Deviations`"
            for ident, where in sorted(named.items()) if ident not in counts]
    return out


def check(plans, tree):
    """Findings of the plan files (name, text pairs) against the tracked files (path -> text)."""
    parts, entries = parse(plans)
    out = [f for p in parts for f in part_findings(p)]
    tree = searched(tree)
    return out + removal_findings(parts, tree) + deviation_findings(plans, entries, tree), parts, entries


def tracked(root):
    """Tracked text files, path -> text; a file with a NUL byte or not UTF-8 is binary and left out."""
    listing = subprocess.run(["git", "ls-files", "-z"], cwd=root, capture_output=True, check=True, timeout=60).stdout
    out = {}
    for raw in listing.split(b"\0"):
        path = raw.decode()
        if not path:
            continue
        try:
            data = (root / path).read_bytes()
            if b"\0" not in data:
                out[path] = data.decode()
        except (OSError, UnicodeDecodeError):  # a deleted, unreadable, or binary file names nothing
            pass
    return out


def main(argv, root=ROOT):
    if not argv or argv[0] in ("-h", "--help"):
        print(f"{PROG}: usage: ./x plan-check PLAN...", file=sys.stderr)
        return 1
    try:
        plans = [(p, pathlib.Path(p).read_text()) for p in argv]
    except (OSError, UnicodeDecodeError) as e:
        print(f"{PROG}: {e}", file=sys.stderr)
        return 1
    try:
        tree = tracked(root)
    except (OSError, subprocess.SubprocessError) as e:
        print(f"{PROG}: git ls-files: {e}", file=sys.stderr)
        return 1
    findings, parts, entries = check(plans, tree)
    for f in findings:
        print(f)
    if findings:
        return 1
    print(f"{PROG}: ok, {len(parts)} parts, {len(entries)} deviations")
    return 0


if __name__ == "__main__":
    try:
        sys.exit(main(sys.argv[1:]))
    except BrokenPipeError:  # a closed output pipe ends the command quietly
        sys.stderr.close()
        sys.exit(0)
