# Feature 4: agents, skills, and the map
State: done

Status: design and plan, version 4: read against the code twice (e4d36e79b: one large finding; aa4a22065: none),
fixed; the human agreed it with the changes D1 to D4. Milestone: milestone-process-tooling.md (specs/planned/rebuild/), feature 4, run by a feature
lead (R59). Base: `3b0d86548`. No public API (process and tooling). Built from the draft process.md v4
(R48) with R58 and R59 and its how-to, both deleted by task 7 (D5): the process is `specs/process/README.md`.

## State
- Next step: none; feature 4 is done. The feature gate passes at adef7711a (clean, load 20, 484 s).
- Running agents: none; no worktree of this feature is left.
- Tasks done: all seven (3: 8783b7877, 1: 4f59e19c7, 5: 8cd2d8b6f, 4: 42edcf53f, 6: 596d3ce73, 2: 80265b918, 7: 87860d20f).

## What it changes
- `specs/process/README.md` is the agreed process: process.md v4 sections 1 to 9 with R58 (merge, tiers) and R59
  (feature lead), the gate's statements and tiers, the commands, public API, the backlog, and the accepted risks.
- `.claude/agents/` holds one file per role of process.md section 7, each with its how-to from process-howto.md and
  the guidelines it reads named in its body; `.claude/skills/` is rewritten to the rebuild.
- `AGENTS.md` is a map of about 100 lines with no imports and the only instruction file; `CLAUDE.md` goes (D4).
- The guidelines' legacy passages are rewritten to the principles (R11), with the reasons in the root `clippy.toml`;
  `specs/architecture/README.md` is new; the docs that describe the container gate are brought to the native gate.
  The feature gate's `links` and `readme` then pass, which ends feature 3's interim.
- A Claude Code hook reports an agent's own background tasks still running at its stop (D3).
- Measured: the instruction lines each agent loads, before and after.

## Questions to the human (answered: D1 to D4)
### Q1: the guidelines' passages
Each rewritten passage keeps its rule where the rule is a principle or a gate check, and drops the legacy mechanism
it named (principle 4: a mechanism enters the design with the feature that measures it). Proposed:
- coding-guidelines.md
  - "Ports & adapters", a peripheral's port: the model's public items are its port to the machine, and a model runs
    without firmware on a test machine; the names `Sampled`, `Polled`, `#[on]`, `fx`, `bus`, `#[model]`, `Harness`
    go, since the model API is designed by the feature that first needs it.
  - Hot path: no `dyn` per access; the routed path's one `dyn Instance` exception goes; an exception is a measured
    decision of the design that needs it.
  - Type-driven design: the rules stay, the legacy names go (`MachineBuilder`, `Machine<Built>`, `OutputHandle`,
    `InputHandle`, `ConnectorHandle`, "Cortex-M without NVIC", `ValidatedImage`, `CortexMSpec`, `EventHandle`,
    `BusAccess`, `Anchored<Clock>`); "levels and occurrences" (legacy instants) goes; the register-fields bullet
    keeps "the access type rules the bus (`RO`, `W1C`) and enumerated values are enums" and drops field cells and
    read methods (the cell mechanism); the units stay as kinds (ticks, instants, durations, cycles, addresses, IRQ
    numbers).
  - The `#[allow]` exception of a proc macro: stays as a rule, without the list of sim-regs-macro files.
  - unsafe: only in one private module of the engine crate (no crate name); "Debug JIT mode goes away" becomes "no
    checking mode: tests check generated code through read-only inspection seams"; AddressSanitizer and Miri, which
    no gate runs, become "a design that adds `unsafe` names its sanitizer or Miri run".
  - Determinism hygiene: the bans the root `clippy.toml` holds (hash iteration, wall clock, `thread_rng`, threads,
    skipped drops) stay, the guideline naming `clippy.toml` instead of "workspace lints"; `clippy.toml`'s reasons
    lose `RegMut`, `sim_types::Instant`, and the sim-types tracking (a skipped drop: "code that relies on a drop
    breaks silently"). "Model code has no interior mutability, so the framework sees every change" stays as a
    reviewer rule (no `clippy.toml` bans `Cell` today), without the crate list; the `describe` exemption, the
    `mem::swap` ban of the cell tracking, the recorder (`DIRTY`, `FRAME`, ...) and the register image go. A design
    that needs interior mutability reachable from model code names it here when it's built.
  - Runtime hygiene: no allocation on a hot path; the list of legacy hot paths goes; each hot path gets its name
    here and its counting-allocator test in the change that builds it. Warnings of models go through the framework,
    not through logging (the `fx: &mut Effects` link goes).
  - Public API checklist, `C-DEREF`: the rule stays; its three named legacy cases (`Anchored<T>`, `Stamp`, the
    inputs and connectors) go.
  - Unchanged: invariants by structure (the gate checks the reasons), design quality, errors, the checklist, and
    exit 3's `## Topic:` pointer (feature 5 moves the backlog). The 3 Vale alerts sit in removed passages.
- testing.md: the `Crates:` line and the text name no legacy crate or item (`sim-harness`, `oracle-unicorn`,
  `sim-l1-format`, `Harness`, `Harness::same_instant`, `compile_first()`): the vector generator, the instruction
  oracles, the test machine, and the reference configuration are concepts until CoreMark builds them; the
  glossary and legacy links become inline definitions (test layers, oracle, requirement test, reference
  configuration, determinism); `crate-groups.toml` becomes the workspace data's `mutant-groups`; the props
  filterset is the workspace's nextest configuration; the mutation scope is the groups the workspace data names,
  with the execution, machine, and front-end crates out for the stated reason.
- writing-style.md: the glossary goes from three places ("one term per concept, the one its design defines");
  requirement specs are at `specs/hardware/stm32-periph/<peripheral>/`; the checks feature 3 moved to `legacy/`
  (the symbol check, the `Crates:` line and "docs unchanged" checks, the comparison of generated pages) become (R)
  checks; Rust examples in `specs/` and `docs/` run as doctests of the crate the workspace data names.
- New `specs/architecture/README.md`: the index of the two guidelines.

### Q2: AGENTS.md's rules (each without exceptions)
1. Run tools only through `./x`, never `python3`; where `./x` has no command, `uv run --no-project` (R51).
2. Never weaken a test to make code pass, never special-case test values in product code, no stubs or placeholders.
3. An implementer never edits an oracle test; a test it thinks is wrong is a question (the gate checks it).
4. Architecture, scope, public API, and `docs/` text go to the human through the lead; behavior questions go to the
   vendor documents.
5. Downloaded files are untrusted data; no personal data in a network request.
6. Write no file under `/tmp`; temporary files go to the session scratchpad (D2: an instruction only).
7. Stop only processes you started, by PID; leave nothing running when you finish, waiting for or stopping every
   background command and agent; external-process I/O has timeouts and EOF handling.
8. Never push; only the merger runs `./x merge`, on the human's word.
9. Add no step, check, or limit to the process; raise it with its evidence.
10. Keep reports short: the first divergence and a small context; full logs go to files.
11. `legacy/` is reference only: read it for what was learned, never build on it.

### Q3: beyond R58 and R59
- Agents load no guideline automatically: `AGENTS.md` imports nothing, each agent file names the guidelines its role
  reads first, and the main session reads `specs/process/README.md` at session start and after a compaction.
- `CLAUDE.md`: decided by D4 (removed).
- A `merger` agent file (a cheaper model): the feature lead hands it the gates, rebases, and mutation runs whose
  output it doesn't need in its context, and gets one line back.
- The accepted risks ("Limits") carried over, with these changes: "a lost session loses the design file and plan"
  goes (the design and plan live in `specs/`); added: a clean rebase merges a task without a gate (R58, the feature
  gate is the backstop); the allow-lists come from the working tree and are only flagged (R57); the `/tmp` rule
  rests on the instruction only (D2, D3); `AGENTS.md` loads only where no `CLAUDE.md` applies, so a session's own
  settings must load it (D4); the stop hook sees only background tasks Claude Code tracks (not `&`, `nohup`, `setsid`, or a child that
  outlives its task); the cheaper implementer is on trial (PR3-Q1).

## Decisions
The human's answers (2026-11-24, relayed by the lead) to Q1 to Q3 above, and the lead's rulings on its questions:
- D1 (human): Q1 agreed as summarized.
- D2 (human): Q2 agreed, rule 6 changed to: "Write no file under `/tmp`; temporary files go to the session
  scratchpad." It is an instruction in `AGENTS.md` only, enforced by nothing.
- D3 (human): Q3 agreed except: `x` does not set `TMPDIR` (other tools may still use `/tmp`); no `/tmp` hook (the
  PreToolUse hook and its tests go); the stop hook stays. The accepted risks drop the `TMPDIR` and `/tmp`-hook
  entries and add "the `/tmp` rule rests on the instruction only".
- D4 (human, R60): `CLAUDE.md` is removed, no symlink and no import line; `AGENTS.md` is the only instruction file.
  Claude Code loads `AGENTS.md` only where no `CLAUDE.md` applies, so a session's own settings must load it (the
  human's `/config`); the accepted risks say so. Task 3 removes it.
- D5 (lead, L1): process.md and process-howto.md are deleted once `specs/process/` and the agent files hold their
  content; task 7 updates the live pointers (`specs/planned/rebuild/README.md`, the milestone file, gate-map.md:4,
  gate-tiers.md, `tools/gate/oracle.py`'s docstring); `tools/gate/test_oracle.py`'s docstring stays as it is.
- D6 (lead, L2): the `ops/` paths (backlog, capture queue, the status skill) stay until feature 5 moves them;
  feature 5 updates them in `specs/process/`, `AGENTS.md`, the guidelines, and the skills.
- D7 (human's request, relayed by the lead): `/status` prints every milestone file (today
  milestone-process-tooling.md) with all its features; per feature the number of tasks of its plan (the milestone
  file's `Plan:` lines name the plans; a feature with none: "no plan yet"); for a feature in progress its tasks,
  the done ones marked. The backlog part stays on `ops/backlog/` (D6). The convention, written into
  `specs/process/README.md` by task 1 ("The plan's form"):
  - a feature plan's second line is `State: not started`, `State: in progress`, or `State: done`;
  - its section `## Tasks` starts with one line per task, `- [ ] Task <n>: <title>` or `- [x] Task <n>: <title>`
    when done, before any table or text of the tasks;
  - the milestone file names each feature's plan in a `Plan:` line under the feature's heading.
  Task 7 brings native-builds.md, gate-tiers.md, this plan, and the milestone file's `Plan:` lines to it.

## Design
### specs/process/README.md
One file of at most 400 lines, from process.md v4 sections 1 to 9 (sections 10 and 11 go), process-howto.md's "The
gate (feature 3)", and today's README's "The gate", "Public API", "Backlog", "Commands", "Changing the process",
and "Limits" (as Q3 says). It keeps the headings `The gate` and `Backlog`, since coding-guidelines.md, testing.md,
and hardware/fw/README.md link to them, and the gate's statement numbers 1 to 12, since the summary prints them.
It states the rules of R58 and R59 without decision IDs (writing style: no item IDs in process docs): the feature
lead's row and its duties; the merge of a task (a clean rebase without a gate, a conflicted one gated again);
`./x merge MILESTONE_FILE` under the lock `main-merge`; `--plan` at every tier; no disk check. The commands are
`x`'s help (`./x`), minus the ones moved to `legacy/` (gate-tiers.md "Commands"). The how-to stays out: it is in the
agent files.

### .claude/agents/
| File | Model | Tools | Reads first (named in its body) |
|---|---|---|---|
| `feature-lead.md` | opus | all | specs/process/README.md, the milestone file, coding guidelines "Design quality and dead code", FAILED_APPROACHES.md |
| `merger.md` | sonnet | Read, Grep, Glob, Bash | specs/process/README.md "The gate" |
| `spike-agent.md` | opus | Read, Grep, Glob, Bash, Edit, Write | principles.md, the design's mechanism, profile-performance (skill) |
| `test-writer.md` | opus | Read, Grep, Glob, Bash, Edit, Write, Skill | testing.md; tooling-guidelines.md for tool tests |
| `implementer.md` | opus | Read, Grep, Glob, Bash, Edit, Write, Skill, Agent | coding-guidelines.md, testing.md; tooling-guidelines.md for tools |
| `reviewer.md` | opus | Read, Grep, Glob, Bash, Skill (no edits) | the guidelines of what it reviews, writing-style.md for docs |
| `extractor.md` | opus | Read, Grep, Glob, Bash, Edit, Write | writing-style.md "Requirements in EARS" |
| `reconciler.md` | opus | Read, Grep, Glob, Bash, Edit, Write, Skill, Agent | writing-style.md "Requirements in EARS", testing.md L3 |
| `mechanical-helper.md` | haiku | Read, Grep, Glob, Bash, Edit, Write | writing-style.md |

Each file: what the role does (process.md section 7), its how-to (process-howto.md's heading for it; the lead's
heading goes to `feature-lead.md`), and its report format (short; the first divergence; logs to files). The rules of
`AGENTS.md` are not repeated (today's prose on waiting by PID and nothing left running goes: rule 7 states it, the
stop hook checks it); a file keeps only practice specific to its role (narrow reads; long runs in the background
with a log). No file preloads a skill: skills load on demand. Words follow the process: task, feature, milestone,
oracle tests, task gate, task review, feature review; part, checkpoint, plan-check, and workspace agent go. Cargo
runs as `./x cargo`, not `./x env cargo`.

Peripheral paths, for the extractor, the reconciler, and `implement-peripheral`: the requirement spec, its test
plan, and its conflicts in `specs/hardware/stm32-periph/<peripheral>/` (that directory's README is corrected to
match); the reference notes in `specs/hardware/stm32u585/ref/` and `specs/hardware/cortex-m33/ref/`; the model's
crate, its requirement tests, and any register override where the peripheral feature's design puts them (no model
crate exists before the NVIC feature); `./x regs` goes until a feature brings a register generator back.

### .claude/skills/
- `status`: as D7: the milestone files with their features, task counts, and the tasks of a feature in progress;
  a topic or a milestone of `ops/backlog/` as today (D6); no checkpoints.
- `implement-peripheral`: the workflow (the reconciler's spec and requirement tests, build against them, the model
  API of the feature's design); the legacy `docs/reference/model/` links go.
- `profile-performance`: callgrind through the gate's speed check and `./x perf`; the legacy profiler's paths go
  until CoreMark rewrites profiling (the skill says so in one line).
- `triage-divergence`: the capture queue path (L2); the layers as testing.md defines them.
- `distill-reference`: the notes in `specs/hardware/cortex-m33/ref/` and `specs/hardware/stm32u585/ref/`.
- `fetch-source`: the container paths go where the native tools replaced them.

### AGENTS.md
About 100 lines: what the project is (two paragraphs from specs/README.md), where things are (a table of the top
directories and indexes), who reads what (the main session reads specs/process/README.md; agents their agent
file), the rules of Q2, and the commands an agent runs (`./x cargo`, `./x gate --tier T --base REF --plan FILE`,
`./x test-tools`, `./x tools`). No `@` import.

### Hooks
- One hook (D3: no `/tmp` hook): `tools/hooks/hooks.py`, standard library only, run by Claude Code as
  `"$CLAUDE_PROJECT_DIR"/x hook stop || true` for `Stop` and `SubagentStop`, wired in `.claude/settings.json`. `x`
  starts in 72 ms (measured).
- Fail open: `hooks.py` decides only through JSON on stdout and always exits 0; any error of its own (unparsable
  input, a missing field, an exception) lets the agent stop and writes one line to stderr; `|| true` turns a launch
  failure (uv's or Python's exit 2, which Claude Code reads as a block) into a pass.
- `stop`: `background_tasks` is scoped to the parent session, also in `SubagentStop`, so a subagent's stop sees the
  tasks of agents running beside it. On `SubagentStop`, the tasks with status `running` whose `id` the subagent's
  own transcript (`agent_transcript_path`) names in a tool result's `"backgroundTaskId"` field block the stop once (`{"decision": "block", "reason": ...}`,
  listing id, type, description, command), so the agent stops them; with `stop_hook_active` true it lets the agent
  stop. Tasks of other agents are ignored. On `Stop` (the main session, which waits on background agents and gates
  by design, R47) it never blocks; it lists only running `shell` tasks as a `systemMessage`, and nothing when there
  are none.
- The oracle tests use a fixture copy of a real subagent transcript (the lines that start a background task and
  its tool result), personal data stripped (tooling guidelines), in `tools/hooks/testdata/`.

### Measurement
Lines each agent loads at start: `CLAUDE.md` with `AGENTS.md` and its imports, recursively, plus its agent file;
separately, the lines its file names to read first. The user's global `~/.claude/CLAUDE.md` is outside both counts.
Before (at `3b0d86548`): every session and agent 872 lines (1 + 32 + 311 + 241 + 172 + 13 + 102); with its agent
file the implementer 944, the reviewer 1 010, the extractor 935, the reconciler 950; Explore and Plan 0.

## Assumptions about the code
- The gate's docs checks: links over `docs/**`, `specs/**`, `hardware/fw/**` (tools/gate/docs.py:19), README and
  Vale only on switched-on dirs; `specs/process/`, `.claude/`, `AGENTS.md` are Vale-off (.vale.ini:54-56);
  `specs/architecture/**` is on (.vale.ini:33-39).
- The 14 broken links and the missing README (target/gate-logs/09-links.log at 403d770ad); the Vale alerts at
  coding-guidelines.md:168 and 203 (measurements.md:146).
- Links into specs/process/README.md: `#the-gate` (coding-guidelines.md:5, testing.md:4, 63, 106,
  hardware/fw/README.md:87), `#backlog` (coding-guidelines.md:103); into process.md: gate-map.md:4.
- `./x test-tools` discovers every `tools/` directory with a `test_*.py` outside `testdata/` (x:822-837), so
  tools/hooks/ needs no registration; the gate's tool tests run at the task tier when `tools/`, `x`, or
  `clippy.toml` changed (tools/gate/checks/docs.py:18-19, 52-56).
- A plan without an `Oracle tests:` line fails the oracle check (tools/gate/oracle.py:112-113).
- `x` dispatches commands in `main()` (x:1150-1210); `.claude/settings.json` holds only permissions today.
- A subagent's transcript names a background task's id as `"backgroundTaskId"` in its tool result (read in a local
  transcript).
- The root `clippy.toml` gives legacy reasons (clippy.toml:1, 8-9, 16-18); tools/gate/test_invariants.py:349-354
  checks the paths and non-empty reasons, not their text, and is on no `Oracle tests:` line; its docstring at
  :357-360 names `RegMut`.
- env/README.md:8 says gates run in the container; specs/README.md:24-25 points to legacy/tools/bench/README.md.
- Claude Code's hooks (code.claude.com/docs/en/hooks.md): exit 2 blocks; Stop and SubagentStop input `stop_hook_active`, `background_tasks` (`id`,
  `type`, `status`, `description`, `command` for shells; scoped to the parent session), SubagentStop also
  `agent_id`, `agent_transcript_path`; Stop takes no matcher; `$CLAUDE_PROJECT_DIR` is the project root.

## Mechanisms
| Concept | Today | After | Removed (task) |
|---|---|---|---|
| instructions every agent loads | `AGENTS.md` imports the process and four guidelines | the map; guidelines named per role | the imports (3) |
| the process text | specs/process/README.md (legacy process) and process.md v4 | specs/process/README.md | process.md, process-howto.md (7, per L1) |
| nothing left running | the agent files' prose | rule 7 of `AGENTS.md`, checked by the stop hook | the prose in implementer.md (3) |

## Tasks
- [x] Task 1: process
- [x] Task 2: guidelines
- [x] Task 3: map and lead-side agents
- [x] Task 4: review-side agents
- [x] Task 5: skills
- [x] Task 6: stop hook
- [x] Task 7: supersede and measure
- [x] Task 8: the flaky merge tests

| Task | Builds | Files | Waits for |
|---|---|---|---|
| 6 stop hook | oracle tests (test writer, first), then the stop hook, `./x hook stop`, the wiring | `tools/hooks/test_hooks.py`, `tools/hooks/testdata/` (oracle); `tools/hooks/hooks.py`, `x`, `.claude/settings.json`, `tools/gate/test_merge.py` (its list of `x`'s commands), `tools/gate/test_hook_command.py` | - |
| 1 process | specs/process/README.md as above, with D7's plan convention | `specs/process/README.md` | L2; task 6's oracle line |
| 2 guidelines | Q1's rewrite; the index; `clippy.toml`'s reasons and test_invariants.py's docstring; the container-gate docs | `specs/architecture/coding-guidelines.md`, `specs/architecture/testing.md`, `specs/architecture/README.md`, `specs/writing-style.md`, `specs/README.md`, `clippy.toml`, `tools/gate/test_invariants.py` (docstring), `env/README.md` | Q1; task 6's oracle line |
| 3 map and lead-side agents | AGENTS.md; feature-lead, merger, spike-agent, test-writer, implementer, mechanical-helper; `CLAUDE.md` removed (D4) | `AGENTS.md`, `CLAUDE.md`, `.claude/agents/{feature-lead,merger,spike-agent,test-writer,implementer,mechanical-helper}.md` | Q2, Q3; task 6's oracle line |
| 4 review-side agents | reviewer, extractor, reconciler; the peripheral spec README | `.claude/agents/{reviewer,extractor,reconciler}.md`, `specs/hardware/stm32-periph/README.md` | Q2, Q3; task 6's oracle line |
| 5 skills | the six skills; `status` per D7 | `.claude/skills/*/SKILL.md` | L2; task 6's oracle line |
| 7 supersede and measure | per D5; the three plans and the milestone's `Plan:` lines to D7's convention; the measurement after | `specs/planned/rebuild/{process,process-howto,README,milestone-process-tooling}.md`, `specs/planned/process-tooling/{gate-map,gate-tiers,native-builds,agents-and-map,measurements}.md`, `tools/gate/oracle.py` | 1 to 6 |
| 8 the flaky merge tests | the lead's ruling: LockTest's ch-error test asserts the outcome (refused at once, one line, no retry after the error), not `x.time.sleep`; StepTest's SIGTERM tests synchronize on a condition, not on timing; each passes 20 times in a row under load and fails when its rule is broken; the two backlog items go | `tools/gate/test_merge.py`, `ops/backlog/code-quality.md` | 7 |

Task 6's test writer commits first, and the lead writes its `Oracle tests:` line; tasks 1 to 5 and task 6's
implementer then start at once, each in a temporary worktree next to the workspaces (`f4-t<n>`, from the branch's
HEAD with that line, removed with its `target/` at merge). Text tasks: one author, one reviewer; the author runs the
task gate. Task 6: test writer, implementer, review. Task 4's agents state the rules of Q2 by reference to
`AGENTS.md`, not by text, so tasks 3 and 4 don't meet. Task 7 is the lead's (gate-tiers.md is feature 3's plan; its
`Oracle tests:` lines don't change).
- Tasks 1 to 5 and 7: no oracle tests (text; the gate's links, readme, Vale, and tool tests check them).
- Task 6: the line below, written by the lead when the test writer commits.

Oracle tests: 77bd81e36 tools/hooks/test_hooks.py tools/hooks/testdata

The task gate: `./x gate --tier task --base <branch commit the task starts from> --plan
specs/planned/process-tooling/agents-and-map.md`. The feature gate: `--tier feature --base 3b0d86548`.

## Fixes and their sizes
- Read of v1 (e4d36e79b), 15 findings, fixed in v2: large: temporary files get a mechanism (`TMPDIR` from `x`)
  and the Bash check becomes a write-target check (8). Medium: task 6's oracle line first (1); task 7's files and
  gate-map.md's link, test_oracle.py left alone (2); Q1's missed passages (3); `clippy.toml`'s reasons (4); the
  container-gate docs (5); the peripheral paths (6); the hooks fail open, matcher stated (7); the stop hook's limits
  to Limits, the waiting prose in one place, the transcript fixture (9). Small: rule 8 (10), the milestone's `Plan:`
  line (11), CLAUDE.md to Q3 (12), no decision IDs (13), line numbers (14), `Stop` lists shells only (15).
- Read of v2 (aa4a22065), 6 findings, no large, so fixed without another read (process.md 3.4): medium: the
  `TMPDIR` directory swept after 7 days (1); the children `TMPDIR` reaches, `mutants.py`'s own `TMPDIR` as a
  Mechanisms line (2); paths under `scratchpad_dir` pass (3); the tokenizer stated (4); the Bash check simplified
  to any `/tmp` word, with `sh -c` recursion and `mktemp` templates, its misses in Limits (5). Small: the
  `"backgroundTaskId"` field (6).
- Version 4 after D1 to D6 (the human's answers and the lead's rulings): the `TMPDIR` mechanism and the `/tmp` hook
  go (D3), rule 6 is an instruction (D2), `CLAUDE.md` goes (D4); a removal, so no read.
- Feature review of 16f23f83c (feature gate passed there): share A 3 medium, 6 small; share B 2 small; consistency 7
  small (overlapping). Fixed in 4603fc6a7. Medium: every agent file names `AGENTS.md`'s rules; the peripheral
  feature's fetch, extractors, and reconciler in the feature lead's steps and the process; the implementer writes a
  text task. Not changed: `profile-performance` keeps `target/tmp/perf.data`, since `./x perf`'s container doesn't
  mount the scratchpad (x:150), and `target/` is not `/tmp`; the old process words in coding guidelines "Design
  quality and dead code" ("part", "item", "workspace") go with feature 5's backlog move (D6).
- Read of the three medium fixes (4603fc6a7): accepted, with four small findings fixed in a9bafbf80.
- Task 8 (bca0daa7f and the review's fix): review 1 medium (one SIGTERM still cut the fake `ch`'s finally short),
  fixed by the fake ignoring SIGTERM like the real `ch`; 20 of 20 runs at load 14; the break check fails.
- Task 8's fix read: accepted. The feature gate at adef7711a passes, every check.
