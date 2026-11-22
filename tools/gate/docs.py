"""The docs checks of gate statements 9 and 12 (the writing guide specs/writing-style.md, the rules marked (G)).

Statement 9: `docs_check` over the worktree (HEAD plus uncommitted and untracked files): links in docs/, specs/, and every
Markdown file of the driver-module firmware (hardware/fw/**/*.md, which join the links, Vale, the diagram check, and the
length warning, not the symbol or `Crates:` check), the
rust examples that run as doctests, README indexes, diagram characters, code names in specs/architecture/ (symbols, with
the shrink-only list of misses in docs-symbols.toml), the `Crates:` line and the length warning; `doc_build_check`: the
API docs of the model crates build with the docs lints denied.

Statement 12: `vale_files`, `vale_check` run Vale with the settings of `.vale.ini` over the switched-on docs files: a
docs file is switched on when a section matches it with a non-empty `BasedOnStyles`. The README, `Crates:` and length
checks of statement 9 follow the switch too. Every docs file matches exactly one section. The statement assembles the
styles directory from the env image and styles/, and fails on every alert. Sections are read as Vale reads them
(`Section.match`). Standard library only."""
import dataclasses, json, os, re, shlex, shutil, subprocess, tomllib, urllib.parse

import crate_groups
from invariants import rust_split

SYMBOLS_FILE = "tools/gate/docs-symbols.toml"
VALE_INI = ".vale.ini"
LAYERS = "tools/layers/layers.toml"
CARGO_LOCK = "Cargo.lock"
LOG = "target/gate-logs/09-docs.log"
# the links of every docs file here resolve, switched on or not
LINK_GLOBS = ["docs/**/*.md", "specs/**/*.md", "hardware/fw/**/*.md"]
# The docs files: tracked files matching one of these (nothing else, so ops/, sources/, fixtures and
# FAILED_APPROACHES.md are out by construction).
DOCS_GLOBS = ["docs/**/*.md", "specs/*.md", "specs/architecture/**/*.md", "specs/planned/**/*.md",
              "specs/process/**/*.md", "crates/*/README.md", "crates/*/src/**/*.md", "crates/*/spec/**/*.md",
              ".claude/skills/**/*.md", ".claude/agents/*.md", "AGENTS.md", "hardware/fw/**/*.md"]
# Docs directories: a directory under one of these roots (the root included) that holds a docs file.
DIR_ROOTS = ["docs", "specs", "crates/*/spec"]
SYMBOL_GLOBS = ["specs/architecture/**/*.md"]
CRATES_GLOBS = ["specs/architecture/**/*.md"]
# The rust examples run as doctests of DOCTESTS_CRATE (spec-A-docs-checks-5.md "Behavior", commit 922dd838): every rust block (`rust`
# or `ignore` first) of any file of the tree matching these (outside EXAMPLE_EXCLUDED, docs file or not) is in a file
# that its lib.rs includes, and none is marked `ignore` (every example outside specs/planned/ compiles).
EXAMPLE_GLOBS = ["specs/**/*.md", "docs/**/*.md"]
EXAMPLE_EXCLUDED = ["specs/planned/**"]
RUST_INFO = {"rust", "ignore"}
DOCTESTS_CRATE = "crates/sim-docs-tests"
DOCTESTS_LIB = f"{DOCTESTS_CRATE}/src/lib.rs"
INCLUDE_DOC = re.compile(r"^[ \t]*#\[doc\s*=\s*include_str!\(\s*\"([^\"]+)\"\s*\)\s*\]", re.M)
MAX_LINES = 400  # a switched-on file over this warns (design "Docs cleanup": the check only warns)
# Diagram characters (guide "Diagrams"): printable ASCII, the box-drawing characters and the arrows.
DIAGRAM_CHARS = frozenset(map(chr, range(0x20, 0x7F))) | frozenset("─│┌┐└┘├┤┬┴┼") | frozenset("►◄▲▼")
EXTERNAL_ROOTS = ("std", "core", "alloc")  # path roots that are never workspace code
EVERY_CRATE = "every crate of the workspace"

FENCE_OPEN = re.compile(r"^( *)(`{3,}|~{3,})(.*)$")  # parse() bounds the indent
LIST_ITEM = re.compile(r"^( *)([-*+]|\d{1,9}[.)])( +|$)")
ATX = re.compile(r"^ {0,3}(#{1,6})(?:[ \t]+(.*?))?(?:[ \t]+#+)?[ \t]*$")
HTML_ANCHOR = re.compile(r"<a\s[^>]*?(?:id|name)\s*=\s*[\"']([^\"']+)[\"']", re.I)
INLINE_LINK = re.compile(r"!?\[(?:[^\[\]]|\[[^\[\]]*\])*\]\(\s*(<[^>\n]*>|[^()\s]*(?:\([^()\s]*\)[^()\s]*)*)"
                         r"(?:\s+(?:\"[^\"]*\"|'[^']*'|\([^)]*\)))?\s*\)")
REF_DEF = re.compile(r"^ {0,3}\[[^\]]+\]:\s*(<[^>]*>|\S+)")
SCHEME = re.compile(r"^[A-Za-z][A-Za-z0-9+.-]*:")
IDENT = r"[A-Za-z_][A-Za-z0-9_]*"
CAMEL = re.compile(r"[A-Z][a-z0-9]+(?:[A-Z][a-z0-9]*)+\Z")
CALL = re.compile(r"[a-z_][a-z0-9_]*\(\)\Z")
PATH = re.compile(rf"{IDENT}(?:::{IDENT})+(?:\(\)|<.*>)?\Z")
GENERIC = re.compile(rf"{IDENT}<.*>\Z")
HEADER_KEY = re.compile(r"(?:Status|Crates|Read first):")
CRATE_NAME = re.compile(r"`([^`]+)`\Z")


# ---------------------------------------------------------------- scope and switch

def glob_regex(pattern):
    """Translate a path glob: `**` spans path components, `*` and `?` stay within one component."""
    out, i = "", 0
    while i < len(pattern):
        if pattern.startswith("**/", i):
            out, i = out + "(?:.*/)?", i + 3
        elif pattern.startswith("**", i):
            out, i = out + ".*", i + 2
        elif pattern[i] == "*":
            out, i = out + "[^/]*", i + 1
        elif pattern[i] == "?":
            out, i = out + "[^/]", i + 1
        else:
            out, i = out + re.escape(pattern[i]), i + 1
    return re.compile(out + r"\Z", re.S)  # re.S: `**` also spans a "\n" in a path


def matches_any(path, patterns):
    return any(glob_regex(p).match(path) for p in patterns)


def rust_words(texts):
    """The identifiers of the code parts (rust_split: comments and literals removed) of TEXTS ({path: Rust source})."""
    return {w for src in texts.values() for w in re.findall(IDENT, rust_split(src)[0])}


def is_docs_file(path):
    return matches_any(path, DOCS_GLOBS)


def docs_dirs(paths):
    """The docs directories of the docs files PATHS: under DIR_ROOTS, holding a docs file."""
    dirs = {os.path.dirname(p) for p in paths if is_docs_file(p)}
    return sorted(d for d in dirs if matches_any(d, [*DIR_ROOTS, *(f"{r}/**" for r in DIR_ROOTS)]))


def expand_braces(pattern):
    """The globs of a Vale section pattern with `{a,b}` alternatives (nested ones too)."""
    m = re.search(r"\{([^{}]*)\}", pattern)
    if not m:
        return [pattern]
    return [g for alt in m.group(1).split(",") for g in expand_braces(pattern[:m.start()] + alt + pattern[m.end():])]


def vale_glob_regex(pattern, doublestar):
    """A glob (no braces) as Vale reads it. DOUBLESTAR (the section pattern holds `**`): a doublestar glob, `*`, `?`
    and `[...]` inside one path component, `**/` any number of components; else a gobwas glob without separators,
    `*`, `?` and `[...]` also match `/`. Both: `[...]` classes (`!` negates) and `\\` escapes."""
    star, one, sep = ("[^/]*", "[^/]", "/") if doublestar else (".*", ".", "")
    out, i = "", 0
    while i < len(pattern):
        c = pattern[i]
        if doublestar and pattern.startswith("**/", i):
            out, i = out + "(?:.*/)?", i + 3
        elif doublestar and pattern.startswith("**", i):
            out, i = out + ".*", i + 2
        elif c == "\\" and i + 1 < len(pattern):
            out, i = out + re.escape(pattern[i + 1]), i + 2
        elif c == "*":
            out, i = out + star, i + 1
        elif c == "?":
            out, i = out + one, i + 1
        elif c == "[" and "]" in pattern[i + 2:]:
            end = pattern.index("]", i + 2)
            body = pattern[i + 1:end].replace("\\", "\\\\")
            body = "^" + body[1:] + sep if body.startswith("!") else body
            out, i = out + "[" + body + "]", end + 1
        else:
            out, i = out + re.escape(c), i + 1
    return re.compile(out + r"\Z", re.S)


GLOBAL_SECTIONS = ("formats", "asciidoctor", "sphinx", "DEFAULT")  # Vale's sections that are no file glob


@dataclasses.dataclass
class Section:
    """One section of a .vale.ini: its pattern, its `key = value` lines in order, and whether it is switched on (a
    non-empty BasedOnStyles)."""
    label: str
    keys: list  # [(key, value)]

    @property
    def styles(self):
        return next((v for k, v in reversed(self.keys) if k == "BasedOnStyles"), "")

    @property
    def on(self):
        return bool(self.styles.strip(" ,"))

    @property
    def globs(self):
        return expand_braces(self.label)

    def match(self, path):
        """Vale's reading of the pattern (its internal/glob): a pattern that holds `**` is a doublestar glob (`*`
        inside one path component, `**/` any number of them), one without `**` a gobwas glob (`*` across components);
        `{a,b}` alternatives in both; `[*]` is every file."""
        if self.label == "*":
            return True
        if self.label in GLOBAL_SECTIONS:
            return False
        if not hasattr(self, "_rx"):
            self._rx = [vale_glob_regex(g, "**" in self.label) for g in self.globs]
        return any(rx.match(path) for rx in self._rx)


def ini_parse(text):
    """([(key, value)] of the lines before the first section, [Section]) of a .vale.ini text, in file order; None for
    no file."""
    if text is None:
        return None
    top, sections = [], []
    for raw in text.splitlines():
        line = raw.strip()
        if not line or line.startswith(("#", ";")):
            continue
        if line.startswith("[") and line.endswith("]"):
            sections.append(Section(line[1:-1].strip(), []))
        elif "=" in line:
            key, value = (s.strip() for s in line.split("=", 1))
            (sections[-1].keys if sections else top).append((key, value))
    return top, sections


def ini_sections(text):
    parsed = ini_parse(text)
    return None if parsed is None else parsed[1]


def vale_sections(text):
    """[(globs, on)] of the sections of a .vale.ini text, in file order: on when the section sets a non-empty
    BasedOnStyles. None for no file."""
    sections = ini_sections(text)
    return None if sections is None else [(s.globs, s.on) for s in sections]


def section_of(sections, path):
    """The section of SECTIONS that gives PATH its rules in Vale (the last that matches it: a later section wins)."""
    return next((s for s in reversed(sections or []) if s.match(path)), None)


def section_findings(paths, sections):
    """Every docs file among PATHS matches exactly one of SECTIONS (the local .vale.ini's; nothing to check without
    the file)."""
    out = []
    for path in sorted(p for p in paths if is_docs_file(p)) if sections else []:
        hits = [s for s in sections if s.match(path)]
        if not hits:
            out.append(f"{path}: no section of {VALE_INI} matches it")
        elif len(hits) > 1:
            out.append(f"{path}: {len(hits)} sections of {VALE_INI} match it: {', '.join(f'[{s.label}]' for s in hits)}")
    return out


class Switch:
    """Which docs files are switched on: a section of the .vale.ini text matches the path and sets a non-empty
    BasedOnStyles. No file: nothing is on."""

    def __init__(self, text):
        self.sections = ini_sections(text) or []

    def on(self, path):
        return any(s.on and s.match(path) for s in self.sections)


# ---------------------------------------------------------------- Markdown

@dataclasses.dataclass
class Fence:
    line: int  # of the opening fence (1-based)
    info: str
    body: list  # [(line, text)]
    closed: bool


@dataclasses.dataclass
class Doc:
    """A Markdown text split into fenced blocks and the prose outside them (HTML comment blocks left out): `blocks`,
    the paragraphs and headings as [(line, text with code spans and inline comments blanked)]; `prose`, the same
    lines in one list; `spans`, the code spans."""
    fences: list  # [Fence]
    blocks: list  # [[(line, blanked text)]]
    spans: list  # [(line, column, code span text)] of every code span outside fences, whatever its backtick count

    @property
    def prose(self):
        return [line for block in self.blocks for line in block]


def parse(text):
    """Doc of TEXT. A fence opens at up to 3 spaces past the content indent of the list item it is in (so one in a
    nested item may be indented 4 or more); an HTML comment block (a line starting with `<!--`, to the line holding
    `-->`) is no prose. Code spans, inline comments and links are read per block of consecutive prose lines, so a
    span or a link text wrapped across lines counts."""
    fences, blocks, spans = [], [], []
    fence, comment, lists, para = None, False, [], []  # lists: the content indents of the open list items

    def flush():
        if para:
            lines, found = blank_block(para)
            blocks.append(lines)
            spans.extend(found)
            para.clear()
    for n, line in enumerate(text.splitlines(), 1):
        if fence is not None:
            mark, container = fence[0], fence[4]
            if re.match(rf"^ {{0,{container + 3}}}{re.escape(mark[0])}{{{len(mark)},}}[ \t]*$", line):
                fences.append(Fence(fence[1], fence[2], fence[3], True))
                fence = None
            else:
                fence[3].append((n, line))
            continue
        if comment:
            comment = "-->" not in line
            continue
        if not line.strip():
            flush()
            continue
        indent = len(line) - len(line.lstrip(" "))
        while lists and lists[-1] > indent:
            lists.pop()
        container = lists[-1] if lists else 0
        m = FENCE_OPEN.match(line)
        if m and len(m.group(1)) <= container + 3 and not (m.group(2)[0] == "`" and "`" in m.group(3)):
            flush()
            fence = [m.group(2), n, m.group(3).strip(), [], container]
            continue
        if indent <= container + 3 and line.lstrip(" ").startswith("<!--"):
            flush()
            comment = "-->" not in line[line.index("<!--") + 4:]
            continue
        item = LIST_ITEM.match(line)
        if item:
            gap = len(item.group(3))
            lists.append(len(item.group(1)) + len(item.group(2)) + (gap if 1 <= gap <= 4 else 1))
        if ATX.match(line):
            flush()
            para.append((n, line))
            flush()
            continue
        para.append((n, line))
    flush()
    if fence is not None:
        fences.append(Fence(fence[1], fence[2], fence[3], False))
    return Doc(fences, blocks, spans)


def blank(text):
    return re.sub(r"[^\n]", " ", text)


def blank_block(block):
    """([(line, text)] of BLOCK ([(line, text)], consecutive prose lines) with its code spans and inline HTML
    comments blanked, [(line, column, text)] of its code spans): a span closes at the next backtick run of its opening
    run's length and may wrap lines (a line break in it reads as a space; one space each side is stripped)."""
    text = "\n".join(t for _, t in block)
    out, found, i = [], [], 0
    for m in re.finditer(r"`+", text):
        if m.start() < i:
            continue
        run = m.group()
        close = re.compile(rf"(?<!`){run}(?!`)").search(text, m.end())
        if not close:
            continue
        out.append(text[i:m.start()] + blank(text[m.start():close.end()]))
        span = text[m.end():close.start()].replace("\n", " ")
        if len(span) > 1 and span[0] == " " and span[-1] == " " and span.strip():
            span = span[1:-1]
        found.append((*locate(block, m.start()), span))
        i = close.end()
    out.append(text[i:])
    blanked = re.sub(r"<!--.*?-->", lambda c: blank(c.group()), "".join(out), flags=re.S)
    return list(zip((n for n, _ in block), blanked.split("\n"))), found


def locate(block, offset):
    """(line number, 1-based column) of the character at OFFSET of BLOCK's lines joined with newlines."""
    for n, t in block:
        if offset <= len(t):
            return n, offset + 1
        offset -= len(t) + 1
    return block[-1][0], len(block[-1][1]) + 1


def info_words(info):
    return [w for w in re.split(r"[,\s]+", info) if w]


def anchors(text):
    """The link anchors of a Markdown text: GitHub's heading anchors (outside fenced blocks; lowercase, every
    character that is not a letter, digit, space, `-` or `_` removed, spaces as `-`, a repeated one with `-1`, `-2`)
    and the `id`/`name` of HTML anchors."""
    doc, seen, out = parse(text), {}, set()
    raw = dict(enumerate(text.splitlines(), 1))
    for n, _ in doc.prose:
        m = ATX.match(raw[n])
        if m:
            base = heading_anchor(m.group(2) or "")
            count = seen.get(base, 0)
            seen[base] = count + 1
            out.add(base if count == 0 else f"{base}-{count}")
        out.update(HTML_ANCHOR.findall(raw[n]))
    return out


def heading_anchor(text):
    text = re.sub(r"!?\[([^\]]*)\]\([^)]*\)", r"\1", text)  # a link in a heading anchors by its text
    text = re.sub(r"<[^>]+>", "", text)
    kept = "".join(c for c in text.lower() if c.isalnum() or c in " -_")
    return kept.replace(" ", "-")


def links(doc):
    """[(line, target)] of the Markdown links (inline and reference definitions) outside code and HTML comments, read
    per block so that a link text may wrap lines; LINE is the line of the target."""
    out = []
    for block in doc.blocks:
        out += [(n, m.group(1)) for n, m in ((n, REF_DEF.match(line)) for n, line in block) if m]
        text = "\n".join(line for _, line in block)
        out += [(locate(block, m.start(1))[0], m.group(1)) for m in INLINE_LINK.finditer(text)
                if not REF_DEF.match(text, text.rfind("\n", 0, m.start()) + 1)]
    out.sort(key=lambda x: x[0])
    return [(n, t[1:-1] if t.startswith("<") and t.endswith(">") else t) for n, t in out]


def resolve(path, target):
    """(repository path or None when it leaves the repository, fragment or None) of a relative link TARGET in PATH;
    None for a link with a scheme or an empty target."""
    if not target or SCHEME.match(target):
        return None
    file, _, fragment = target.partition("#")
    file = urllib.parse.unquote(file)
    if not file:
        return path, fragment or None
    joined = os.path.normpath(file.lstrip("/") if file.startswith("/") else os.path.join(os.path.dirname(path), file))
    return (None if joined == ".." or joined.startswith("../") else "" if joined == "." else joined), fragment or None


# ---------------------------------------------------------------- the checks

def diagram_findings(path, doc):
    out = []
    for fence in doc.fences:
        if info_words(fence.info)[:1] != ["text"]:
            continue
        for n, line in fence.body:
            out += [f"{path}:{n}:{col}: U+{ord(c):04X} '{c}' not allowed in a diagram"
                    for col, c in enumerate(line, 1) if c not in DIAGRAM_CHARS]
    return out


def included_docs(lib_text):
    """The repository paths of the files that the doctests crate's lib.rs (LIB_TEXT, None when it does not exist)
    includes as documentation (`#[doc = include_str!("<path relative to src/>")]`)."""
    base = os.path.dirname(DOCTESTS_LIB)
    return {os.path.normpath(os.path.join(base, p)) for p in INCLUDE_DOC.findall(lib_text or "")}


def example_findings(tree, included):
    """The rust blocks (RUST_INFO first) of the files of TREE in EXAMPLE_GLOBS (outside EXAMPLE_EXCLUDED): each one of
    a file that INCLUDED (included_docs) does not hold, and each one marked `ignore`."""
    out = []
    for path in sorted(p for p in tree.paths if matches_any(p, EXAMPLE_GLOBS) and not matches_any(p, EXAMPLE_EXCLUDED)):
        for fence in parse(tree.read(path) or "").fences:  # a text that is not available has none
            words = info_words(fence.info)
            if words[:1] and words[0] in RUST_INFO:
                if path not in included:
                    out.append(f"{path}:{fence.line}: rust example not compiled (include the file in {DOCTESTS_CRATE})")
                if any(w == "ignore" or w.startswith("ignore-") for w in words):
                    out.append(f"{path}:{fence.line}: rust example marked ignore (every example outside specs/planned/"
                               " compiles)")
    return out


class Tree:
    """The files a check sees: PATHS (every file of the tree), TEXTS ({path: text} of the docs files) and READ, which
    returns the text of any other Markdown file of the tree (or None when it is not available)."""

    def __init__(self, paths, texts, read=lambda path: None):
        self.paths, self.texts, self._read = set(paths), texts, read
        self.dirs = {d for p in self.paths for d in parents(p)}
        self._anchors = {}

    def read(self, path):
        """The text of PATH: a docs file's from TEXTS, any other from READ (None when it is not available)."""
        text = self.texts.get(path)
        return self._read(path) if text is None else text

    def exists(self, path):
        return path == "" or path in self.paths or path in self.dirs

    def anchors(self, path):
        if path not in self._anchors:
            text = self.read(path)
            self._anchors[path] = None if text is None else anchors(text)
        return self._anchors[path]


def parents(path):
    parts = path.split("/")[:-1]
    return ["/".join(parts[:i]) for i in range(1, len(parts) + 1)]


def link_findings(path, doc, tree, readme=False):
    """The link check; in a docs directory's README.md (README) a missing target is the README check's finding."""
    out = []
    for n, target in links(doc):
        resolved = resolve(path, target)
        if resolved is None:
            continue
        file, fragment = resolved
        if file is None or not tree.exists(file):
            if not readme:
                out.append(f"{path}:{n}: link {target}: no such file")
            continue
        if fragment and (file == path or file.endswith(".md")):
            names = tree.anchors(file)
            if names is not None and urllib.parse.unquote(fragment) not in names:
                out.append(f"{path}:{n}: link {target}: no heading '#{fragment}' in {os.path.basename(file)}")
    return out


def readme_findings(directory, tree, docs):
    """The README check of one switched-on docs directory."""
    readme = f"{directory}/README.md"
    if readme not in tree.texts:
        return [f"{directory}: no README.md"]
    out, listed = [], set()
    for n, target in links(docs[readme]):
        resolved = resolve(readme, target)
        if resolved is None:
            continue
        file = resolved[0]
        if file is None or not tree.exists(file):
            out.append(f"{readme}:{n}: entry {target} does not exist")
        elif file:
            listed.add(file)
    inside = [p for p in tree.texts if os.path.dirname(p) == directory and p != readme]
    subdirs = {p[len(directory) + 1:].split("/")[0] for p in tree.texts
               if p.startswith(directory + "/") and "/" in p[len(directory) + 1:]}
    for name in sorted({os.path.basename(p) for p in inside} | subdirs):
        full = f"{directory}/{name}"
        if full in listed or (name in subdirs and any(f.startswith(full + "/") for f in listed)):
            continue
        out.append(f"{readme}: {name} not listed")
    return out


def crates_line(text):
    """[(line number, text after `Crates:`)] of the `Crates:` line among the header lines (the first block after the
    title, if it starts with a header key) and of its continuation lines (after a line ending in `,`); None without
    one."""
    lines = text.splitlines()
    i = 0
    while i < len(lines) and (not lines[i].strip() or lines[i].startswith("#")):
        i += 1  # the title and the blank lines after it
    block = []
    while i < len(lines) and lines[i].strip():
        block.append((i + 1, lines[i]))
        i += 1
    if not block or not HEADER_KEY.match(block[0][1]):
        block = []
    start = next((k for k, (_, line) in enumerate(block) if line.startswith("Crates:")), None)
    if start is None:
        return None
    parts = [(block[start][0], block[start][1][len("Crates:"):])]
    k = start
    while parts[-1][1].rstrip().endswith(",") and k + 1 < len(block):
        k += 1
        parts.append(block[k])
    return parts


def crates_named(text):
    """The crate names the `Crates:` line of TEXT lists in backticks (none for `every crate of the workspace` or
    without the line)."""
    items = (item.strip() for _, part in crates_line(text) or [] for item in part.split(","))
    return [m.group(1) for m in map(CRATE_NAME.match, items) if m]


def crates_findings(path, text, known):
    """The `Crates:` line (crates_line): backticked names of KNOWN crates, or `every crate of the workspace`; a line
    without any item (`Crates:`, `Crates: ,`) is no list."""
    parts = crates_line(text)
    if parts is None:
        return [f"{path}: no Crates: line"]
    if len(parts) == 1 and parts[0][1].strip() == EVERY_CRATE:
        return []
    out, items = [], 0
    for n, part in parts:
        for item in (s.strip() for s in part.split(",")):
            if not item:
                continue
            items += 1
            m = CRATE_NAME.match(item)
            if not m:
                return out + [f"{path}:{n}: Crates: expected backticked crate names"]
            if m.group(1) not in known:
                out.append(f"{path}:{n}: Crates: unknown crate {m.group(1)}")
    return out if items else [f"{path}:{parts[0][0]}: Crates: expected backticked crate names"]


def symbol_candidates(doc):
    """[(line, name)] of the code names among the single-backtick spans: CamelCase, `name()`, `Name<...>` and `a::b`
    paths; NAME without `()` and the generic argument list."""
    out = []
    for n, _, text in doc.spans:
        shaped = CAMEL.match(text) or CALL.match(text) or PATH.match(text) or GENERIC.match(text)
        if shaped and ("<" not in text or generic_ok(text)):
            out.append((n, strip_suffix(text)))
    return out


def generic_ok(text):
    """True when the `<` of TEXT's first generic argument list closes at its last character."""
    depth, start = 0, text.index("<")
    for i, c in enumerate(text[start:], start):
        depth += {"<": 1, ">": -1}.get(c, 0)
        if depth == 0:
            return i == len(text) - 1
    return False


def strip_suffix(text):
    if text.endswith("()"):
        return text[:-2]
    return text[:text.index("<")] if "<" in text else text


def resolves(name, words, external):
    """A name exists: its identifier (for a path: its last segment and the one before it) occurs in the code WORDS; a
    path rooted in std, core, alloc or an external package (EXTERNAL, `-` as `_`) is exempt."""
    segments = name.split("::")
    if len(segments) > 1 and (segments[0] in EXTERNAL_ROOTS or segments[0] in external):
        return True
    return all(s in words for s in segments[-2:])


def parse_misses(text, where="docs-symbols.toml"):
    """{file: set of names} of [misses]; ValueError (one line) when it is no valid list."""
    try:
        cfg = tomllib.loads(text)
    except tomllib.TOMLDecodeError as e:
        raise ValueError(f"{where}: not TOML: {e}") from e
    misses = cfg.get("misses", {})
    if not isinstance(misses, dict) or not all(isinstance(v, list) and all(isinstance(x, str) for x in v)
                                               for v in misses.values()):
        raise ValueError(f"{where}: [misses] must map a file to a list of names")
    return {f: set(v) for f, v in misses.items()}


def symbol_findings(docs, words, external, local, base=None):
    """The symbol check over DOCS ({path: Doc} of the files under specs/architecture/): misses not in the list LOCAL,
    and the list's own rules: only shrinks against BASE (None: no comparison), no
    entry that resolves or no longer occurs in its file. A listed miss passes only when the base lists it too."""
    out, seen = [], {}
    for path in sorted(docs):
        names = seen[path] = set()
        allowed = local.get(path, set()) & (base.get(path, set()) if base is not None else local.get(path, set()))
        for n, name in symbol_candidates(docs[path]):
            names.add(name)
            if not resolves(name, words, external) and name not in allowed:
                out.append(f"{path}:{n}: `{name}` not found in the code")
    for path in sorted(local):
        for name in sorted(local[path]):
            if base is not None and name not in base.get(path, set()):
                out.append(f"docs-symbols.toml: {path}: {name} added (the list of misses only shrinks)")
            elif name not in seen.get(path, set()):
                out.append(f"docs-symbols.toml: {path}: {name} no longer in the file; remove it")
            elif resolves(name, words, external):
                out.append(f"docs-symbols.toml: {path}: {name} resolves now; remove it")
    return out


def all_misses(docs, words, external):
    """{path: sorted names} of every unresolved candidate (the input of a fresh [misses] list)."""
    out = {}
    for path in sorted(docs):
        names = sorted({name for _, name in symbol_candidates(docs[path]) if not resolves(name, words, external)})
        if names:
            out[path] = names
    return out


def format_misses(misses):
    """docs-symbols.toml with MISSES ({path: names}), one name per line (so a removal deletes lines)."""
    lines = ["# Known symbol misses of specs/architecture/ (tools/gate/docs.py): code names in backticks",
             "# that no Rust file of crates/ has. The list only shrinks: an entry added since the base fails, and an entry",
             "# that resolves or no longer occurs in its file fails until it is removed. Removing entries needs no approval.",
             "[misses]"]
    for path in sorted(misses):
        lines.append(f'"{path}" = [')
        lines += [f'    "{name}",' for name in sorted(misses[path])]
        lines.append("]")
    return "\n".join(lines) + "\n"


def external_packages(cargo_lock):
    """The package names of Cargo.lock that are no workspace crate (a workspace crate has no `source`), `-` as `_`."""
    try:
        packages = tomllib.loads(cargo_lock or "").get("package", [])
    except tomllib.TOMLDecodeError:
        return set()
    return {p["name"].replace("-", "_") for p in packages if "source" in p}


def known_crates(layers_text):
    try:
        return set(tomllib.loads(layers_text or "").get("allowed", {}))
    except tomllib.TOMLDecodeError:
        return set()


@dataclasses.dataclass
class Result:
    findings: list
    warnings: list


def check(tree, switch, words, external, crates, local, base=None):
    """All checks over TREE (Tree) with SWITCH; WORDS: the code identifiers of crates/**/*.rs; EXTERNAL:
    external_packages; CRATES: the crate names of layers.toml; LOCAL, BASE: the lists of misses (parse_misses)."""
    docs = {p: parse(t) for p, t in sorted(tree.texts.items())}
    findings, warnings = section_findings(tree.texts, switch.sections), []
    readmes = {f"{d}/README.md" for d in docs_dirs(tree.texts) if switch.on(f"{d}/README.md")}
    for directory in docs_dirs(tree.texts):
        if switch.on(f"{directory}/README.md"):
            findings += readme_findings(directory, tree, docs)
    for path, doc in docs.items():
        findings += diagram_findings(path, doc)
        if matches_any(path, LINK_GLOBS) or switch.on(path):
            findings += link_findings(path, doc, tree, readme=path in readmes)
        if not switch.on(path):
            continue
        if matches_any(path, CRATES_GLOBS) and os.path.basename(path) != "README.md":
            findings += crates_findings(path, tree.texts[path], crates)
        count = len(tree.texts[path].splitlines())
        if count > MAX_LINES:
            warnings.append(f"warning {path}: {count} lines (split above about {MAX_LINES})")
    findings += example_findings(tree, included_docs(tree.read(DOCTESTS_LIB)))
    symbols = {p: d for p, d in docs.items() if matches_any(p, SYMBOL_GLOBS)}
    findings += symbol_findings(symbols, words, external, local, base)
    return Result(findings, warnings)


# ---------------------------------------------------------------- reading a repository

def git(root, *args):
    return subprocess.run(["git", *args], cwd=root, capture_output=True, text=True, errors="surrogateescape",
                          check=True).stdout


def show(root, ref, path):
    """Text of PATH at REF, None when REF or the file does not exist."""
    r = subprocess.run(["git", "cat-file", "blob", f"{ref}:{path}"], cwd=root, capture_output=True, text=True,
                       errors="surrogateescape")
    return r.stdout if r.returncode == 0 else None


def worktree_paths(root):
    """The files of the worktree: tracked (as on disk) and untracked, not ignored; deleted ones left out."""
    listed = git(root, "ls-files", "-z", "--cached", "--others", "--exclude-standard").split("\0")
    return sorted({p for p in listed if p and os.path.isfile(os.path.join(root, p))})


def read(root, path):
    try:
        with open(os.path.join(root, path), encoding="utf-8", errors="replace") as f:
            return f.read()
    except OSError:
        return None


def docs_check(root, base):
    """The docs checks: (ok, detail, log text). BASE: the ref the list of misses only shrinks against (None, or a base
    without a list: no shrink comparison)."""
    paths = worktree_paths(root)
    texts = {p: read(root, p) for p in paths if is_docs_file(p)}
    tree = Tree(paths, texts, lambda p: read(root, p) if p in tree.paths else None)
    switch = Switch(read(root, VALE_INI) if VALE_INI in tree.paths else None)
    words = rust_words({p: read(root, p) for p in paths if matches_any(p, ["crates/**/*.rs"])})
    try:
        local = parse_misses(read(root, SYMBOLS_FILE) or "") if SYMBOLS_FILE in tree.paths else {}
        at_base = show(root, base, SYMBOLS_FILE) if base else None
        base_misses = parse_misses(at_base, f"docs-symbols.toml at {base[:12]}") if at_base is not None else None
    except ValueError as e:
        return False, str(e), str(e)
    result = check(tree, switch, words, external_packages(read(root, CARGO_LOCK)), known_crates(read(root, LAYERS)),
                   local, base_misses)
    return summary(result)


def summary(result):
    f, w = result.findings, result.warnings
    text = "\n".join([*f, *w]) or "no finding"
    if f:
        return False, f"{len(f)} finding{'s' if len(f) != 1 else ''}: {f[0]} (log: {LOG})", text
    return True, f"{len(w)} warning{'s' if len(w) != 1 else ''} (log: {LOG})" if w else "", text


# ---------------------------------------------------------------- statement 9: the API docs build
# `cargo doc --no-deps` of the model API crates (crate-groups.toml [groups.model-api]) on the pinned stable toolchain, with
# exactly these lints denied; other rustdoc lints stay warnings. --keep-going: one run reports all findings.
DOCS_LINTS = ("missing_docs", "rustdoc::broken_intra_doc_links")
DOCS_LOG = "target/gate-logs/09-docs.log"


def doc_build_argv(crates):
    return ["cargo", "doc", "--no-deps", "--keep-going", "--message-format=json", *[a for c in crates for a in ("-p", c)]]


def doc_build_env(environ):
    """RUSTDOCFLAGS denies DOCS_LINTS (and nothing else, no -D warnings); no RUSTC_BOOTSTRAP, so no unstable rustdoc
    feature can slip in."""
    env = {k: v for k, v in environ.items() if k != "RUSTC_BOOTSTRAP"}
    env["RUSTDOCFLAGS"] = " ".join(f"-D {lint}" for lint in DOCS_LINTS)
    return env


def doc_findings(output):
    """(findings, rendered) from cargo's --message-format=json OUTPUT: findings are the distinct error diagnostics as
    (file, line, name, message), name the lint (missing_docs, rustdoc::...) or `error[E....]`/`error` for a compile
    error; summary lines without a place ("aborting due to ...") are no findings. RENDERED: rustc's text of every
    diagnostic, warnings included, for the log."""
    findings, rendered = [], []
    for raw in output.splitlines():
        try:
            msg = json.loads(raw)
        except ValueError:
            continue
        if not isinstance(msg, dict) or msg.get("reason") != "compiler-message":
            continue
        d = msg["message"]
        rendered.append(d.get("rendered") or d["message"])
        spans = [s for s in d.get("spans", []) if s.get("is_primary")] or d.get("spans", [])
        if d.get("level") != "error" or not spans:
            continue
        code = (d.get("code") or {}).get("code")
        name = (f"error[{code}]" if re.fullmatch(r"E\d{4}", code) else code) if code else "error"
        # an included README is reported as `<crate>/src/../README.md`
        finding = (os.path.normpath(spans[0]["file_name"]), spans[0]["line_start"], name, d["message"])
        if finding not in findings:
            findings.append(finding)
    return findings, rendered


def doc_build_check(root, environ=None):
    """(ok, detail, log text). The detail is the count and the first finding as `<file>:<line>: <lint or error>:
    <message>`; an unusable crate-groups.toml fails without a cargo call."""
    try:
        crates = crate_groups.model_api(crate_groups.read(root), crate_groups.workspace_members(root))
    except crate_groups.GroupsError as e:
        return False, str(e), str(e)
    argv = doc_build_argv(crates)
    r = subprocess.run(argv, cwd=root, capture_output=True, text=True, errors="replace",
                       env=doc_build_env(os.environ if environ is None else environ))
    findings, rendered = doc_findings(r.stdout)
    log = "\n".join([f"$ RUSTDOCFLAGS='{doc_build_env({})['RUSTDOCFLAGS']}' {shlex.join(argv)}", *rendered, r.stderr])
    if findings:
        (file, line, name, message), n = findings[0], len(findings)
        return False, f"{n} finding{'s' if n > 1 else ''}: {file}:{line}: {name}: {message} (log: {DOCS_LOG})", log
    if r.returncode != 0:
        lines = [x for x in r.stderr.splitlines() if x.strip()]
        return False, f"{lines[-1].strip() if lines else f'exit {r.returncode}'} (log: {DOCS_LOG})", log
    return True, "", log


# ---------------------------------------------------------------- statement 12: Vale
# Vale with the settings of .vale.ini over the switched-on docs files, every alert a failure. The env image holds the pinned
# binary, the Google package and the en_US Hunspell dictionary (env/versions.toml, env/Containerfile); the statement
# assembles StylesPath from them and styles/.
VALE_BIN = "vale"
VALE_HOME = "/opt/vale"  # in the env image: styles/Google/ (the package), dictionaries/en_US.{dic,aff}
VALE_STYLES = "target/vale/styles"  # the StylesPath of .vale.ini, assembled by the statement
VALE_RUN_INI = "target/vale/run.ini"  # the settings Vale runs with
VALE_LOG = "target/gate-logs/12-style.log"
VALE_TIMEOUT = 600  # seconds; about a minute over every switched-on file
REBUILD = "rebuild the env image (./x env)"
ALERT = re.compile(r"^(.+?):(\d+):(\d+):([\w.]+):(.*)$")  # Vale's --output=line
RULE_PARAM = re.compile(r"\[[^\]]*\]\Z")  # the `[dictionaries]` of `Vale.Spelling[dictionaries]`


def vale_files(root):
    """The switched-on docs files of the worktree ROOT, sorted."""
    paths = worktree_paths(root)
    switch = Switch(read(root, VALE_INI) if VALE_INI in paths else None)
    return [p for p in paths if is_docs_file(p) and switch.on(p)]


def run_config(local, styles):
    """The settings Vale runs with: the .vale.ini text LOCAL (or None) with StylesPath STYLES and every alert shown."""
    top, sections = ini_parse(local) or ([], [])
    lines = [f"StylesPath = {styles}", "MinAlertLevel = suggestion",
             *(f"{k} = {v}" for k, v in top if k not in ("StylesPath", "MinAlertLevel"))]
    for s in sections:
        lines += ["", f"[{s.label}]", *(f"{k} = {v}" for k, v in s.keys)]
    return "\n".join(lines) + "\n"


def vale_missing(binary, home):
    """The one-line error for a missing part of the Vale installation, or None."""
    if not shutil.which(binary):
        return f"vale: binary missing; {REBUILD}"
    if not os.path.isdir(os.path.join(home, "styles/Google")):
        return f"vale: Google style package missing; {REBUILD}"
    if not all(os.path.isfile(os.path.join(home, f"dictionaries/en_US.{x}")) for x in ("dic", "aff")):
        return f"vale: en_US dictionary missing; {REBUILD}"
    return None


def assemble_styles(root, home, styles):
    """STYLES, emptied first: the Google package of HOME, the repository's styles/ (the Sim rules, the project
    vocabulary) and HOME's en_US dictionary in config/dictionaries/, where Vale.Spelling finds it."""
    shutil.rmtree(styles, ignore_errors=True)
    shutil.copytree(os.path.join(home, "styles/Google"), os.path.join(styles, "Google"))
    if os.path.isdir(os.path.join(root, "styles")):
        shutil.copytree(os.path.join(root, "styles"), styles, dirs_exist_ok=True)
    os.makedirs(os.path.join(styles, "config/dictionaries"), exist_ok=True)
    for ext in ("dic", "aff"):
        shutil.copyfile(os.path.join(home, f"dictionaries/en_US.{ext}"),
                        os.path.join(styles, f"config/dictionaries/en_US.{ext}"))


def unknown_rules(text, styles):
    """One line per `Style.Rule` key (a key with a dot, `[param]` suffix allowed) of the .vale.ini TEXT that names no
    rule file of the assembled STYLES directory and is not Vale.Spelling: Vale would ignore such a key silently."""
    known = {"Vale.Spelling"}
    for style in sorted(os.listdir(styles)):
        if style != "config" and os.path.isdir(os.path.join(styles, style)):
            known |= {f"{style}.{os.path.splitext(f)[0]}" for f in os.listdir(os.path.join(styles, style))
                      if f.endswith((".yml", ".yaml"))}
    top, sections = ini_parse(text) or ([], [])
    out = []
    for where, keys in [("", top), *((f" [{s.label}]", s.keys) for s in sections)]:
        for key, _ in keys:
            if "." in key and RULE_PARAM.sub("", key) not in known:
                out.append(f"vale: {VALE_INI}{where}: unknown rule {key}")
    return out


def vale_run(root, files, config, binary=VALE_BIN):
    """(alerts, errors): Vale's alert lines over FILES (paths relative to ROOT) with the settings file CONFIG, and
    the lines of anything else it reported (a setting it ignores, a runtime error)."""
    env = {k: v for k, v in os.environ.items() if k not in ("VALE_CONFIG_PATH", "VALE_STYLES_PATH")}
    r = subprocess.run([binary, "--no-global", f"--config={config}", "--output=line", "--minAlertLevel=suggestion",
                        *files], cwd=root, capture_output=True, text=True, errors="replace", env=env,
                       timeout=VALE_TIMEOUT, stdin=subprocess.DEVNULL)
    out = [line for line in r.stdout.splitlines() if line.strip()]
    alerts = [line for line in out if ALERT.match(line)]
    errors = [line.strip() for line in [*r.stderr.splitlines(), *(x for x in out if not ALERT.match(x))] if line.strip()]
    if r.returncode not in (0, 1) and not errors:
        errors = [f"exit {r.returncode}"]
    return alerts, errors


def vale_check(root, files, home=VALE_HOME, binary=VALE_BIN):
    """(ok, detail, log text) of Vale over FILES (vale_files) with the settings of ROOT; any
    alert, anything else Vale reports, a key of .vale.ini that names no rule (unknown_rules) and no file to check fail."""
    if not files:
        line = f"vale: no file to check; {VALE_INI} switches none on"
        return False, line, line
    if missing := vale_missing(binary, home):
        return False, missing, missing
    styles = os.path.join(root, VALE_STYLES)
    assemble_styles(root, home, styles)
    config = os.path.join(root, VALE_RUN_INI)
    local = read(root, VALE_INI) if os.path.isfile(os.path.join(root, VALE_INI)) else None
    if unknown := unknown_rules(local, styles):
        n = len(unknown)
        return False, f"{n} unknown rule{'s' if n != 1 else ''}: {unknown[0]} (log: {VALE_LOG})", "\n".join(unknown)
    with open(config, "w", encoding="utf-8") as f:
        f.write(run_config(local, styles))
    alerts, errors = vale_run(root, files, config, binary)
    lines = [*(f"vale: {e}" for e in errors), *alerts]
    if not lines:
        return True, f"{len(files)} file{'s' if len(files) != 1 else ''}", "no alert"
    counts = [f"{len(alerts)} alert{'s' if len(alerts) != 1 else ''}"]
    if errors:
        counts.append(f"{len(errors)} error{'s' if len(errors) != 1 else ''}")
    return False, f"{', '.join(counts)}: {lines[0]} (log: {VALE_LOG})", "\n".join(lines)
