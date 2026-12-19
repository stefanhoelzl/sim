# Feature 1: the earlier milestones' design out of specs/planned

Status: planning; the design read's thirteen findings decided by the human (2026-12-19, [Decisions](#decisions)).
Milestone: [dma](README.md). Public API: the design text that lands in the rustdoc of public items, agreed word for
word at the diff read; no code changes but comments that cite docs.

## Goal
The process's milestone end ([process](../../process/README.md#a-milestone)) moves a finished milestone's built
design out of `specs/planned/`. Four milestones finished before that rule and kept their designs there as chains of
feature notes, each overtaking the one before: memory-access (38 notes at the top level, cited by path from 133
tracked files and by bare name from 64 more), exceptions (12, cited from 44), ci (10), and mutants (3). A later note
can contradict an earlier one with no sign in the earlier one: `fast-path.md` states limits in the context, which
`site-layout.md` removed. This feature does for the four what the connections milestone's last commit (53b89502d) did
for it. Done when:
- the four directories are gone from `specs/planned/`, and `specs/planned/README.md` names each at 53b89502d;
- the built design is in `specs/architecture/` where it spans crates and in the crate's rustdoc where it concerns
  one, each statement checked against the code: mechanisms, invariants, and decisions with their reasons, without the
  history, the steps, the reads, the measurements, dates, item IDs, or `file:line`;
- design not built moves to a file of its own in `specs/planned/`, to the DMA concept, or to a backlog line, the
  human approving each backlog edit;
- every citation in code, tests, tools, firmware, and docs points to the new place; evidence (spikes, reports,
  measurements, studies) and history sections ("Changes by the author", "Alternatives rejected") are cited at
  53b89502d; the 24 citations of 7363a2d4d, which isn't on `main`, move to its copy there, caefe55d3;
- each `invariant-not-enforced: <id>` names an entry under "Invariants not enforced by types" in its target, those
  without any entry today (`slot-words`, `m4-refill-fits`) included;
- `specs/architecture/README.md` and `specs/README.md` list the new files;
- the human agrees the new `specs/architecture/` text and the public rustdoc;
- `./x gate` passes.

## Where it goes
The author confirms each row against the notes' content and the code, and asks where one doesn't fit.

| From | To |
|---|---|
| memory-access: views, bus, code tracking, chip type, models, bounds, inline models, code in RAM, the built decisions of `concept.md` (aligned-only targets, read and write naming, `Width` non-exhaustive) | new `specs/architecture/memory.md` |
| memory-access: fast path, site layout, the routines, helper, slow path (its route tests), instant, test CPU | new `specs/architecture/access-site.md`; the route and the frameless helper to `route.md`, the translator's part to `translator.md` |
| memory-access: NOP exit, valgrind discard | `sim-engine`'s rustdoc |
| memory-access: the bench peripherals' shared behavior (C model, firmware, Rust models) | new `specs/architecture/bench-board.md`, with `sigbench`'s bench blocks; the Rust models and machine to `sim-model-bench`'s rustdoc |
| memory-access: membench, its data and workloads, code in RAM's firmware | `benchmarks.md` |
| memory-access: `bench-board.md` and its open points; the open points of `fast-path.md` and `code-tracking.md` | `specs/planned/bench-board.md`; the open points to the backlog |
| memory-access: `bus.md`'s "A second master" | [dma/concept.md](concept.md#the-bus-leaves-the-core) |
| memory-access: `later.md`; `concept.md`'s boards, environments, and machine building | a file of their own in `specs/planned/`, or the backlog lines that name them |
| memory-access: `pipeline.md`, `now.md`, `advance.md`, `dependencies.md`, `model-api.md`, the measurements, studies, and spikes | evidence, cited at 53b89502d |
| exceptions: run interface, stepping version, synchronous and derived exceptions; the README's "Levels and time", "Taking an exception", "Public API", and decisions | new `specs/architecture/exceptions.md`; per-crate parts to the rustdoc |
| exceptions: `irqbench`; the stack-limit vectors | `benchmarks.md`; `isa-vectors.md` |
| exceptions: "Later: NVIC, SysTick, and interrupt lines", "Deferred" | a file of their own in `specs/planned/`, or the soc-boot backlog |
| ci: the README's design, the workflow, the scoped gate, tool modules, speed in CI, cheaper vector tests, the generator | `testing.md`, `benchmarks.md`, `isa-vectors.md`, `tooling-guidelines.md`, and `env/README.md`, by topic; much is there already, so the work is a check |
| mutants: the run on cargo-gamma | `testing.md`'s "Mutation testing", a check |

Each new file keeps to one topic and about 400 lines (writing style, "Structure"). The exceptions decision "the core
owns the bus: it is the only master" and the invariant `space-is-the-core` move as they are; feature 4 reverses them
and its note names them.

## How the author works
One milestone at a time, memory-access first, so that a stop leaves complete milestones. Per milestone: read its file
and notes in feature order, the later note winning; write the target text from the code; move every citation; then
the next. The DMA milestone's own docs move their citations last.

**Tests:** this feature edits citation text in comments of tests the author didn't write, the human's exception to
AGENTS.md rule 3 for it alone: no assertion changes, no change of the lines of a file under `tests/compile/` (its
`.stderr` holds line numbers), and in an `expected.txt` only citation text. The diff read checks each such edit.

## Tests that decide "done"
- `./x gate`: the link check and Vale on Markdown, rustdoc with warnings denied on intra-doc links.
- A search outside `legacy/` finds no citation of the four directories but at a commit: by path
  (`specs/planned/<milestone>` and `planned/<milestone>`), and by every moved note's basename, each match read with
  its next line so that a wrapped "at <sha>" counts.
- Every `invariant-not-enforced: <id>` in the code has its entry, compared id by id.
- The diff read checks each moved statement against the code at the place it names, every code name in backticks in
  `specs/architecture/` against the code (writing style, "Code names"), and each edit in a test.

## Risks
- A statement true in its note and false in the code moves unnoticed; the diff read's check against the code is the
  backstop.
- A path in a comment isn't link-checked; the basename search is the check, and one cited in unusual words can slip.
- The size: about 63 notes and some 240 citing files.

## What it deletes
`specs/planned/memory-access/`, `exceptions/`, `ci/`, and `mutants/`; their entries in `specs/planned/README.md`
become lines naming 53b89502d, as the finished milestones before them have.

## Decisions
The human's, 2026-12-19, from the design read.
- Evidence and history cited at 53b89502d, and 7363a2d4d's citations moved to caefe55d3. Why: `/ship` rewrites
  branch commits, so only a commit on `main` stays reachable.
- Citation text in tests' comments and `expected.txt` is edited by this feature's author, as an exception to rule 3
  for this feature alone. Why: the citations point into files that leave; the diff read checks each edit.
- Design text in the rustdoc of public items is public API, agreed at the diff read. Why: a peripheral author reads
  it.
- The new files: `memory.md`, `access-site.md`, `exceptions.md`, and `bench-board.md`, which holds every bench
  peripheral of the bench machine, `membench`'s and `sigbench`'s, by topic beside `benchmarks.md` (the human,
  2026-12-19). Why: one topic per file under about 400 lines, and the bench board spans C, firmware, and Rust.
