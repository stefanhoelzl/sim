"""The docs checks of gate statements 9 and 12 (the writing guide specs/writing-style.md, the rules marked (G)); the
gate's checks `links`, `readme`, `diagrams`, and `vale` (tools/gate/checks/docs.py) run them.

Statement 9: `docs_check` over the worktree (HEAD plus uncommitted and untracked files), each kind of `KINDS` on its
own or together: links in docs/, specs/, and every Markdown file of the driver-module firmware (hardware/fw/**/*.md,
which join the links, Vale, the diagram check, and the length warning), README indexes, diagram characters, and the
length warning. The legacy tree's checks (the symbol check, the `Crates:` line, the rust examples as doctests, the
model API's doc build) are under legacy/tools/gate/docs_legacy.py.

Statement 12: `vale_files`, `vale_check` run Vale with the settings of `.vale.ini` over the switched-on docs files: a
docs file is switched on when a section matches it with a non-empty `BasedOnStyles`. The README and length checks of
statement 9 follow the switch too. Every docs file matches exactly one section. The check assembles the styles
directory from the native Vale installation of `./x tools` and styles/, and fails on every alert. Sections are read
as Vale reads them (`Section.match`). Standard library only."""
import dataclasses, os, pathlib, re, shutil, subprocess, urllib.parse

VALE_INI = ".vale.ini"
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
MAX_LINES = 400  # a switched-on file over this warns (design "Docs cleanup": the check only warns)
# Diagram characters (guide "Diagrams"): printable ASCII, the box-drawing characters and the arrows.
DIAGRAM_CHARS = frozenset(map(chr, range(0x20, 0x7F))) | frozenset("─│┌┐└┘├┤┬┴┼") | frozenset("►◄▲▼")

FENCE_OPEN = re.compile(r"^( *)(`{3,}|~{3,})(.*)$")  # parse() bounds the indent
LIST_ITEM = re.compile(r"^( *)([-*+]|\d{1,9}[.)])( +|$)")
ATX = re.compile(r"^ {0,3}(#{1,6})(?:[ \t]+(.*?))?(?:[ \t]+#+)?[ \t]*$")
HTML_ANCHOR = re.compile(r"<a\s[^>]*?(?:id|name)\s*=\s*[\"']([^\"']+)[\"']", re.I)
INLINE_LINK = re.compile(r"!?\[(?:[^\[\]]|\[[^\[\]]*\])*\]\(\s*(<[^>\n]*>|[^()\s]*(?:\([^()\s]*\)[^()\s]*)*)"
                         r"(?:\s+(?:\"[^\"]*\"|'[^']*'|\([^)]*\)))?\s*\)")
REF_DEF = re.compile(r"^ {0,3}\[[^\]]+\]:\s*(<[^>]*>|\S+)")
SCHEME = re.compile(r"^[A-Za-z][A-Za-z0-9+.-]*:")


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


@dataclasses.dataclass
class Result:
    findings: list
    warnings: list


# The kinds of findings of `check`, each one check of the gate (tools/gate/checks/docs.py): "links", the link check;
# "readme", the README indexes, the sections of .vale.ini (every docs file in exactly one), and the length warning;
# "diagrams", the characters of the `text` blocks.
KINDS = frozenset({"links", "readme", "diagrams"})


def check(tree, switch, kinds=KINDS):
    """The checks of KINDS (a subset of KINDS) over TREE (Tree) with SWITCH."""
    docs = {p: parse(t) for p, t in sorted(tree.texts.items())}
    findings, warnings = section_findings(tree.texts, switch.sections) if "readme" in kinds else [], []
    readmes = {f"{d}/README.md" for d in docs_dirs(tree.texts) if switch.on(f"{d}/README.md")}
    for directory in docs_dirs(tree.texts):
        if "readme" in kinds and switch.on(f"{directory}/README.md"):
            findings += readme_findings(directory, tree, docs)
    for path, doc in docs.items():
        if "diagrams" in kinds:
            findings += diagram_findings(path, doc)
        if "links" in kinds and (matches_any(path, LINK_GLOBS) or switch.on(path)):
            findings += link_findings(path, doc, tree, readme=path in readmes)
        if "readme" not in kinds or not switch.on(path):
            continue
        count = len(tree.texts[path].splitlines())
        if count > MAX_LINES:
            warnings.append(f"warning {path}: {count} lines (split above about {MAX_LINES})")
    return Result(findings, warnings)


# ---------------------------------------------------------------- reading a repository

def git(root, *args):
    return subprocess.run(["git", *args], cwd=root, capture_output=True, text=True, errors="surrogateescape",
                          check=True).stdout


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


def docs_check(root, kinds=KINDS, log=LOG):
    """The docs checks of KINDS over the worktree ROOT: (ok, detail, log text); the detail names the log file LOG."""
    paths = worktree_paths(root)
    texts = {p: read(root, p) for p in paths if is_docs_file(p)}
    tree = Tree(paths, texts, lambda p: read(root, p) if p in tree.paths else None)
    switch = Switch(read(root, VALE_INI) if VALE_INI in tree.paths else None)
    return summary(check(tree, switch, kinds), log)


def summary(result, log=LOG):
    f, w = result.findings, result.warnings
    text = "\n".join([*f, *w]) or "no finding"
    if f:
        return False, f"{len(f)} finding{'s' if len(f) != 1 else ''}: {f[0]} (log: {log})", text
    return True, f"{len(w)} warning{'s' if len(w) != 1 else ''} (log: {log})" if w else "", text


# Vale with the settings of .vale.ini over the switched-on docs files, every alert a failure. `./x tools` installs the
# pinned binary, the Google package and the en_US Hunspell dictionary (env/versions.toml) below the home directory; the
# check assembles StylesPath from them and styles/.
NATIVE = ".cache/sim-dev"  # below the home directory: what `./x tools` installs (x's CACHE)
VALE_STYLES = "target/vale/styles"  # the StylesPath of .vale.ini, assembled by the check
VALE_RUN_INI = "target/vale/run.ini"  # the settings Vale runs with
VALE_LOG = "target/gate-logs/12-vale.log"  # the log of the gate's check `vale`
VALE_TIMEOUT = 600  # seconds; about a minute over every switched-on file
REBUILD = "install it with ./x tools"
ALERT = re.compile(r"^(.+?):(\d+):(\d+):([\w.]+):(.*)$")  # Vale's --output=line
RULE_PARAM = re.compile(r"\[[^\]]*\]\Z")  # the `[dictionaries]` of `Vale.Spelling[dictionaries]`


def vale_installation():
    """(home, binary) of the Vale `./x tools` installs, below the home directory of this moment: the home holds
    `styles/Google/` (the package) and `dictionaries/en_US.{dic,aff}`."""
    cache = pathlib.Path.home() / NATIVE
    return str(cache / "vale"), str(cache / "bin/vale")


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


def vale_run(root, files, config, binary):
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


def vale_check(root, files, home=None, binary=None):
    """(ok, detail, log text) of Vale over FILES (vale_files) with the settings of ROOT, Vale's home HOME and its
    program BINARY (None: those of vale_installation); any alert, anything else Vale reports, a key of .vale.ini that
    names no rule (unknown_rules) and no file to check fail."""
    native_home, native_binary = vale_installation()
    home, binary = native_home if home is None else home, native_binary if binary is None else binary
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
