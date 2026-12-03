"""Writes mechanical.toml, the mutants a rule chooses. usage: uv run --no-project mechanical.py <crate src directory>

The rule. The files are descriptions/*.rs but mod.rs and tests.rs, then it.rs, translate/flags.rs, and
translate/memory.rs, each in order. An emitter is a function whose signature names `Emitter` or `FlagScope`, or any of it.rs, flags.rs, and memory.rs, and whose
body has a site; a decoder is a function below `#[encoding(..)]` whose body has one. Every 4th emitter and every 14th
decoder, counted over all files from the first, gives the first site of each kind its body has:
  comparison  a conditional jump to its neighbour at the bound (or its opposite), `==` to `!=`, `||` to `&&`
  operator    an x86 operation or a shift to its counterpart, `wrapping_add` to `wrapping_sub`, `<< n` to `<< n+1`
  width       a sign extension to a zero extension and back, a register or access width to its neighbour
  register    the first two register fields (or register names of the encoding) the body uses, exchanged
"""
import pathlib
import re
import sys

EMITTERS, DECODERS = 4, 14
SRC = pathlib.Path(sys.argv[1])
JUMPS = dict(jg="jge", jge="jg", jl="jle", jle="jl", ja="jae", jae="ja", jb="jbe", jbe="jb", je="jne", jne="je",
             jz="jnz", jnz="jz", jo="jno", jno="jo", js="jns", jns="js")
OPS = {"add": "sub", "sub": "add", "and": "or", "or": "and", "xor": "or", "shl": "shr", "shr": "sar", "sar": "shr",
       "adc": "add", "sbb": "sub", "psrld": "pslld", "por": "pand", "pxor": "por", "pand": "por", "pext": "pdep",
       "pdep": "pext", "shlx": "shrx", "shrx": "sarx", "sarx": "shrx"}
WIDTHS = {"movsx": "movzx", "movzx": "movsx", "Rb(": "Rw(", "Rw(": "Rb(", "Width::W8": "Width::W16",
          "Width::W16": "Width::W8", "Width::W32": "Width::W16", "Extend::Zero": "Extend::Sign",
          "Extend::Sign": "Extend::Zero"}
FIELD = re.compile(r"\b(?:self|regs|l|p|e)\.(lo|hi|t2|[dnmatsk])\b")
NAME = re.compile(r"\b(RdLo|RdHi|Rdn|Rdm|Rt2|R[dnmats])\b")


def first(body, pattern, put):
    m = re.search(pattern, body)
    return m and body[:m.start()] + put(m) + body[m.end():]


def exchanged(body, pattern):
    """The body with the first two distinct names `pattern` finds exchanged everywhere it finds them."""
    names = list(dict.fromkeys(m[1] for m in pattern.finditer(body)))[:2]
    if len(names) < 2:
        return None
    other = {names[0]: names[1], names[1]: names[0]}
    return pattern.sub(lambda m: m[0][:m.start(1) - m.start()] + other.get(m[1], m[1]), body)


def mutations(body, decoder):
    words = lambda table: r"(?<![\w:.])(" + "|".join(table) + r")(?= )"
    comparison = first(body, words(JUMPS) + r"|(==)|(\|\|)",
                       lambda m: JUMPS.get(m[0]) or {"==": "!=", "||": "&&"}[m[0]])
    operator = first(body, words(OPS) + r"|(wrapping_add\b)|<< (\d+)",
                     lambda m: OPS.get(m[0]) or ("wrapping_sub" if m[2] else f"<< {int(m[3]) + 1}"))
    width = first(body, r"\b(" + "|".join(map(re.escape, WIDTHS)) + r")(?![\dd])", lambda m: WIDTHS[m[0]])
    register = exchanged(body, NAME if decoder else FIELD)
    found = dict(comparison=comparison, operator=operator, width=width, register=register)
    return {k: v for k, v in found.items() if v and v != body}


def functions(text):
    """(start of the body, its end, name, decoder, emitter) of each function, by its braces' indentation."""
    for m in re.finditer(r"^( *)(?:pub\S* )?(?:const )?fn (\w+)[^{;]*\{\n", text, re.M):
        end = text.find(f"\n{m[1]}}}\n", m.end() - 1)
        before = text[:m.start()].rstrip().rsplit("\n", 1)[-1].strip()
        decoder = before.startswith("#[encoding(")
        yield m.end(), end, m[2], decoder, bool(re.search(r"Emitter|FlagScope", m[0]))


def chunk(old, new):
    """The changed lines of both texts, with as many lines before and after as make the old ones unique."""
    a, b = old.split("\n"), new.split("\n")
    i = next(k for k in range(len(a)) if a[k] != b[k])
    j = next(k for k in range(len(a), 0, -1) if a[k - 1] != b[k - 1])
    while old.count("\n".join(a[i:j])) != 1:
        i, j = i - 1, j + 1
    return "\n".join(a[i:j]), "\n".join(b[i:j])


files = sorted(f for f in (SRC / "descriptions").glob("*.rs") if f.name not in ("mod.rs", "tests.rs"))
files += [SRC / "it.rs", SRC / "translate/flags.rs", SRC / "translate/memory.rs"]
count, out = {True: 0, False: 0}, []
for f in files:
    text = f.read_text()
    name = str(f.relative_to(SRC))
    for start, end, fn, decoder, emitter in functions(text):
        found = mutations(text[start:end], decoder)
        if not found or not (decoder or emitter or "impl Emitter" in text or name == "it.rs"):
            continue
        n, count[decoder] = count[decoder], count[decoder] + 1
        if n % (DECODERS if decoder else EMITTERS):
            continue
        line = text.count("\n", 0, start)
        for kind, body in found.items():
            old, new = chunk(text, text[:start] + body + text[end:])
            out.append(f'[[m]]\nid = "M{len(out) + 1:03}"\nclass = "mechanical-{kind}"\n'
                       f'fault = "{kind} of `{fn}`, line {line}"\nfile = "{name}"\n'
                       f"old = '''\n{old}'''\nnew = '''\n{new}'''\n")
print(f"{count[False]} emitters, {count[True]} decoders, {len(out)} mutants", file=sys.stderr)
head = "# Written by mechanical.py (its rule is in its head); don't edit.\n"
(pathlib.Path(__file__).parent / "mechanical.toml").write_text(head + "".join(out))
