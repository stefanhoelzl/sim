# Feature 1: the architecture's crate takes its name

Status: drafted (2026-12-23); its design read's twelve findings and the human's two answers folded in
([Changes after the design read](#changes-after-the-design-read), [Decisions](#decisions)). Milestone:
[interrupts](README.md); the words are the concept's ([Who holds what](concept.md#who-holds-what)).

Oracle tests: every test of the tree, changed in names, in the order of its imports, and in comments and messages
alone.

## Goal
The crate of the Armv8-M architecture is `sim-arch-armv8m`, and the words follow it: "architecture" names what the
engine is generic over, `Translate`'s implementor with its value and its state, and "ISA" the instruction set alone.
Nothing behaves otherwise. Done when:
- the package, its directory `crates/sim-arch-armv8m`, and every import carry the name ([rule 1](#the-rules));
- rustdoc, the comments, the messages, and `specs/architecture/` use the two words by [rule 2](#the-rules);
- the identifiers that name the architecture's value say `arch` ([rule 3](#the-rules));
- every test passes: `./x gate --full`;
- no number of `bench/numbers.toml` moves;
- the backlog's three lines carry the name (the human, 2026-12-23).

## Public API
The crate's name, `sim-arch-armv8m` (the human, 2026-12-23). Crate interfaces: the tests' seam `Core::isa` and
`Core::isa_mut` becomes `Core::arch` and `Core::arch_mut` (`crates/sim-engine/src/lib.rs:184`, `:190`).

## The rules
Each rule goes by what a word names, in whatever crate it stands.

1. **The crate's name.** `sim-isa-armv8m` becomes `sim-arch-armv8m` and `sim_isa_armv8m` becomes `sim_arch_armv8m`
   in every tracked text file outside `legacy/` and `specs/planned/`: the manifests, `Cargo.lock`, `gamma.toml`, the
   imports, `FAILED_APPROACHES.md`, `specs/architecture/`, and the backlog's three lines. The directory moves by
   `git mv`. The designs of built milestones keep the name, as text of their time: their `Oracle tests:` lines name a
   path at a commit, and their reports hold measured names. In this milestone's own files the citations of the code
   follow by hand, and the sentences that state the rename stay.
2. **The words**, in rustdoc, in comments, in `reason` strings and messages, in the manifests' descriptions and
   comments, and in `specs/architecture/`. What is encoded and decoded is the ISA: the instructions, their encodings,
   their descriptions (`sim::desc`), the decode tables, and the names "ISA vectors" and "ISA tests". What writes a
   block, holds the state, or answers the engine is the architecture: "an ISA the translator runs" is "an architecture
   the translator runs", "the ISA value" is "the architecture's value", "the ISA crate" is "the architecture's
   crate". "Instruction set", written out for what the engine runs, follows too: the crate's headline is "The Armv8-M
   architecture", with its instruction set as one of its parts. A sentence that means both names both: "An
   architecture describes each instruction of its ISA once" (`specs/architecture/translator.md:8`). Where a sentence
   means the vendor's rules, it names them, Armv8-M or the manual, so that "as the architecture says" can't be read
   as the implementor's code. Four sentences of the human's own text and two names follow as well (the human,
   2026-12-23): "the core ISA" is "the core's architecture" in `AGENTS.md:8` with its copy `specs/README.md:9`, in
   `specs/facts/chip.md:4`, and in `specs/architecture/principles.md:14`; the backlog's `sim-isa-rv` is `sim-arch-rv`
   (`specs/backlog/ideas.md:14`); and the commit scope `isa` is `arch` (`specs/process/README.md:89`).
3. **The identifiers.** `isa` becomes `arch` where it names `Translate`'s implementor or its value: `Core`'s field
   and its two accessors, the parameters and the locals of every crate, the vector generator and the ISA tests among
   them, the tests' helpers (`set_isa`, `isa_with`, `isa_resolving`, `isa_of_ones`, `isa_config`), and the static
   `ISA` of `crates/sim-vectors/src/cases.rs:173`, which becomes `ARCH`: 379 lines, about 293 of them in tests.
   These stay, the instruction set's: `sim::desc::Isa`, the module `desc::isa`, the decoder's field `isa`
   (`crates/sim/src/desc/decode.rs:165`), `sim-macros`' locals and its attribute in both spellings,
   `#[instruction(isa = T)]` and `#[sim::desc::instruction(isa = T)]`, `TestIsa`, `<isa>` of the vector files'
   format, and the test directory `tests/isa`. These stay too: every test's name, a function's or a file's, the file
   `isa-vectors.md`, the legacy crate's name `sim-isa-thumb` in two comments, and every type parameter's letter.

## The script and the commits
`specs/planned/interrupts/rename-arch.py`, run by `uv run --no-project python -I`, applies rules 1 and 3: it moves
what is left in the old directory, applies a fixed list of patterns, each with the paths it holds for and the lines it
skips, and names what follows it: `./x cargo fmt`, since the new names sort otherwise, then a cargo run, which orders
`Cargo.lock`. A second run changes nothing. It leaves the tree with the milestone's directory; a rebase of the `dma`
milestone onto this one, or of this one onto it, runs it again on what the other added
([beside this milestone](README.md#beside-this-milestone)), from the commit that holds it where the tree no longer
does.

The author's commits, which the lead squashes:
1. the script;
2. what the script and its two steps give, and nothing else, with the one expected output that the compiler writes
   anew: the underline of `crates/sim-engine/tests/compile/fail/core_literal.stderr:7`, as wide as its source line;
3. rule 2, the author's edit, sentence by sentence, with this milestone's citations: 209 lines to read in 61 Rust
   files, 75 in 7 files of `specs/architecture/`, the manifests, and the places where "instruction set" is written
   out.

## Tests that decide "done"
- `./x gate --full` on the tip: every check, since the rename reaches every crate.
- **Commit 2 is the script's:** the script and its two steps on commit 1 give commit 2's tree, byte for byte. The
  diff read runs them.
- **Commit 3 holds words alone:** every changed line is a comment's, a `reason`'s, a message's, a manifest's
  description or comment, or a doc's. The report holds the command that lists any other line, and its empty output.
- **No old name is left:** `git grep` for both forms finds it only under `legacy/` and `specs/planned/`.
- **The speed check:** `./x bench` beside the base's file shows no number moved, as in the design read's trial of
  rules 1 and 3, +0.00 % on every benchmark. A number that moves is a finding, not a file to write.
- `cargo doc` with the private items, in the gate: every intra-doc link resolves under the new names.

## Changes of another author's tests
A test changes in four ways, and in no other: a name of rule 1 or rule 3; the order and the wrapping of its imports,
which `cargo fmt` sets; a word of a comment, a `reason`, or a message by rule 2; and the one underline of
`core_literal.stderr`. No value, no assertion, and no test's name changes. The human agrees the rule; commit 2's
reproduction and commit 3's filter show that the diff keeps it, and the diff read reads commit 3.

## Risks
- **Two senses of the word.** `.arch x64` is the assembler's directive for the host, in five crates
  (`crates/sim-engine/src/stubs.rs:59`), and `core::arch` is Rust's; `arch` then also names the guest's architecture
  in the same files. Nothing collides: the design read's trial passed clippy.
- **Rule 2 is judgment.** No pattern tells an instruction set from what the engine runs, so its lines are read one by
  one, and the diff read is their check.
- **The `dma` branch** adds 25 lines under the old words in `crates/`; the script runs again at the rebase, and rule
  2's lines of its prose are an edit by hand.

## Mechanisms added, each with what it replaces
None in the product. The script is the feature's tool, and nothing replaces it.

## What it deletes
The old name, everywhere outside `legacy/` and `specs/planned/`.

## Changes after the design read
The design read's twelve findings (2026-12-23), none large, folded in. Its trial of rules 1 and 3 in a scratch
clone passed `./x check`, the doctests, `cargo doc`, and the docs checks, and moved no number of `./x bench`. From it:
the imports' order and the one `.stderr` underline as changes of their own; the check over the whole tree, by
commits, in place of a reverse map; `specs/planned/` out of rule 1; the rules by what a word names, not by crate;
each identifier's side; the `reason` strings, the messages, the manifests, and "instruction set" written out in rule
2; the rule for a sentence that means both, and for the vendor's rules; the script's steps for a rebase; the counts.

## Decisions
The human's, 2026-12-23:
- **The identifiers follow, rule 3.** Not the crate's name and the words alone, which would leave `Core::isa`
  documented as "the architecture's value". Why: an item's name and its rustdoc say the same word, and the next
  features add their code under it.
- **The texts outside rustdoc and `specs/architecture/` follow too:** the four sentences that say "the core ISA", the
  backlog's `sim-isa-rv`, and the commit scope `isa`. Why: one term everywhere.
