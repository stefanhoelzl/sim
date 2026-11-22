# Skills and role definitions

Written in Phase 0 and versioned in the repo.

## Roles (project sub-agent definitions)
- `planner`: runs the spec pipeline and writes the tests. Two run independently per item.
- `reconciler`: merges the two planners' outputs.
- `implementer`: implements against protected tests.
- `reviewer`: reviews, approves or rejects, lands via `./x merge`. It never edits code.
- `reporter`: records the outcome.
- `design-reviewer`: adversarial read-only design review; writes nothing.
- `process-auditor`: every 5 batches, read-only, proposes structural process changes.

## Skills
| Skill | Use |
|---|---|
| `fetch-source` | Download sources (directly, Playwright only where blocked) and record them in the sources manifest |
| `distill-reference` | Write cited, paraphrased notes in `crates/*/spec/ref/` |
| `extract-spec` | Extract EARS requirements from the sources (spec pipeline) |
| `reconcile-spec` | Reconcile the independent extractions and plans |
| `write-peripheral-tests` | Write L3 requirement tests |
| `implement-peripheral` | Implement a peripheral against its tests |
| `triage-divergence` | Analyze an oracle or test divergence |
| `review-merge` | Review checklist, `./x merge` or reject |
| `next-decision` | Show the human the next pending decision |
| `batch-report` | `REPORT.md` entries and the batch digest |
| `orchestrate-batch` | Run a batch, including the resume step |
| `profile-performance` | perf/flamegraph plus internal counters |
| `migrate-peripheral` | Later: migration workflow (see migration.md) |

## Validation
- The Phase 0 pilot (USART/RCC) validates the skills and roles before Phase B relies on them.

## Refinement rules
- Refinement rules (who may change skills and agents, human approval, versioning, digest diffs): refinement.md
  "Change classes". All skills and agents are protected paths.
