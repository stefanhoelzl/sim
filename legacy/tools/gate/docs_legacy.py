"""The legacy part of tools/gate/docs.py, the docs checks bound to the legacy tree: the symbol check (code names in
specs/architecture/ against the identifiers of crates/**/*.rs, with the shrink-only list of misses in
docs-symbols.toml), the `Crates:` line check against tools/layers/layers.toml, the rust examples as doctests of the
crate sim-docs-tests, and the API doc build of the model crates (crate-groups.toml [groups.model-api]) with the docs
lints denied. `check` and `docs_check` are the legacy statement 9's docs check: the generic checks of docs.py and these.
The paths are relative to the tree checked (the legacy tree's root)."""
import json, os, pathlib, re, shlex, subprocess, sys, tomllib

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parents[3] / "tools/gate"))  # the generic part
import crate_groups_legacy as crate_groups  # noqa: E402 (this directory)
import docs  # noqa: E402
from docs import info_words, matches_any, parse, read, summary  # noqa: E402
from invariants import rust_split  # noqa: E402

SYMBOLS_FILE = "tools/gate/docs-symbols.toml"
LAYERS = "tools/layers/layers.toml"
CARGO_LOCK = "Cargo.lock"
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
EXTERNAL_ROOTS = ("std", "core", "alloc")  # path roots that are never workspace code
EVERY_CRATE = "every crate of the workspace"
IDENT = r"[A-Za-z_][A-Za-z0-9_]*"
CAMEL = re.compile(r"[A-Z][a-z0-9]+(?:[A-Z][a-z0-9]*)+\Z")
CALL = re.compile(r"[a-z_][a-z0-9_]*\(\)\Z")
PATH = re.compile(rf"{IDENT}(?:::{IDENT})+(?:\(\)|<.*>)?\Z")
GENERIC = re.compile(rf"{IDENT}<.*>\Z")
HEADER_KEY = re.compile(r"(?:Status|Crates|Read first):")
CRATE_NAME = re.compile(r"`([^`]+)`\Z")


def rust_words(texts):
    """The identifiers of the code parts (rust_split: comments and literals removed) of TEXTS ({path: Rust source})."""
    return {w for src in texts.values() for w in re.findall(IDENT, rust_split(src)[0])}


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


def check(tree, switch, words, external, crates, local, base=None):
    """The generic checks of docs.check and the legacy ones over TREE (docs.Tree) with SWITCH; WORDS: the code identifiers
    of crates/**/*.rs; EXTERNAL: external_packages; CRATES: the crate names of layers.toml; LOCAL, BASE: the lists of
    misses (parse_misses)."""
    result = docs.check(tree, switch)
    texts = {p: parse(t) for p, t in sorted(tree.texts.items())}
    for path in texts:
        if switch.on(path) and matches_any(path, CRATES_GLOBS) and os.path.basename(path) != "README.md":
            result.findings += crates_findings(path, tree.texts[path], crates)
    result.findings += example_findings(tree, included_docs(tree.read(DOCTESTS_LIB)))
    symbols = {p: d for p, d in texts.items() if matches_any(p, SYMBOL_GLOBS)}
    result.findings += symbol_findings(symbols, words, external, local, base)
    return result


def show(root, ref, path):
    """Text of PATH at REF, None when REF or the file does not exist."""
    r = subprocess.run(["git", "cat-file", "blob", f"{ref}:{path}"], cwd=root, capture_output=True, text=True,
                       errors="surrogateescape")
    return r.stdout if r.returncode == 0 else None


def docs_check(root, base):
    """The docs checks with the legacy ones: (ok, detail, log text). BASE: the ref the list of misses only shrinks against
    (None, or a base without a list: no shrink comparison)."""
    paths = docs.worktree_paths(root)
    texts = {p: read(root, p) for p in paths if docs.is_docs_file(p)}
    tree = docs.Tree(paths, texts, lambda p: read(root, p) if p in tree.paths else None)
    switch = docs.Switch(read(root, docs.VALE_INI) if docs.VALE_INI in tree.paths else None)
    words = rust_words({p: read(root, p) for p in paths if matches_any(p, ["crates/**/*.rs"])})
    try:
        local = parse_misses(read(root, SYMBOLS_FILE) or "") if SYMBOLS_FILE in tree.paths else {}
        at_base = show(root, base, SYMBOLS_FILE) if base else None
        base_misses = parse_misses(at_base, f"docs-symbols.toml at {base[:12]}") if at_base is not None else None
    except ValueError as e:
        return False, str(e), str(e)
    result = check(tree, switch, words, external_packages(read(root, CARGO_LOCK)), known_crates(read(root, LAYERS)),
                   local, base_misses)
    return summary(result, DOCS_LOG)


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

