"""Part of gate statement 7 (coding-guidelines.md "Invariants by structure"): product code has no
run-time checks and no `cfg(debug_assertions)`; a named exception carries its reason at its site and has an entry
in its design's section "Invariants not enforced by types", and every entry of a built design has a site.

Pure functions over source text: `scan(units, docs)` takes the product code (`product_units`: per file the
code with comments and literals blanked, the same with literals kept, and the raw text, test items blanked in all
three) and the design files, and returns the findings `<path>:<line>: <finding>` and the counts. The gate collects
the inputs (`check`). One clippy run covers the lints; this scanner is the one mechanism of the
macro ban, so no `clippy.toml` lists the banned macros in `disallowed-macros` (human 2026-11-02, one clippy run). A
named exception's reason has two forms with the same checks (human 2026-11-03): the expectation
`#[expect(clippy::expect_used|unwrap_used, reason = ..)]` for an `expect` or `unwrap`, else a comment
`// invariant-not-enforced: <id> ...` on the check's own statement; a compile-time check's reason is always a comment
`// compile-time: ...` on its statement (Guidelines-2).

What it finds:
- (0) an assertion macro (`assert!`, `assert_eq!`, `assert_ne!`, `debug_assert!`, `debug_assert_eq!`,
  `debug_assert_ne!`) or `panic!`/`unreachable!`, also spelled `std::`/`core::`/`::core::` (and through
  `prelude::<edition>::`), or called through the alias of a renaming `use`, in product code, macro templates
  (`quote!` bodies) and generated files included, whose statement carries no reason: a
  `// invariant-not-enforced: <id> ...` comment or an `#[expect(.., reason = "invariant-not-enforced: <id> ...")]`
  ahead of the statement, or in a const context (a `const`/`static` initializer, an inline `const { }` block, without
  the bodies of the `fn` items and closures in it) a `// compile-time: ...` comment;
- (0a) a `use` that renames a banned macro (`use core::assert as check;`, also in a `{..}` group or through a path),
  and a `use` or `extern crate` that renames the crate `std` or `core` (`use core as c;`, `use std::{self as s}`,
  `extern crate core as c;`);
- (1) `debug_assertions` in product code (`cfg`, `cfg!`, `cfg_attr`, inside `any`/`all`/`not`);
- (2) an `#[expect(clippy::expect_used|unwrap_used)]` without a reason, as an inner `#![expect]`, or not on the
  check's own statement (the statement after the attribute has no `.expect(`/`.unwrap(` call; an attribute on a
  `fn`, `impl`, `mod` or `trait` fails); the assertion macros are not in `disallowed-macros`, so an expectation
  of `clippy::disallowed_macros` fails too;
- (3) a reason (of such an expectation, or at a macro site) that does not start `invariant-not-enforced: <id> ` or
  `compile-time: `, `compile-time: ` outside a const context, or `compile-time: ` that is no comment;
- (4) an id without a design entry;
- (5) an entry of a built design (`specs/architecture/**`, `crates/*/README.md`, `hardware/fw/README.md`) without a site
  (a reason or a `// invariant-not-enforced: <id>` comment in product code); entries in `specs/planned/**` need none;
- (6) an entry (a top-level bullet of the section) that does not start with its id, bold and as code;
- (7) in a tree with `crates/sim-periph`: a model crate of MODEL_BAN_CRATES whose `clippy.toml` (missing, or not
  TOML) does not ban, in `disallowed-methods`, exactly the `fn` items of `pub trait ModelDef` in MODEL_TRAIT, in
  trait order, as `sim_periph::model::ModelDef::<fn>` (ports.md "Guarantees"; `model_ban_findings`).
Limits: a pragmatic scanner, no parser; the statement of a site is found by its delimiters (`;`, `{`, `}`, `,`,
an open bracket), so a reason sits on the lines just above the statement or the macro.
"""
import bisect, dataclasses, pathlib, posixpath, re, tomllib

MACROS = r"assert|assert_eq|assert_ne|debug_assert|debug_assert_eq|debug_assert_ne|panic|unreachable"
MACRO = re.compile(rf"(?<![\w:$])(?:::)?(?:(?:std|core)::(?:prelude::\w+::)?)?({MACROS})\s*!")
# A `use` of std or core (its tree, white space kept) and a banned macro in it renamed: `core::assert as check`, or
# in a `{..}` group `std::{fmt, panic as p}`, also through a path (`core::prelude::v1::assert as a`).
USE_STD = re.compile(r"\buse\s+((?:::)?\s*(?:std|core)\s*::[^;]*);")
RENAME = re.compile(rf"(?:\b(?:std|core)|[{{,])\s*(?:::\s*)?(?:\w+\s*::\s*)*({MACROS})\s+as\s+(\w+)")
# A rename of the crate itself: `use core as c;`, `use std::{fmt, self as s};`, `extern crate core as c;`.
CRATE_RENAME = re.compile(r"\b(?:use\s+(?:::)?\s*|extern\s+crate\s+)(std|core)"
                          r"\s*(?:::\s*\{[^{}]*?\bself\s+)?as\s+(\w+)")
DEBUG_ASSERTIONS = re.compile(r"\bdebug_assertions\b")
EXPECT_ATTR = re.compile(r"#\s*(!?)\s*\[\s*expect\s*\(")
CHECKED_LINTS = {"clippy::expect_used": re.compile(r"\.\s*expect\s*\("),
                 "clippy::unwrap_used": re.compile(r"\.\s*unwrap\s*\("),
                 "clippy::disallowed_macros": MACRO}
REASON_ARG = re.compile(r'\breason\s*=\s*"((?:\\.|[^"\\])*)"', re.S)
ID = r"[a-z][a-z0-9]*(?:-[a-z0-9]+)*"
NAMED = re.compile(rf"invariant-not-enforced: ({ID}) \S")
NAMED_COMMENT = re.compile(rf"invariant-not-enforced: ({ID})(?: \S|\s*$)")
COMPILE_TIME = re.compile(r"compile-time: \S")
# A reason comment: a plain `//` comment (not `///` or `//!`) whose text starts with a reason class.
# The start of a reason that names a class (well formed or not); other expectations' reasons are no site reasons.
CLASS_WORD = re.compile(r"(?:invariant-not-enforced|compile-time)\b")
REASON_COMMENT = re.compile(r"(?<!/)//(?![/!])[ \t]*((?:invariant-not-enforced|compile-time):[^\n]*)")
SITE_COMMENT = re.compile(rf"(?<!/)//(?![/!])[ \t]*invariant-not-enforced: ({ID})\b")
ITEM_START = re.compile(r"(?:pub(?:\s*\([^)]*\))?\s+)?(?:(?:const|async|unsafe|default|extern(?:\s+\"[^\"]*\")?)\s+)*"
                        r"(fn|impl|mod|trait)\b")
# A const or static item (its initializer is a const context); the token before it starts an item.
CONST_ITEM = re.compile(r"(?:^|(?<=[;{}\](])|(?<==>)|(?<=\)\*))\s*(?:#\w+\s+)?(?:pub(?:\s*\([^)]*\))?\s+)?"
                        r"(?:const|static(?:\s+mut)?)\s+(?:#?\w+)\s*:")
INLINE_CONST = re.compile(r"\bconst\s*\{")
# The start of a body that runs at run time inside a const context: a `fn` item (its name may be a template's
# `#name` or `$name`), or a closure's parameters where an expression starts.
BODY_START = re.compile(r"\b(fn)\s+[#$]?\w|(?:(?<=[=(,{;])|(?<=\bmove))\s*(?:\|[^|]*\||\|\|)")
HEADING = re.compile(r"^(#{1,6})\s+(?:\d+\.\s+)?(.*?)\s*$")
SECTION = "Invariants not enforced by types"
ENTRY_ID = re.compile(rf"^[-*]\s+\*\*`({ID})`\*\*")
BUILT_DOCS = ("specs/architecture/", "crates/", "hardware/fw/README.md")  # entries need a site; specs/planned/ ones none
OPEN, CLOSE = "([{", ")]}"
SPACE, ATTR_OPEN, ATTR_CLOSE = re.compile(r"\s*"), re.compile(r"#\s*\["), re.compile(r"\s*\]?")


@dataclasses.dataclass
class Result:
    findings: list  # "<path>:<line>: <finding>", sorted by path and line
    compile_time: int  # macro sites with a `compile-time:` reason
    named: int  # sites with an `invariant-not-enforced:` reason (macro, expectation or comment)
    entries: int  # design entries


def line_of(text, offset):
    return text.count("\n", 0, offset) + 1


def matching(code, open_at):
    """Offset after the bracket that closes the one at open_at (code: comments and literals blanked)."""
    depth = 0
    for i in range(open_at, len(code)):
        c = code[i]
        if c in OPEN:
            depth += 1
        elif c in CLOSE:
            depth -= 1
            if depth == 0:
                return i + 1
    return len(code)


def statement_start(code, pos):
    """Offset after the delimiter before pos: a `;`, `{`, `}` or `,` at the same level, or the open bracket the
    position is in; closed groups (an attribute's `[..]`, a call's `(..)`) and generic arguments (`::<A, B>`,
    `Map<K, V>`) are stepped over."""
    depth, i = 0, pos - 1
    while i >= 0:
        c = code[i]
        if c == ">" and (open_at := generic_start(code, i)) is not None:
            i = open_at - 1
            continue
        if c in ")]":
            depth += 1
        elif c in "([":
            if depth == 0:
                return i + 1
            depth -= 1
        elif depth == 0 and c in ";{},":
            return i + 1
        i -= 1
    return 0


def generic_start(code, i):
    """Offset of the `<` whose generic arguments the `>` at i closes (`generic_end` of it is i + 1), or None: the `>`
    of `->` or `=>`, a comparison or a shift, or a `;`, `{`, `}` or an unmatched opening bracket before its `<`."""
    if code[i - 1:i] in ("-", "="):
        return None
    angle, depth = 0, 0
    for j in range(i, -1, -1):
        c = code[j]
        if c == ">" and code[j - 1:j] not in ("-", "="):
            angle += 1
        elif c == "<":
            angle -= 1
            if angle == 0:
                return j if generic_end(code, j) == i + 1 else None
        elif c in ")]":
            depth += 1
        elif c in "([":
            depth -= 1
            if depth < 0:
                return None
        elif c in ";{}":
            return None
    return None


def opens_generics(code, i):
    """Whether the `<` at i can open generic arguments: it follows `::` or a name without space, and no `<` or `=`
    follows it. rustfmt spaces a comparison or a shift, so `a < b, c > d` and `x << 2` are no generics."""
    if code.startswith("::", i - 2):
        return True
    j = i
    while j > 0 and (code[j - 1].isalnum() or code[j - 1] == "_"):
        j -= 1
    return j < i and not code[j].isdigit() and code[i + 1:i + 2] not in ("<", "=")


def generic_end(code, i):
    """Offset after the `>` that closes the generic arguments whose `<` is at i, or None when it opens none: no
    generics can start there (`opens_generics`), or a `;`, `{`, `}` or an unmatched closing bracket comes before its
    `>`. The `>` of `->` and `=>` closes nothing."""
    if not opens_generics(code, i):
        return None
    angle, depth = 0, 0
    for j in range(i, len(code)):
        c = code[j]
        if c == "<":
            angle += 1
        elif c == ">" and code[j - 1] not in "-=":
            angle -= 1
            if angle == 0:
                return j + 1
        elif c in "([":
            depth += 1
        elif c in ")]":
            depth -= 1
            if depth < 0:
                return None
        elif c in ";{}":
            return None
    return None


def statement_end(code, pos):
    """Offset of the end of the statement or item starting at pos: a `;` or `,` at its level, the bracket that
    closes the enclosing group, or a `}` at its level that is not followed by `.`, `?` or `else`. Generic arguments
    (`::<A, B>`, `Map<K, V>`) are stepped over like a closed group."""
    depth, i, n = 0, pos, len(code)
    while i < n:
        c = code[i]
        if c == "<" and (close := generic_end(code, i)) is not None:
            i = close
            continue
        if c in OPEN:
            depth += 1
        elif c in CLOSE:
            if depth == 0:
                return i
            depth -= 1
            if depth == 0 and c == "}" and not re.match(r"\s*(?:[.?]|else\b)", code[i + 1:i + 40]):
                return i + 1
        elif depth == 0 and c in ";,":
            return i
        i += 1
    return n


def const_spans(code):
    """[(start, end)] of the const contexts in code: const and static initializers, inline `const { }` blocks; the
    bodies of the functions and closures they hold run at run time and are left out (run_time_bodies)."""
    spans = [(m.end(), statement_end(code, m.end())) for m in CONST_ITEM.finditer(code)]
    spans += [(m.end() - 1, matching(code, m.end() - 1)) for m in INLINE_CONST.finditer(code)]
    out = []
    for start, end in spans:
        for body_start, body_end in run_time_bodies(code, start, end):
            out.append((start, body_start))
            start = body_end
        out.append((start, end))
    return out


def run_time_bodies(code, start, end):
    """[(start, end)] of the outermost `fn` and closure bodies between start and end, in order."""
    bodies = []
    for m in BODY_START.finditer(code, start, end):
        if bodies and m.start() < bodies[-1][1]:
            continue  # inside a body already left out
        pos = m.end()
        if m.group(1):  # a fn: its body follows the parameters and the return type, a `;` ends a declaration
            pos = code.find("(", pos, end)
            if pos < 0:
                continue
            while pos < end and code[pos] not in "{;":
                pos = matching(code, pos) if code[pos] in "([" else pos + 1
            if pos >= end or code[pos] == ";":
                continue
            bodies.append((pos, matching(code, pos)))
            continue
        bodies.append((pos, statement_end(code, pos)))  # a closure: its body expression, a block too
    return bodies


def reason_class(reason, comment=False):
    """('named', id), ('compile-time', None), or (None, None) for a reason of another form; a COMMENT may end after
    the id (`// invariant-not-enforced: <id>`)."""
    if m := (NAMED_COMMENT if comment else NAMED).match(reason):
        return "named", m.group(1)
    if COMPILE_TIME.match(reason):
        return "compile-time", None
    return None, None


def reasons_before(code, raw, start, pos):
    """The reasons between a statement's start and pos (its attributes, the comments above it): [(offset, text, is a
    comment)] of the reason comments (each on a line of its own) and of the `reason = ".."` arguments that name a
    class, in order; the first is the site's reason."""
    out = [(m.start(), m.group(1).strip(), True) for m in REASON_COMMENT.finditer(raw, start, pos)
           if code[m.start()] == " " and raw[raw.rfind("\n", 0, m.start()) + 1:m.start()].strip() == ""]
    out += [(m.start(), m.group(1), False) for m in REASON_ARG.finditer(raw, start, pos)
            if CLASS_WORD.match(m.group(1))]
    return sorted(out)


class Scan:
    def __init__(self):
        self.findings, self.ids, self.counts, self.seen = [], {}, {"compile-time": 0, "named": 0}, set()

    def add(self, path, text, offset, what):
        self.findings.append((path, line_of(text, offset), what))

    def site(self, path, text, offset, reason, in_const, comment=False):
        """Count the reason REASON at OFFSET once (a statement's expectation and its macro share it); a finding for a
        reason of no class or `compile-time:` outside a const context."""
        if (path, offset) in self.seen:
            return
        self.seen.add((path, offset))
        kind, ident = reason_class(reason, comment)
        if kind is None:
            self.add(path, text, offset, f'reason does not start "invariant-not-enforced: <id> " or "compile-time: ": '
                                         f'"{reason[:60]}"')
            return
        if kind == "compile-time" and not in_const:
            self.add(path, text, offset, "compile-time reason outside a const context")
            return
        if kind == "compile-time" and not comment:
            self.add(path, text, offset, "compile-time reason outside a comment (`// compile-time: ...` above it)")
            return
        self.counts[kind] += 1
        line = line_of(text, offset)
        if ident:
            self.ids.setdefault(ident, (path, line))

    def renames(self, path, code):
        """{alias: macro} of the `use` renames of banned macros in code, each a finding."""
        aliases = {}
        for u in USE_STD.finditer(code):
            for r in RENAME.finditer(code, u.start(1), u.end(1)):
                self.add(path, code, r.start(1), f"`use` renames `{r.group(1)}!` to `{r.group(2)}`: call the macro by "
                                                 "its name")
                aliases[r.group(2)] = r.group(1)
        for r in CRATE_RENAME.finditer(code):
            self.add(path, code, r.start(1), f"`{r.group(1)}` renamed to `{r.group(2)}`: the scan finds the banned "
                                             "macros by their `std::` and `core::` paths")
        return aliases

    def macros(self, path, code, raw, spans, aliases):
        """The macro sites: a banned macro, or a call through an alias of one (ALIASES {alias: macro}, a path ahead of
        it too, as for a `pub use` re-export, but no `std::` or `core::` path: that names the macro itself)."""
        found = {m.start(): f"`{m.group(1)}!`" for m in MACRO.finditer(code)}
        if aliases:
            names = "|".join(map(re.escape, sorted(aliases)))
            alias = re.compile(rf"(?<![\w:$])(?!(?:::)?(?:std|core)::)(?:::)?(?:\w+::)*({names})\s*!(?!=)")
            for m in alias.finditer(code):  # an alias of a banned name too: the rename labels the site
                found[m.start()] = f"`{m.group(1)}!` (`{aliases[m.group(1)]}!` renamed)"
        for at, name in sorted(found.items()):
            in_const = any(a <= at < b for a, b in spans)
            start = statement_start(code, at)
            reasons = reasons_before(code, raw, start, at)
            if not reasons:
                allowed = "`invariant-not-enforced: <id> ...` or `compile-time: ...`" if in_const else \
                    "`invariant-not-enforced: <id> ...`"
                where = "a const context" if in_const else "product code"
                self.add(path, code, at, f"{name} in {where} without a reason ({allowed})")
                continue
            offset, reason, comment = reasons[0]
            self.site(path, raw, offset, reason, in_const, comment)

    def expectations(self, path, code, lit, raw, spans):
        for m in EXPECT_ATTR.finditer(code):
            close = matching(code, m.end() - 1)
            lints = {w for w in re.findall(r"clippy::\w+", code[m.end():close]) if w in CHECKED_LINTS}
            if not lints:
                continue
            names = ", ".join(sorted(lints))
            reason = REASON_ARG.search(lit, m.end(), close)
            if "clippy::disallowed_macros" in lints:
                self.add(path, code, m.start(), "expectation of clippy::disallowed_macros, but the assertion macros "
                                                "are not in disallowed-macros: the reason goes into a "
                                                "`// invariant-not-enforced: <id> ...` comment above the statement")
            if m.group(1):
                self.add(path, code, m.start(), f"inner #![expect({names})]: the expectation belongs on the check's "
                                                "own statement")
                continue
            if reason is None:
                self.add(path, code, m.start(), f"#[expect({names})] without a reason")
            attr_end = ATTR_CLOSE.match(code, close).end()
            target = self.after_attributes(code, attr_end)
            if ITEM_START.match(code, target):
                self.add(path, code, m.start(), f"#[expect({names})] on an enclosing item, not on the check's own "
                                                "statement")
                continue
            end = statement_end(code, target)
            missing = [lint for lint in sorted(lints) if not CHECKED_LINTS[lint].search(code, target, end)]
            if missing:
                self.add(path, code, m.start(), f"#[expect({', '.join(missing)})] not on the check's own statement")
                continue
            if reason is not None:
                self.site(path, lit, reason.start(), reason.group(1), any(a <= target < b for a, b in spans))

    @staticmethod
    def after_attributes(code, pos):
        """Offset of the first token after pos that is not white space or an outer attribute."""
        while True:
            pos = SPACE.match(code, pos).end()
            if not code.startswith("#", pos) or code.startswith("#!", pos):
                return pos
            bracket = ATTR_OPEN.match(code, pos)
            if bracket is None:
                return pos
            pos = matching(code, bracket.end() - 1)

    def comments(self, path, code, lit, raw):
        for m in SITE_COMMENT.finditer(raw):
            if code[m.start()] == " " and lit[m.start()] == " " and (path, m.start()) not in self.seen:
                self.seen.add((path, m.start()))  # a comment, not a literal, not counted at a macro yet
                self.counts["named"] += 1
                line = line_of(raw, m.start())
                self.ids.setdefault(m.group(1), (path, line))

    def debug_assertions(self, path, code):
        for m in DEBUG_ASSERTIONS.finditer(code):
            self.add(path, code, m.start(), "debug_assertions in product code")


def design_entries(docs):
    """({id: (path, line)}, findings) of the entries in the sections "Invariants not enforced by types" of docs
    ({path: Markdown}); a top-level bullet without a bold id is a finding (6)."""
    entries, findings = {}, []
    for path, text in sorted(docs.items()):
        level, fenced = None, False
        for n, line in enumerate(text.splitlines(), 1):
            if line.lstrip().startswith(("```", "~~~")):
                fenced = not fenced
            heading = None if fenced else HEADING.match(line)
            if heading:
                if level is not None and len(heading.group(1)) <= level:
                    level = None
                if heading.group(2) == SECTION:
                    level = len(heading.group(1))
                continue
            if level is None or fenced or not re.match(r"[-*]\s", line):
                continue
            if m := ENTRY_ID.match(line):
                entries.setdefault(m.group(1), (path, n))
            else:
                findings.append((path, n, "entry without a bold id (**`<id>`**)"))
    return entries, findings


def scan(units, docs):
    """Result of the stage over units ({path: (code, lit, raw)}, product code only) and docs ({path: Markdown})."""
    s = Scan()
    aliases = {}  # over all files: a `pub use` rename is called in other files
    for path, (code, _, _) in sorted(units.items()):
        aliases |= s.renames(path, code)
    for path, (code, lit, raw) in sorted(units.items()):
        spans = const_spans(code)
        s.debug_assertions(path, code)
        s.macros(path, code, raw, spans, aliases)
        s.expectations(path, code, lit, raw, spans)
        s.comments(path, code, lit, raw)
    entries, doc_findings = design_entries(docs)
    findings = s.findings + doc_findings
    findings += [(p, n, f"invariant id `{i}` has no entry in a design's \"{SECTION}\"")
                 for i, (p, n) in s.ids.items() if i not in entries]
    findings += [(p, n, f"design entry `{i}` has no site in product code")
                 for i, (p, n) in entries.items() if i not in s.ids and p.startswith(BUILT_DOCS)]
    return Result([f"{p}:{n}: {what}" for p, n, what in sorted(findings)], s.counts["compile-time"],
                  s.counts["named"], len(entries))


def summary(result):
    """(ok, detail) of the stage line: `<n> findings: <first>` or `<c> compile-time, <i> named, <k> entries`."""
    if result.findings:
        return False, f"{len(result.findings)} findings: {result.findings[0]}"
    return True, f"{result.compile_time} compile-time, {result.named} named, {result.entries} entries"




# ---------------------------------------------------------------- Rust source: code, comments and test items

RUST_START = re.compile(r"//|/\*|(?<!\w)b?r#*\"|(?<!\w)b?\"|\"|(?<!\w)b?'")
RUST_STR_BODY = re.compile(r"(?:\\.|[^\"\\])*(?:\"|\Z)", re.S)
RUST_CHAR = re.compile(r"'(?:\\(?:x[0-9a-fA-F]{2}|u\{[0-9a-fA-F]*\}|.)|[^\\'\n])'")
BLOCK_COMMENT_TOKEN = re.compile(r"/\*|\*/")
TEST_ATTR = re.compile(r"#\s*\[\s*test\s*\]")
MOD_DECL = re.compile(r"(?:\s|#\s*\[[^\]]*\])*(?:pub(?:\s*\([^)]*\))?\s+)?mod\s+([A-Za-z_]\w*)\s*;")
CFG_ATTR = re.compile(r"#\s*(!?)\s*\[\s*cfg\s*\(")
PATH_ATTR = re.compile(r'#\s*\[\s*path\s*=\s*"([^"\\]*)"\s*\]')
ANY_MOD_DECL = re.compile(r"(?<![\w])mod\s+([A-Za-z_]\w*)\s*;")
CFG_TOKEN = re.compile(r'\s*(?:(any|all|not)\s*\(|feature\s*=\s*"([^"\\]*)"|([A-Za-z_]\w*)(\s*=\s*"[^"\\]*")?)\s*')
CFG_SEP, CFG_CLOSE = re.compile(r"\s*,?\s*"), re.compile(r"\)\s*")


def line_numbers(text):
    """Offset -> 1-based line number in text."""
    newlines = [m.start() for m in re.finditer("\n", text)]
    return lambda offset: bisect.bisect_left(newlines, offset) + 1


def rust_split(src, keep_literals=False):
    """Split Rust source into code and comments. Returns (code, comments): code is src with comments and string
    and char literals blanked (newlines kept, so offsets and lines stay; with keep_literals the literals stay);
    comments is [(line, text)]."""
    code, comments, i, n, line = [], [], 0, len(src), line_numbers(src)
    while (m := RUST_START.search(src, i)) is not None:
        code.append(src[i:m.start()])
        start, tok = m.start(), m.group()
        if tok == "//":
            end = src.find("\n", start)
            end = n if end < 0 else end
            comments.append((line(start), src[start:end]))
        elif tok == "/*":
            end = block_comment_end(src, start)
            comments.append((line(start), src[start:end]))
        elif tok.endswith("'"):
            lit = RUST_CHAR.match(src, m.end() - 1)
            if lit is None:  # a lifetime or label: code
                code.append(tok)
                i = m.end()
                continue
            end = lit.end()
        elif "r" in tok:
            close = '"' + "#" * tok.count("#")
            end = src.find(close, m.end())
            end = n if end < 0 else end + len(close)
        else:
            end = RUST_STR_BODY.match(src, m.end()).end()
        literal = tok not in ("//", "/*")
        code.append(src[start:end] if literal and keep_literals else re.sub(r"[^\n]", " ", src[start:end]))
        i = end
    code.append(src[i:])
    return "".join(code), comments


def block_comment_end(src, start):
    """End offset of the (nestable) block comment starting at start."""
    depth = 0
    for m in BLOCK_COMMENT_TOKEN.finditer(src, start):
        depth += 1 if m.group() == "/*" else -1
        if depth == 0:
            return m.end()
    return len(src)


def blank(text, regions):
    """text with the characters in regions ([(start, end)], may overlap) blanked, newlines kept."""
    out, pos = [], 0
    for start, end in sorted(regions):
        start = max(start, pos)
        if end > start:
            out += [text[pos:start], re.sub(r"[^\n]", " ", text[start:end])]
            pos = end
    return "".join(out + [text[pos:]])


def cfg_test_only(pred, test_features=frozenset()):
    """True when the cfg predicate PRED (the text inside `cfg(..)`, literals kept) holds only in test builds: `test`,
    a feature of TEST_FEATURES (enabled only by dev-dependencies), `any` of such predicates only, `all` with one of
    them. A predicate it cannot read is product code."""
    def parse(pos):  # -> (test-only, or None when unreadable; the position after the predicate)
        m = CFG_TOKEN.match(pred, pos)
        if m is None:
            return None, pos
        if m.group(3):
            return m.group(3) == "test" and m.group(4) is None, m.end()
        if m.group(2) is not None:
            return m.group(2) in test_features, m.end()
        args, pos = [], m.end()
        while pos < len(pred) and pred[pos] != ")":
            value, pos = parse(pos)
            if value is None:
                return None, pos
            args.append(value)
            pos = CFG_SEP.match(pred, pos).end()
        if pos >= len(pred):
            return None, pos
        pos = CFG_CLOSE.match(pred, pos).end()
        return {"any": bool(args) and all(args), "all": any(args), "not": False}[m.group(1)], pos

    value, end = parse(0)
    return bool(value) and end == len(pred)


def test_items(code, lit=None, test_features=frozenset()):
    """(regions, modules) of the test-only items in code (rust_split's; LIT: the same with literals kept, which the
    cfg features and `#[path]` need): regions [(start, end)] from a `#[test]` or test-only `#[cfg(..)]` attribute
    (cfg_test_only) to the end of its item (closing brace, or `;`); modules: (name, `#[path]` file or None) of the
    test-only `mod <name>;` declarations (their files are test code). A test-only `#![cfg(..)]`: the whole file."""
    lit = code if lit is None else lit
    attrs = []
    for attr in CFG_ATTR.finditer(code):
        close = matching(code, attr.end() - 1)
        end = re.compile(r"\s*\]").match(code, close)
        if end is None or not cfg_test_only(lit[attr.end():close - 1].strip(), test_features):
            continue
        if attr.group(1):
            return [(0, len(code))], []
        attrs.append((attr.start(), end.end()))
    attrs += [(attr.start(), attr.end()) for attr in TEST_ATTR.finditer(code)]
    regions, modules = [], []
    for start, attr_end in attrs:
        semi, brace = code.find(";", attr_end), code.find("{", attr_end)
        if semi >= 0 and (brace < 0 or semi < brace):
            decl = MOD_DECL.match(code, attr_end)
            if decl and decl.end() == semi + 1:
                path = PATH_ATTR.search(lit, attr_end, decl.end())
                modules.append((decl.group(1), path.group(1) if path else None))
            regions.append((start, semi + 1))
        elif brace >= 0:
            regions.append((start, matching(code, brace)))
    return regions, modules


def module_decls(code, lit):
    """(name, `#[path]` file or None) of every `mod <name>;` declaration in code (rust_split's; LIT with literals)."""
    out = []
    for m in ANY_MOD_DECL.finditer(code):
        head = max(code.rfind(c, 0, m.start()) for c in ";{}")
        path = PATH_ATTR.search(lit, head + 1, m.start())
        out.append((m.group(1), path.group(1) if path else None))
    return out


def module_files(path, name):
    """(file, directory prefix) of module name declared in the file path: `<dir>/<name>.rs` or `<dir>/<name>/...`,
    where dir is path's directory for lib.rs, main.rs and mod.rs and `<path without .rs>/` otherwise."""
    p = pathlib.PurePosixPath(path)
    d = p.parent if p.name in ("lib.rs", "main.rs", "mod.rs") else p.parent / p.stem
    return str(d / f"{name}.rs"), f"{d / name}/"


def declared_files(path, decls):
    """(files, directory prefixes) of the module declarations DECLS ([(name, `#[path]` file or None)]) in the file
    PATH; a `#[path]` file is relative to the declaring file's directory (declarations outside inline modules)."""
    files, dirs = set(), []
    for name, attr in decls:
        if attr is not None:
            files.add(posixpath.normpath(posixpath.join(posixpath.dirname(path), attr)))
            continue
        f, d = module_files(path, name)
        files.add(f)
        dirs.append(d)
    return files, dirs


def crate_dir(path):
    """The crate directory of a source path (`crates/x` of `crates/x/src/...`: the parts before the first `src`)."""
    parts = pathlib.PurePosixPath(path).parts
    return "/".join(parts[:parts.index("src")])


def product_units(texts, test_features=None):
    """{path: (code, code with literals, source)} of the non-test code in texts ({path: Rust source}): files under a
    `src` directory that are no test module file (a test-only `mod x;`, also with `#[path]`, and every module a test
    file declares), with test-only items (test_items) blanked in all three; code as rust_split gives it (comments and
    literals blanked), the second with string and char literals kept, the third the source with its comments.
    TEST_FEATURES: {crate dir: the features only dev-dependencies enable} (test_only_features)."""
    split, test_files, test_dirs, decls = {}, set(), [], {}
    for path, src in texts.items():
        if "src" not in pathlib.PurePosixPath(path).parts:
            continue
        code, lit = rust_split(src)[0], rust_split(src, keep_literals=True)[0]
        regions, modules = test_items(code, lit, (test_features or {}).get(crate_dir(path), frozenset()))
        files, dirs = declared_files(path, modules)
        test_files |= files
        test_dirs += dirs
        code, lit = blank(code, regions), blank(lit, regions)
        decls[path] = module_decls(code, lit)
        split[path] = (code, lit, blank(src, regions))

    def is_test(p):
        return p in test_files or p.startswith(tuple(test_dirs))

    todo, seen = [p for p in split if is_test(p)], set()
    while todo:  # every module a test file declares is a test file
        path = todo.pop()
        if path in seen:
            continue
        seen.add(path)
        files, dirs = declared_files(path, decls[path])
        test_files |= files
        test_dirs += dirs
        todo += [p for p in split if p in files or p.startswith(tuple(dirs))]
    return {p: v for p, v in split.items() if not is_test(p)}


def test_only_features(manifests):
    """{crate dir: its test-only features} of MANIFESTS ({directory: parsed Cargo.toml}, the root's too). A feature is
    test-only on positive evidence: a `[dev-dependencies]` entry (also per target, also the crate's own) enables it,
    or a feature so enabled does, and no product edge enables it. A product edge: `default`, a `[dependencies]`,
    `[build-dependencies]` (also per target) or `[workspace.dependencies]` entry, a `<crate>/<feature>` of any
    `[features]`, and the features these enable. A feature nobody enables (a `--features` switch) is product code."""
    names = {m["package"]["name"]: d for d, m in manifests.items() if "package" in m}
    product, dev = {d: {"default"} for d in names.values()}, {d: set() for d in names.values()}

    def edges(tables, into):
        for spec_of in tables:
            for key, spec in spec_of.items():
                if isinstance(spec, dict) and (d := names.get(spec.get("package", key))):
                    into[d] |= set(spec.get("features", []))

    for m in manifests.values():
        targets = list(m.get("target", {}).values())
        edges([m.get("dependencies", {}), m.get("build-dependencies", {}), m.get("workspace", {}).get("dependencies", {}),
               *(t.get(k, {}) for t in targets for k in ("dependencies", "build-dependencies"))], product)
        edges([m.get("dev-dependencies", {}), *(t.get("dev-dependencies", {}) for t in targets)], dev)
        for values in m.get("features", {}).values():
            for crate, _, feature in (v.partition("/") for v in values if "/" in v):
                if d := names.get(crate.rstrip("?")):
                    product[d].add(feature)

    def closure(features, start):
        on, todo = set(), list(start)
        while todo:
            f = todo.pop()
            if f in features and f not in on:
                on.add(f)
                todo += [v for v in features[f] if "/" not in v and not v.startswith("dep:")]
        return on

    out = {}
    for d in names.values():
        features = manifests[d].get("features", {})
        out[d] = frozenset(closure(features, dev[d]) - closure(features, product[d]))
    return out



# ---------------------------------------------------------------- the check over a tree

INVARIANT_DOCS = ["specs/architecture/**/*.md", "specs/planned/**/*.md", "crates/*/README.md", "hardware/fw/README.md"]
INVARIANT_MANIFESTS = ["Cargo.toml", "crates/*/Cargo.toml", "hardware/fw/Cargo.toml", "hardware/fw/*/*/Cargo.toml"]
# The directories of product code: the simulator's crates and the driver-module firmware's workspace.
SOURCE_DIRS = ["crates", "hardware/fw"]
# The ban on the methods of the model trait (finding 7): the trait, the crates that ban them, the banned paths' prefix.
MODEL_TRAIT = "crates/sim-periph/src/model/mod.rs"
MODEL_BAN_CRATES = ["sim-cortex-m", "sim-periph-generic", "sim-periph-stm32"]
MODEL_METHOD = "sim_periph::model::ModelDef::"
MODEL_TRAIT_START = re.compile(r"^pub trait ModelDef\b", re.M)
TRAIT_FN = re.compile(r"^    fn (\w+)", re.M)
TRAIT_END = re.compile(r"^\}", re.M)
DISALLOWED_METHODS = re.compile(r"^disallowed-methods\s*=", re.M)


def model_methods(trait_src):
    """The `fn` items of `pub trait ModelDef` in TRAIT_SRC, in order: the lines `    fn <name>` from
    `pub trait ModelDef` to the first `}` at the start of a line (default bodies are indented)."""
    start = MODEL_TRAIT_START.search(trait_src)
    if not start:
        return []
    end = TRAIT_END.search(trait_src, start.end())
    return TRAIT_FN.findall(trait_src, start.end(), end.start() if end else len(trait_src))


def model_ban_findings(trait_src, clippy_texts):
    """Findings `<path>:<line>: <finding>` of the ban on the model trait's methods: TRAIT_SRC is the text of
    MODEL_TRAIT (None when missing), CLIPPY_TEXTS maps each `crates/<crate>/clippy.toml` to its text (None when
    missing). A clippy.toml must ban the trait's `fn` items, in order, as its `MODEL_METHOD` entries."""
    methods = model_methods(trait_src or "")
    if not methods:
        return [f"{MODEL_TRAIT}:1: no `fn` items of `pub trait ModelDef`, the methods the model crates' "
                "clippy.toml ban"]
    findings = []
    for path, text in sorted(clippy_texts.items()):
        if text is None:
            findings.append(f"{path}:1: missing: it bans the methods of the model trait")
            continue
        try:
            entries = tomllib.loads(text).get("disallowed-methods", [])
        except tomllib.TOMLDecodeError as e:
            findings.append(f"{path}:1: not TOML ({e})")
            continue
        banned = [e["path"][len(MODEL_METHOD):] for e in entries if e.get("path", "").startswith(MODEL_METHOD)]
        if banned != methods:
            key = DISALLOWED_METHODS.search(text)
            findings.append(f"{path}:{line_of(text, key.start()) if key else 1}: the banned `{MODEL_METHOD}*` methods "
                            f"{banned} differ from the `fn` items of `pub trait ModelDef` in {MODEL_TRAIT} {methods}")
    return findings


def model_ban_inputs(root):
    """(trait text, {clippy.toml path: text}) of the tree at ROOT, None for a missing file; None for a tree without
    `crates/sim-periph` (the fixture trees of the scanner)."""
    if not (root / "crates/sim-periph").is_dir():
        return None

    def read(rel):
        path = root / rel
        return path.read_text(errors="replace") if path.is_file() else None

    return read(MODEL_TRAIT), {f"crates/{c}/clippy.toml": read(f"crates/{c}/clippy.toml") for c in MODEL_BAN_CRATES}


def finding_key(finding):
    """The sort key of a finding `<path>:<line>: ...`: path, then line as a number."""
    path, line, _ = finding.split(":", 2)
    return path, int(line)


def inputs(root):
    """(texts, docs, test features) of the tree at ROOT (pathlib): the `.rs` files under SOURCE_DIRS (outside target/),
    the INVARIANT_DOCS, and test_only_features of the manifests."""
    def read(paths):
        return {p.relative_to(root).as_posix(): p.read_text(errors="replace") for p in paths if p.is_file()}

    texts = read(p for d in SOURCE_DIRS for p in sorted((root / d).rglob("*.rs")) if "target" not in p.relative_to(root).parts)
    docs = read(p for pattern in INVARIANT_DOCS for p in sorted(root.glob(pattern)))
    manifests = read(p for pattern in INVARIANT_MANIFESTS for p in root.glob(pattern))
    return texts, docs, test_only_features({posixpath.dirname(p): tomllib.loads(t) for p, t in manifests.items()})


def check(root):
    """(ok, one line, log text) of the scanner and the model trait's ban (finding 7) on the tree at ROOT."""
    texts, docs, features = inputs(root)
    result = scan(product_units(texts, features), docs)
    ban = model_ban_inputs(root)
    if ban is not None:
        result.findings = sorted(result.findings + model_ban_findings(*ban), key=finding_key)
    ok, detail = summary(result)
    return ok, detail, "\n".join(result.findings) or detail
