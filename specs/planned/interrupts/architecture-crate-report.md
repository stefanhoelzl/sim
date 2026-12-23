# Feature 1: the report

The rename of [architecture-crate.md](architecture-crate.md), on `80d45ac4e`, in the author's three steps, which the
feature's one commit holds: the script; what the script gives, the tree `242ef137c`; and the words by rule 2, with
this report.

## The script
[rename-arch.py](rename-arch.py) moves the directory and applies five patterns:

| Pattern | Paths | Left out |
|---|---|---|
| `sim-isa-armv8m` | every tracked text file | `legacy/`, `specs/planned/` |
| `sim_isa_armv8m` | every tracked text file | `legacy/`, `specs/planned/` |
| `isa`, `isa_mut`, `set_isa`, `isa_with`, `isa_resolving`, `isa_of_ones`, `isa_config`, as whole words | `crates/` | `crates/sim-macros/`, `crates/sim/src/desc/`, `crates/sim-vectors-format/`; in the others `instruction(isa`, `sim-isa-thumb`, `isa-vectors`, and `tests/isa` |
| `static ISA` and `&ISA` | `crates/sim-vectors/src/cases.rs` | |
| `ISA` alone in backticks, the citation of that static | `specs/architecture/isa-vectors.md` | |

The script's tree comes from a checkout of `80d45ac4e` with the script added, in this order. In a fresh clone,
`git add -A && git write-tree` gave `15d2f2f28` with the script as first written, in the author's run and in the diff
read's, and a second run changed nothing; with the sentence that the diff read added to the script's docstring, the
same tree is `242ef137c`:

```sh
uv run --no-project python -I specs/planned/interrupts/rename-arch.py
./x cargo fmt
./x cargo metadata --offline --format-version 1 > /dev/null
TRYBUILD=overwrite ./x cargo test -p sim-engine --test compile
```

## The checks
- **The third step holds words alone.** The filter below prints each file that the feature's commit changes against
  the script's tree in anything but a line comment, a `reason`, the message of an `expect`, a manifest's description
  or comment, or Markdown. Its output is empty over the 71 files changed; on a copy with one call added to a test, it
  printed that file. The step adds one file, this report. `FEATURE` is the feature's commit.

```sh
uv run --no-project python -I - 242ef137c FEATURE <<'PY'
import re, subprocess, sys
git = lambda *a: subprocess.run(["git", *a], check=True, capture_output=True, text=True).stdout
STRING = r'"(?:[^"\\]|\\.)*"'
def code(path, text):
    if path.endswith(".rs"):
        text = re.sub(r"(?m)^\s*//.*\n", "", text)
        return re.sub(rf'(\breason = |\.expect\(){STRING}', r"\1", text, flags=re.S)
    if path.endswith("Cargo.toml"):
        return re.sub(r'(?m)^#.*\n|^description = .*\n', "", text)
    return "" if path.endswith(".md") else text
a, b = sys.argv[1:]
for path in git("diff", "--name-only", "--no-renames", "--diff-filter=M", a, b).split():
    if code(path, git("show", f"{a}:{path}")) != code(path, git("show", f"{b}:{path}")):
        print(path)
PY
```

- **No old name is left:** `git grep -lE 'sim[-_]isa[-_]armv8m' -- ':!legacy' ':!specs/planned'` prints nothing.
- **The speed check:** `./x bench 80d45ac4e` shows +0.00 % in every column of every benchmark; no file written.
- **The gate:** `./x gate --full` on the author's finished tree, after the diff read's two findings:
  `gate pass 346 s, 0 skipped`, 21 checks.

## The words of rule 2
Where the word was a choice, or the sentence means both:

- **"ISA value".** The architecture's value, with its place where the sentence needs it: "the architecture's value of a
  core", "the architecture's value in the core", and "one value of the architecture" for a translator's.
- **The describer.** `sim::desc` keeps "ISA", also where the ISA names its emitter, its effects, its cost class, or its
  facts; so do "what an ISA author writes against" and "turns an ISA's descriptions into decode-table entries". The
  emitter itself writes a block, so it's the architecture's. Four sentences mean both, and name both:
  - `translator.md`, the opening: "An architecture describes each instruction of its ISA once, with the code that
    translates it; the engine knows no instruction. The split keeps one engine for every architecture";
  - `translator.md`, "Descriptions and decoding": "An architecture describes an instruction of its ISA as a struct of
    its decoded arguments";
  - `sim::desc`'s rustdoc: "An architecture describes each instruction of its ISA once";
  - `sim`'s rustdoc: "the language an architecture describes the instructions of its ISA in".
- **The two messages of `sim-macros`** ("takes the ISA", "return the ISA's effects and cost class") stay: they name
  what a description gives, and `#[instruction(isa = I)]` keeps the word. The other reading of the second is the
  architecture's, whose emitter uses both.
- **"What the ISA gives the generator"** (`isa-vectors.md`) stays: the typed fields and the facts are the ISA's. The
  verdict, its third part, is the architecture's, which the heading doesn't say.
- **"This ISA hasn't"**, of the bits of BASEPRI and CONTROL (`sim-vectors`, `plan/tests.rs`), is "this architecture
  hasn't": they are registers. "Bits that mean nothing to this ISA" (`fields.rs`) stays: they are an encoding's.
- **"As the ISA describes it"**, of an UNPREDICTABLE case executed, stays: the description is the ISA's.
- **"As the ISA says"** in the engine is "as the architecture answers": it names what `Translate::execution` returns.
- **The vendor's rules** are named where the text said "the architecture": Armv8-M in `system.rs`, `fields.rs`,
  `unpredictable.rs`, `access.rs`, `models.rs`, `hints.rs`, `reads.rs`, `sim-model-cortex-m`, and the limit in
  `isa-vectors.md`; "the vendor's manual" in `desc/decode.rs`; "the manual's pseudocode" in `testing.md`; and "is the
  one the architecture's manual defines" in the opening of `translator.md`.
- **The crate's headline** is "The Armv8-M architecture (DDI0553 rB.z), Mainline without the Security Extension: its
  instruction set, the T32 instructions with the DSP extension, integer only; its registers, the fields of
  `Armv8mState`; and its exception model". The manifest's description says the same.
- **"A change to an instruction set's translation"** (`testing.md`) is "an architecture's translation": the block code.
- **Six messages of tests** say `Armv8m`, not "the architecture", for example "Armv8m takes the configuration".
  The longer word would make `cargo fmt` wrap the code around two of them, `sim-arch-armv8m`'s `tests/unit/main.rs:109`
  and `sim-engine`'s `tests/unit/clocks.rs:135`, which the rule for another author's tests doesn't allow; the other
  four say the same word for one wording.
- **"Any core ISA"** (`chip.md`, `principles.md`) is "any core's architecture", the agreed words after "any".
- **"RISC-V as a second ISA front end"** (`ideas.md`) keeps "ISA": the human approved the crate's name in it alone.
- **Two first paragraphs of rustdoc**, of `MapReg` and `Core`, are split in two: the longer word took them over the
  limit of clippy's `too_long_first_doc_paragraph`.

The line numbers in [concept.md](concept.md)'s citations follow the lines that commit 3 moved. The note's own citation
of `Core::isa` stays, as it states the rename.

Left over: none.
