"""The legacy part of tools/gate/invariants.py, finding 7 of gate statement 7 (ports.md "Guarantees"): in a tree with
`crates/sim-periph`, a model crate of MODEL_BAN_CRATES whose `clippy.toml` (missing, or not TOML) does not ban, in
`disallowed-methods`, exactly the `fn` items of `pub trait ModelDef` in MODEL_TRAIT, in trait order, as
`sim_periph::model::ModelDef::<fn>` (`model_ban_findings`). `check` is the legacy statement's scan: the scanner of
invariants.py and this ban."""
import pathlib, re, sys, tomllib

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parents[3] / "tools/gate"))  # the generic part
import invariants  # noqa: E402
from invariants import line_of, product_units, scan, summary  # noqa: E402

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


def check(root):
    """(ok, one line, log text) of the scanner and the model trait's ban (finding 7) on the tree at ROOT."""
    texts, docs, features = invariants.inputs(root)
    result = scan(product_units(texts, features), docs)
    ban = model_ban_inputs(root)
    if ban is not None:
        result.findings = sorted(result.findings + model_ban_findings(*ban), key=finding_key)
    ok, detail = summary(result)
    return ok, detail, "\n".join(result.findings) or detail
