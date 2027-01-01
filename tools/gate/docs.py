# /// script
# requires-python = ">=3.13"
# ///
"""`./x docs`: the docs checks over the repository's Markdown files (tracked and untracked, not
ignored): `links`, every relative link names a file or directory that exists and, into a Markdown file, a heading or
HTML anchor in it; and `vale`, Vale with `.vale.ini` as it is, every alert a failure. Each returns (ok, detail, log
text). Standard library only, with Vale's tool module (tools/tool/vale.py)."""
import os, pathlib, re, shutil, subprocess, sys, urllib.parse

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parents[1]))  # tools/, for the package tool
from tool import vale  # noqa: E402
from tool.install import ToolError  # noqa: E402

FENCE = re.compile(r"^ *(`{3,}|~{3,})(.*)$")
ATX = re.compile(r"^ {0,3}#{1,6}[ \t]+(.*?)(?:[ \t]+#+)?[ \t]*$")
HTML_ANCHOR = re.compile(r"<a\s[^>]*?(?:id|name)\s*=\s*[\"']([^\"']+)[\"']", re.I)
INLINE_LINK = re.compile(r"!?\[(?:[^\[\]]|\[[^\[\]]*\])*\]\(\s*(<[^>\n]*>|[^()\s]*(?:\([^()\s]*\)[^()\s]*)*)"
                         r"(?:\s+(?:\"[^\"]*\"|'[^']*'|\([^)]*\)))?\s*\)")
REF_DEF = re.compile(r"^ {0,3}\[[^\]\n]+\]:[ \t]*(<[^>\n]*>|\S+)", re.M)
CODE_SPAN = re.compile(r"(?<!`)(`+)(?!`).*?(?<!`)\1(?!`)", re.S)
SCHEME = re.compile(r"^[A-Za-z][A-Za-z0-9+.-]*:")
VALE_INI = ".vale.ini"
VALE_STYLES = "target/vale/styles"  # the StylesPath of .vale.ini, assembled from Vale's home and styles/
VALE_TIMEOUT = 600  # seconds
ALERT = re.compile(r"^(.+?):(\d+):(\d+):([\w.]+):(.*)$")  # Vale's --output=line
RULE_PARAM = re.compile(r"\[[^\]]*\]\Z")  # the `[dictionaries]` of `Vale.Spelling[dictionaries]`


def markdown_files(root):
    """The Markdown files of the worktree ROOT, sorted."""
    out = subprocess.run(["git", "ls-files", "-z", "--cached", "--others", "--exclude-standard", "--", "*.md"],
                         cwd=root, capture_output=True, text=True, check=True, timeout=60).stdout
    return sorted({p for p in out.split("\0") if p and (pathlib.Path(root, p)).is_file()})


def blank(match):
    return re.sub(r"[^\n]", " ", match.group())


def without_code(text):
    """TEXT with its fenced blocks and HTML comments blanked, line numbers kept."""
    out, fence = [], None
    for line in text.split("\n"):
        m = FENCE.match(line)
        if fence:
            if m and m.group(1)[0] == fence[0] and len(m.group(1)) >= len(fence) and not m.group(2).strip():
                fence = None
            out.append("")
        elif m and not (m.group(1)[0] == "`" and "`" in m.group(2)):
            fence = m.group(1)
            out.append("")
        else:
            out.append(line)
    return re.sub(r"<!--.*?-->", blank, "\n".join(out), flags=re.S)


def anchors(text):
    """GitHub's heading anchors of a Markdown text (lowercase; every character but letters, digits, spaces, `-` and `_`
    removed; spaces as `-`; a repeated one with `-1`, `-2`) and the `id`/`name` of its HTML anchors."""
    seen, out = {}, set()
    for line in without_code(text).split("\n"):
        if m := ATX.match(line):
            heading = re.sub(r"<[^>]+>", "", re.sub(r"!?\[([^\]]*)\]\([^)]*\)", r"\1", m.group(1)))
            base = "".join(c for c in heading.lower() if c.isalnum() or c in " -_").replace(" ", "-")
            out.add(base if base not in seen else f"{base}-{seen[base]}")
            seen[base] = seen.get(base, 0) + 1
        out.update(HTML_ANCHOR.findall(line))
    return out


def links(text):
    """[(line, target)] of the inline links and reference definitions outside code and HTML comments."""
    prose = "".join(CODE_SPAN.sub(blank, part) for part in re.split(r"(\n[ \t]*\n)", without_code(text)))
    found = [(m.start(1), m.group(1)) for rx in (INLINE_LINK, REF_DEF) for m in rx.finditer(prose)]
    return sorted((prose.count("\n", 0, at) + 1, t[1:-1] if t.startswith("<") and t.endswith(">") else t)
                  for at, t in found)


def link_findings(root, path, text, anchor_cache):
    out = []
    for n, target in links(text):
        if not target or SCHEME.match(target):
            continue
        file, _, fragment = target.partition("#")
        file = urllib.parse.unquote(file)
        joined = os.path.normpath(file.lstrip("/") if file.startswith("/") else os.path.join(os.path.dirname(path), file)) \
            if file else path
        if joined == ".." or joined.startswith("../") or not os.path.exists(os.path.join(root, joined)):
            out.append(f"{path}:{n}: link {target}: no such file")
        elif fragment and joined.endswith(".md"):
            if joined not in anchor_cache:
                anchor_cache[joined] = anchors(pathlib.Path(root, joined).read_text(errors="replace"))
            if urllib.parse.unquote(fragment) not in anchor_cache[joined]:
                out.append(f"{path}:{n}: link {target}: no heading '#{fragment}' in {os.path.basename(joined)}")
    return out


def links_check(root):
    files, cache = markdown_files(root), {}
    findings = [f for p in files for f in link_findings(root, p, pathlib.Path(root, p).read_text(errors="replace"), cache)]
    if findings:
        return False, f"{len(findings)} broken links: {findings[0]}", "\n".join(findings)
    return True, f"{len(files)} files", "no finding"


def unknown_rules(text, styles):
    """A line per `Style.Rule` key of the .vale.ini TEXT that names no rule of the STYLES directory and is not
    Vale.Spelling: Vale would ignore such a key silently."""
    known = {"Vale.Spelling"} | {f"{d.name}.{f.stem}" for d in pathlib.Path(styles).iterdir() if d.is_dir()
                                 for f in d.iterdir() if f.suffix in (".yml", ".yaml")}
    keys = [line.split("=", 1)[0].strip() for line in text.splitlines() if "=" in line and not line.lstrip().startswith(("#", ";"))]
    return [f"{VALE_INI}: unknown rule {k}" for k in keys if "." in k and RULE_PARAM.sub("", k) not in known]


def expand_braces(pattern):
    """The globs of a Vale section pattern with `{a,b}` alternatives, nested ones too."""
    m = re.search(r"\{([^{}]*)\}", pattern)
    return [g for alt in m.group(1).split(",") for g in expand_braces(pattern[:m.start()] + alt + pattern[m.end():])] \
        if m else [pattern]


def glob_regex(glob, doublestar):
    """A glob (no braces) as Vale reads it: with DOUBLESTAR (the section holds `**`) `*` and `?` stay inside one path
    component and `**/` spans any number; else `*` and `?` match `/` too. `[...]` classes (`!` negates) in both."""
    star, one, sep = ("[^/]*", "[^/]", "/") if doublestar else (".*", ".", "")
    out, i = "", 0
    while i < len(glob):
        if doublestar and glob.startswith("**/", i):
            out, i = out + "(?:.*/)?", i + 3
        elif doublestar and glob.startswith("**", i):
            out, i = out + ".*", i + 2
        elif glob[i] in "*?":
            out, i = out + (star if glob[i] == "*" else one), i + 1
        elif glob[i] == "[" and "]" in glob[i + 2:]:
            end = glob.index("]", i + 2)
            body = glob[i + 1:end]
            out, i = out + "[" + ("^" + body[1:] + sep if body.startswith("!") else body) + "]", end + 1
        else:
            out, i = out + re.escape(glob[i]), i + 1
    return re.compile(out + r"\Z", re.S)


def styled(text, files):
    """The FILES that a section of the .vale.ini TEXT with a non-empty BasedOnStyles matches: those Vale checks."""
    sections, label = {}, None
    for line in (raw.strip() for raw in text.splitlines()):
        if line.startswith("[") and line.endswith("]"):
            label = line[1:-1].strip()
        elif label and "=" in line and line.split("=", 1)[0].strip() == "BasedOnStyles":
            sections[label] = bool(line.split("=", 1)[1].strip(" ,"))
    on = [rx for label, styles in sections.items() if styles
          for rx in ([re.compile(".*")] if label == "*" else
                     [glob_regex(g, "**" in label) for g in expand_braces(label)])]
    return [f for f in files if any(rx.match(f) for rx in on)]


def vale_check(root):
    """Vale with ROOT's .vale.ini over every Markdown file (markdown_files); the sections of .vale.ini decide what it
    checks in each. StylesPath is assembled first: the Google package and the en_US dictionary of Vale's home, and
    ROOT's styles/."""
    try:
        home, binary = vale.home(), vale.path()
    except ToolError as e:
        return False, str(e), ""
    styles = pathlib.Path(root, VALE_STYLES)
    shutil.rmtree(styles, ignore_errors=True)
    shutil.copytree(home / "styles/Google", styles / "Google")
    shutil.copytree(pathlib.Path(root, "styles"), styles, dirs_exist_ok=True)
    (styles / "config/dictionaries").mkdir(parents=True, exist_ok=True)
    for ext in ("dic", "aff"):
        shutil.copyfile(home / f"dictionaries/en_US.{ext}", styles / f"config/dictionaries/en_US.{ext}")
    if unknown := unknown_rules(pathlib.Path(root, VALE_INI).read_text(), styles):
        return False, unknown[0], "\n".join(unknown)
    env = {k: v for k, v in os.environ.items() if k not in ("VALE_CONFIG_PATH", "VALE_STYLES_PATH")}
    files = markdown_files(root)
    if not (checked := styled(pathlib.Path(root, VALE_INI).read_text(), files)):
        return False, f"vale: {VALE_INI} switches no style on for any of the {len(files)} Markdown files", ""
    r = subprocess.run([str(binary), "--no-global", f"--config={VALE_INI}", "--output=line", "--minAlertLevel=suggestion",
                        *files], cwd=root, capture_output=True, text=True, errors="replace", env=env, timeout=VALE_TIMEOUT,
                       stdin=subprocess.DEVNULL)
    lines = [line for line in (r.stdout + r.stderr).splitlines() if line.strip()]
    if lines or r.returncode:
        alerts = sum(bool(ALERT.match(line)) for line in lines)
        first = lines[0] if lines else f"exit {r.returncode}"
        return False, f"{alerts} alerts: {first}", "\n".join(lines)
    return True, f"{len(checked)} of {len(files)} files styled", "no alert"


if __name__ == "__main__":
    ROOT, failed = pathlib.Path(__file__).resolve().parents[2], False
    for name, check in (("links", links_check), ("vale", vale_check)):
        ok, detail, text = check(ROOT)
        failed |= not ok
        print(f"{name}: {'pass' if ok else 'FAIL'}: {detail}" + ("" if ok else f"\n{text}"), flush=True)
    sys.exit(1 if failed else 0)
