# Writing style

How to write every doc in this repository: user docs in `docs/`, design in `specs/architecture/`,
`specs/planned/`, and crate rustdoc, process docs in `specs/process/` and the skills, and requirement specs in
`crates/*/spec/`. The base is the [Google developer documentation style guide](https://developers.google.com/style);
where this file differs, this file wins. Each rule names its check: (V) Vale, (G) another gate check, (R) the
reviewer.

## Core rules
- Describe what is, in the present tense: "The engine compiles the block", not "will compile". (V)
- Name the actor and use the active voice: "The gate rejects the merge", not "The merge is rejected". (R)
- Do not write "we", "I", or "our"; name the code, the tool, or the role. Write "you" only in user docs. (V, R)
- One idea per sentence, one topic per paragraph. (R)
- Use the [glossary](../glossary.md) term for each concept, every time; no synonyms for variety. (R)
- Define a term at its first use or link it to the glossary. In `docs/`, spell out each abbreviation at its first
  use. (V in `docs/`, R)
- Write "for example" and "that is", not "e.g." and "i.e.". (V)
- Use the serial comma: "cores, models, and memories". (V)
- Use American spelling: "behavior", "serialize". (V)
- Write headings in sentence case, without numbers and without end punctuation. (V)
- Put a space between a number and its unit: 25 MHz, 128 KB. (V)
- No emoji. (V)
- Point to another part of a doc with a link to its heading: `[Hybrid](execution.md#background-compilation)`, not
  `tiered-execution.md §2`. Citations of source documents keep their numbers: RM0456 r7 §66.8.11. (V)
- State each fact in one place; link to it from everywhere else. (R)
- Architecture docs, crate rustdoc, process docs, user docs, and requirement texts describe the state on main:
  no dates, no item IDs, no "now", "new", or "no longer". History goes to the decision log in `specs/archive/`.
  (V for dates and item IDs, R)
- No plans in `specs/architecture/` or `docs/`; what is signed off but not built is in `specs/planned/`. (R)

## Kinds of doc
| Kind | Where | Must contain |
|---|---|---|
| User doc | `docs/getting-started/`, `docs/guides/`, `docs/reference/`, `docs/concepts/` | one task, reference subject, or concept per page; steps with executable examples and their output; concepts at user level, linking to the design |
| Design | `specs/architecture/` when it spans crates, the crate's rustdoc when it concerns one crate, `specs/planned/` when it is signed off but not built | the sections of the design template, from easy to complex; a planned design adds a status line, the item ID, the steps, and the user doc text |
| Requirements | `crates/<crate>/spec/<model>/spec.md` | one behavior per requirement in EARS, with its ID, metadata line, and citation |

Process docs (`specs/process/`, skills, and agents) follow the design kind, with roles as the actors. Generated
pages (the CLI reference, the hardware matrix, the layer diagram, and benchmark tables) are never edited by hand;
the gate compares them with their generator's output. (G)

## Structure
- Order a file from easy to complex: the header lines (`Status:` in planned designs only, `Crates:`,
  `Read first:`), one paragraph that says what it is and why, the picture, then concepts, how it works, details
  and edge cases, guarantees, performance, limits, and decisions. Leave out a section with nothing in it. (R)
- A design in `specs/architecture/` names every crate it describes in its `Crates:` line; the "docs unchanged"
  check reads it. (G for the line, R for its content)
- Write one topic per file, about ten minutes of reading. Split a file over about 400 lines; the check warns. (G, R)
- Name a file after its topic, without numbers. (R)
- Every docs directory has a `README.md`: an overview, the reading order, and one line per file.
  `specs/README.md` also has the system overview, the glossary link, and the reading paths. The README check
  confirms that it lists every file and that every entry exists. (G)
- List decisions last, each with its reason in one line: "One thread per machine. Why: determinism by
  construction." (R)
- A renamed heading breaks the links to it; the link check finds them. (G)

## Diagrams
- Draw a diagram wherever a doc shows structure or flow: overviews, data and control flow, state machines, and
  time. No images, and no diagram section where nothing is drawn. (R)
- Draw in a `text` code block, at most 100 columns wide, so that Markdown and rustdoc show it unchanged and
  rustdoc does not run it. (R)
- Use printable ASCII, the box-drawing characters `─ │ ┌ ┐ └ ┘ ├ ┤ ┬ ┴ ┼`, and the arrows `► ◄ ▲ ▼`; no
  other character, so that no symbol renders as an emoji. (G)
- Label each box with its glossary term or code name, and explain every box in the text. (R)

```text
 front-end ──► Builder ──► Block ──► JIT
```

## Code names
- Put code names, commands, and paths in backticks: `Tiering`, `optimize()`, `sim_ir::passes`, `sim-engine`,
  `./x gate fast`. (R)
- The symbol check confirms that every `CamelCase`, `snake_case()`, and `a::b` name in backticks in
  `specs/architecture/` exists in the code; commands, registers, and paths are exempt. Its list of known misses
  only shrinks. (G)
- In rustdoc, link a code name instead: [`Block`]. A broken doc link fails the gate. (G)

## Design in rustdoc
- Design that concerns one crate lives in that crate's rustdoc. The crate-level text is `crates/<crate>/README.md`,
  included with `#![doc = include_str!("../README.md")]`. A module's design is its `//!` comment, or a Markdown
  file next to the module, included the same way. (R)
- Examples in rustdoc are doctests, and the gate runs them. Examples in `specs/planned/` are marked `ignore` or
  `no_run` until the design is built. (G)

## Requirements in EARS
- A requirement states one behavior. Each sentence has one "shall" and one of these forms: (R)
  - Always: "The <model> shall <response>."
  - Event: "When <trigger>, the <model> shall <response>."
  - State: "While <state>, the <model> shall <response>."
  - Unwanted behavior: "If <condition>, then the <model> shall <response>."
  - Option: "Where <feature>, the <model> shall <response>."
- The ID is `<P>-<nnn>-<slug>`, for example `USART-001-register-windows`. The slug is two to four lowercase words,
  fixed when the requirement is created. (R)
- The heading is the ID and a title. Below it, one metadata line: `Status:`, `Conflicts:`, and `Test:`. Then
  the text, then `Cite:` with the document, revision, section, and page. Dates go to the decision log. (R)

## Who checks what
- Vale runs on changed docs as a gate stage, with its settings per directory in `.vale.ini`; every rule it runs
  is an error. A directory joins once it is rewritten.
- The gate also runs the README check, the diagram check, the symbol check, the link check, the doctests, and the
  comparison of generated pages.
- The reviewer checks every rule marked (R), and reads each diagram against its text.
