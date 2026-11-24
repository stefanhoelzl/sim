# The lean process and its tooling

Status: agreed by the human (R65); built as one feature, measured from 2026-11-24 18:40 UTC.

The process-and-tooling milestone built 17,700 lines of Python tooling (12,400 of them tool tests), nine agent
roles, and a 320-line process, while the rebuild's only Rust workspace is the driver-module firmware
`hardware/fw/`. Of its about 12 active agent-hours, tools took about 5.4 and reviews about 3.1 (82 reviewer
agents); generating code took about 2.6. Of the last milestone gate's 187 s, the tool tests took 151 s and every
other check 17 s. This change replaces the process and slims the tooling. The process itself is
[the process README](../../process/README.md); this file records what changed in the tooling and why.

## The tooling
### Kept
| Item | Why |
|---|---|
| `./x tools` | the native tools and oracles, installed once; Unicorn's version is pinned in `env/versions.toml`, and the legacy `l1` vector tool is built once from the tag `legacy-final` |
| `./x env`, `./x hw`, `./x perf` | external builds, the capture boards, and perf in the container |
| `./x cargo` | native cargo with the polite share of the machine |
| `./x check` (new) | formatting, clippy, and nextest on every workspace; the fast check while working |
| `./x gate` (rewritten) | no arguments; per Cargo workspace, by its `[workspace.metadata.gate]`: `cargo fmt --check`, clippy (host crates, and the target-only crates for the target), nextest, the doctests, `llvm-cov` at 100 % regions outside `coverage-exempt`, `cargo deny`, `cargo machete`; for the Markdown outside `legacy/`: the link check and Vale with the sections of `.vale.ini`; no tool tests |
| `./x mutants --base REF` | once per milestone, at its last feature, before the diff read; its copies under `target/` |
| `./x corpus`, `./x vectors` | firmware and L1 vectors; `./x vectors` runs the cached `l1` |
| `./x test-tools` | run by whoever changes a tool; the tests kept cover silent false passes: the coverage verdict and the mutant verdict |
| agents `reviewer`, `extractor`, `reconciler` | the two reads and the peripheral spec pipeline |
| skills `fetch-source`, `distill-reference`, `triage-divergence`, `implement-peripheral`, `profile-performance` | load on demand; their references to removed roles and checks are rewritten |

### Removed (git history keeps them)
| Item | Why |
|---|---|
| gate tiers, `--base`, `--plan`, the oracle-line check, allow-list flags, change detection in the gate | one tier on the whole tree is simpler and fast while the workspaces are small |
| the speed check, the perf baseline, the callgrind profile, `./x perf-baseline` | no hot path yet; returns with the first one |
| the firmware and L4 checks | no board yet; returns with the first boot |
| the invariant, layer, and generated-file checks | no simulator crates yet |
| the type-check on other platforms | returns with the simulator crates |
| the README, diagram, and `specs/` doctest checks | the reviewer reads them |
| `./x merge`, its lock and merge step | the lead squashes features; the human merges milestones with git |
| `./x hook stop`, the hooks in `.claude/settings.json` | rule 7 of `AGENTS.md` stays |
| `./x bench` | legacy only |
| agents `feature-lead`, `implementer`, `merger`, `test-writer`, `mechanical-helper`, `spike-agent`; skill `status` | the lead and one author per feature replace them; the author runs a spike |
| the other tool tests | they went with their tools, or tested failures that show loudly anyway |

## Decisions
- One author per feature. Why: each handoff cost a brief, a context load, a gate run, and commits.
- Two reads, one round each. Why: 82 reviewer agents took more agent time than anything else; the design read
  still catches design issues before code.
- The gate checks the product, not the tools. Why: the tool tests took 151 s of a 187 s gate.
- Vale, `cargo deny`, `cargo machete`, and the doctests stay. Why: each takes at most 3 s.
- Mutation testing once per milestone. Why: judging survivors per feature cost a run and a read each time.
- The legacy `l1` tool is built from the tag `legacy-final`, not from the working tree. Why: the rebuild has no
  vector generator of its own yet, and a pinned tag can't drift.
- The oracle-test commit is a line in the design note, checked by the diff read with `git diff`. Why: no tool.

## Measured
This change, 18:40 to 19:38 UTC, with facts/session-timing.py: wall clock 1.0 h, the human's answers included; 3
agents (one author, two reviewers); agent wall time 1.6 h, of which reviews 0.1 h (6 %) and Bash 0.3 h (19 %);
`./x gate` 14 s warm; one commit.
