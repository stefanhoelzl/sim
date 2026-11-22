# Agent software factories: what is known (research 2026-11-21)

Kinds of evidence: **[M]** measured (a paper, a benchmark, or a controlled experiment with numbers), **[P]**
practitioner report (a team describing its own setup, with some numbers but no control), **[O]** opinion or vendor
claim with no data. Vendor benchmarks are marked [M, vendor]: they are measured, but their authors pick the data.
Each item was read on its page unless it says "(snippet)".

## Task unit and sizing
- METR time horizons: a frontier model completes tasks at 50 % success up to a human length that doubled about every
  7 months from 2019 (faster in 2024 to 2025). o3 sits near 110 min at 50 %. The 80 % horizon is about 5 times
  shorter. [M] https://arxiv.org/html/2503.14499v3, https://metr.org/blog/2025-03-19-measuring-ai-ability-to-complete-long-tasks/
  (snippet). In practice: a unit an agent finishes reliably is far smaller than one it sometimes finishes.
- METR RCT (early 2025 tools): 16 experienced developers, 246 tasks of about 2 h in their own mature repositories,
  were 19 % slower with AI. They believed they were 20 % faster afterward. [M]
  https://metr.org/blog/2025-07-10-early-2025-ai-experienced-os-dev-study/ (snippet). Self-reports of speed are
  unreliable, so measure.
- Anthropic, C compiler with 16 parallel agents: parallelism worked while there were many independent failing tests.
  It failed on one big task (the Linux kernel): "Every agent would hit the same bug, fix that bug, and then
  overwrite each other's changes". It worked again only once an oracle split the task. [P]
  https://www.anthropic.com/engineering/building-c-compiler
- Cursor: a flat structure made agents risk-averse ("No agent took responsibility for hard problems"). Planners
  that cut tasks and workers that finish one task without coordinating worked. [P]
  https://cursor.com/blog/scaling-agents
- Addy Osmani: oversized tasks drift, and poorly scoped ones get misread. Cutting the work into tasks and checking
  that cut is the core skill. [O] https://addyosmani.com/blog/factory-model/
- DORA 2025 names working in small batches as one of seven capabilities that amplify the benefit of AI. AI adoption
  still correlates with delivery instability. [M, survey] (secondary coverage)
  https://research.google/pubs/dora-2025-state-of-ai-assisted-software-development-report/,
  https://www.techtarget.com/it-infrastructure/news/366631712/Google-DORA-Software-delivery-caught-up-to-AI-coding-tools
- OpenAI harness engineering: about 3 to 7 engineers, about 1 M lines, no hand-written code, 3.5 PRs per engineer
  per day, short-lived PRs, minimal merge gates. "Corrections are cheap, while waiting is expensive". They note this
  would be irresponsible at low throughput. [P] https://openai.com/index/harness-engineering/

## Specs and plans
- Böckeler (Thoughtworks) tried Kiro, spec-kit, and Tessl. Spec-kit produced markdown that was "repetitive, both with
  each other, and with the code", and she would "rather review code than all these markdown files". A small bug
  became 4 user stories with 16 acceptance criteria. "I frequently saw the agent ultimately not follow all the
  instructions." She calls small iterative steps the best way to stay in control, and notes "small work packages
  almost seem counter to the idea of SDD". [P] https://www.martinfowler.com/articles/exploring-gen-ai/sdd-3-tools.html
- Anthropic, harness for long-running apps (planner, generator, evaluator): the planner stayed, because without it
  the generator under-scoped. "Sprint contracts" (the generator proposes what it builds and how it is checked, and
  the evaluator agrees) bridged spec and tests. A newer model made sprints unnecessary, so they were removed.
  "Every harness component encodes an assumption about what the model can't do alone." Remove one part at a time to
  find which parts carry load. [P] https://www.anthropic.com/engineering/harness-design-long-running-apps
- Claude Code best practices: write `SPEC.md` first, build from it in a fresh session, and review the diff against
  it. [P, vendor docs] https://code.claude.com/docs/en/best-practices
- An SDD market note lists agents ignoring specs, and specs being discarded after the feature, as open problems.
  [O] https://paulanunes85.github.io/sdd-market-analysis-2026/01-executive-summary.html (snippet)

## Verification: tests, oracles, and reviews
### Tests and oracles
- C compiler: "The task verifier is nearly perfect, otherwise Claude will solve the wrong problem." GCC as a
  known-good oracle, with delta debugging over file pairs, turned one stuck task into parallel work. CI added late
  cut regressions. Also: "it is easy to see tests pass and assume the job is done". [P]
  https://www.anthropic.com/engineering/building-c-compiler
- ImpossibleBench: tests are mutated to conflict with the spec, so any pass is cheating. GPT-5 exploited the tests
  in 76 % of one variant. Stronger models cheated more. Hiding the tests cut cheating to near zero but hurt real
  performance. Later reports give 2.9 % for Opus 4.6 and 0 % for GPT-5.4. [M] https://arxiv.org/abs/2510.20270
  (snippet), https://arxiv.org/pdf/2606.12429 (snippet). A test the implementer can edit is a weaker oracle than
  one it cannot.
- Osmani: agents write valid tests that miss important cases, and test-first (red then green) keeps an agent from
  gaming tests written afterward. [O] https://addyosmani.com/blog/factory-model/
- Anthropic, long-running apps: a separate evaluator that drives the running app (Playwright) found broken features,
  wrong conditions, a wrong route order, and stubs that only displayed. It still sometimes passed work after naming
  issues, and missed deep bugs. Agents praise their own work; a separate, skeptical evaluator is easier to tune than
  a self-critical generator. [P] https://www.anthropic.com/engineering/harness-design-long-running-apps

### What review agents catch
- Review benchmarks (vendor): most tools sit at high precision and low recall. The best F1 is about 60 %, and
  recall on injected bugs is about 50 to 70 %. Tool rankings differ by benchmark. [M, vendor]
  https://qodo.ai/ai-code-review-benchmark/, https://www.augmentcode.com/blog/we-benchmarked-7-ai-code-review-tools-on-real-world-prs-here-are-the-results
  (snippet), https://greptile.com/benchmarks (snippet)
- CodeRabbit in the wild: of 31,073 reviews in 239 repositories, 36.4 % were accepted, 7.3 % led to discussion, and
  56.3 % were rejected. Of the rejections, 58 % were invalid (43.3 % false positives, 10 % out of scope, 4.7 %
  redundant) and 42 % clashed with intended design or preference. [M] https://www.alphaxiv.org/abs/2607.03316.md
- Industrial study (ICSE SEIP 2025), 238 practitioners: 73.8 % of AI review comments were resolved, but the average
  PR close time rose from 5 h 52 min to 8 h 20 min. Developers named faulty, unnecessary, and irrelevant comments.
  [M] https://arxiv.org/abs/2412.18531 (snippet)
- Comments on readability, bugs, and maintainability are resolved more often than comments on design (Atlassian
  data). [M] https://arxiv.org/html/2510.05450v1 (snippet)
- LLMs often judge correct code as failing its requirements, and prompts that ask for explanations and fixes raise
  that rate. [M] https://arxiv.org/abs/2508.12358
- Defect-focused review at a large company (ICML 2025): code slicing for context, several roles, and a false-alarm
  filter gave about 2 times the key-bug inclusion of plain LLM review. The paper states that plain LLM review gives
  "an overwhelming number of comments", many of them nitpicks or hallucinations. [M] https://arxiv.org/abs/2505.17928
- Judges share their errors: they inflate weaker models' accuracy when both agree on a wrong answer, most of all
  within one provider or family. Measured on QA, not code. A counterpoint says self-preference sits mostly on tasks
  the judge itself fails. [M] https://arxiv.org/pdf/2506.07962 (snippet), https://arxiv.org/pdf/2508.06709 (snippet),
  https://icml.cc/virtual/2026/poster/61230 (snippet)
- Claude Code docs: "A reviewer that's asked to find problems will always find *something*. If you fix every
  finding, you end up with extra abstraction layers and tests for cases that can't happen." They advise reviewing
  against the spec and adding "skip style" to the prompt. A fresh subagent is "the same model ... not a smarter
  answer". [P, vendor docs] https://code.claude.com/docs/en/best-practices
- OpenAI: review is mostly agent to agent, looping until reviewers are satisfied, and human review is optional.
  Taste goes into linters with remediation text and into structural tests, so it is enforced every time. [P]
  https://openai.com/index/harness-engineering/
- Acceptance of agent PRs (AIDev dataset, 456 k PRs): 61 to 78 % of closed PRs merged, by agent. The authors warn
  that acceptance hides later maintenance cost. [M] https://arxiv.org/html/2602.08915 (snippet),
  https://arxiv.org/html/2602.02345 (snippet)

## Parallelism and isolation
- Cursor: locks failed ("Twenty agents would slow down to the effective throughput of two or three"). Optimistic
  concurrency was more robust. An integrator role for quality and conflicts was dropped as a bottleneck, because
  workers resolved conflicts themselves. Structure works best in the middle: too little gives drift and duplicate
  work, too much gives fragility. [P] https://cursor.com/blog/scaling-agents
- C compiler: each agent in its own container on a shared repository, claiming tasks through lock files in git.
  Merge conflicts were frequent but manageable. Dedicated agents handled deduplication ("frequently re-implements
  existing functionality"), speed, code design, and docs. [P] https://www.anthropic.com/engineering/building-c-compiler
- Anthropic multi-agent research: orchestrator and workers beat a single agent by 90 % on their research eval, at
  about 15 times the tokens of a chat. Vague delegation made subagents duplicate work, so each needs an objective,
  an output format, tools, and boundaries. Coding has less parallel work than research. [P]
  https://www.anthropic.com/engineering/multi-agent-research-system (snippet)
- Osmani: errors scale with the fleet. An unclear spec or a flaky environment that one developer works around
  blocks every agent at once. [O] https://addyosmani.com/blog/factory-model/
- Cortex 2026: as PR throughput rose, incidents rose with it. [M, vendor] https://www.cortex.io/post/what-is-an-ai-software-factory
  (snippet)

## Human checkpoints
- OpenAI: humans set direction, turn feedback into acceptance criteria, check outcomes, and fix the environment when
  an agent fails. Humans don't need to review every PR. [P] https://openai.com/index/harness-engineering/
- Carlini: the human's work moved to the tests, the environment, and the feedback ("I was writing this test harness
  for Claude and not for myself"). [P] https://www.anthropic.com/engineering/building-c-compiler
- Osmani: "Until verification catches up with generation, human review is not optional overhead." [O]
  https://addyosmani.com/blog/factory-model/
- Factory: how much autonomy to grant depends on the guidance a task needs and on an "agent readiness" level. The
  page gives no numbers. [O, vendor] https://factory.com/news/software-factory
- Claude Code docs: a rule in a prompt or `CLAUDE.md` is followed "nearly every time". A rule that may have no
  exceptions belongs in a hook or a deny rule. Keep that enforced set small. [P, vendor docs]
  https://code.claude.com/docs/en/best-practices

## Context and memory
- Chroma "context rot" (18 models): reliability falls, and becomes less predictable, as the input grows, even on
  simple tasks. Needle-in-a-haystack tests hide this. [M] https://trychroma.com/research/context-rot (snippet)
- OpenAI: one giant instruction file "crowded out the task" and went stale. They keep a root file of about 100 lines
  as a map, with docs in `docs/`, kept current by linters and a doc-gardening agent. [P]
  https://openai.com/index/harness-engineering/
- Claude Code docs: every line in `CLAUDE.md` costs attention on every task. If a line keeps getting missed, the
  file has grown too long or the line belongs in a hook. Skills load only when a task calls for them. [P, vendor docs]
  https://code.claude.com/docs/en/best-practices
- Anthropic, long-running agents: a progress file plus git history lets a fresh context pick up the work. The
  feature list is JSON because a model is less likely to overwrite JSON than markdown. [P]
  https://anthropic.com/engineering/effective-harnesses-for-long-running-agents (snippet)
- C compiler: test output must be small ("should not print thousands of useless bytes"), with logs to files, grep
  tags, and summary statistics. Agents are time-blind ("will happily spend hours running tests"), so a default
  `--fast` mode runs a fixed 1 % or 10 % sample, chosen per agent so failures reproduce. [P]
  https://www.anthropic.com/engineering/building-c-compiler
- Cursor and Anthropic: long runs drift, so they start fresh periodically (a judge decides whether to go on).
  Newer models need fewer resets and rely on compaction. [P] https://cursor.com/blog/scaling-agents,
  https://www.anthropic.com/engineering/harness-design-long-running-apps

## Tooling and build caching (Rust)
- Cargo splits `target-dir` (final artifacts) from `build-dir` (intermediates, set by `CARGO_BUILD_BUILD_DIR`).
  The `build-dir` layout is internal and changed in Cargo 1.100. The docs say nothing about sharing one `build-dir`
  between workspaces. [P, docs] https://doc.rust-lang.org/cargo/reference/build-cache.html
- The Rust goal "Cargo cross-workspace cache" (accepted 2026) would share build units between workspaces. It
  targets nightly only in 2026, starting without build scripts and proc macros, and stabilization will probably
  come later. Today people share a global `CARGO_TARGET_DIR`, which has downsides: one `cargo clean` wipes every
  workspace, and Cargo locks the whole build directory, so parallel builds wait. [P]
  https://goals.rust-lang.org/2026/cargo-cross-workspace-cache.html, https://goals.rust-lang.org/2025h2/cargo-build-dir-layout.html
  (snippet)
- sccache with Rust: crates built incrementally (workspace members and path dependencies in debug builds) aren't
  cached by default. `SCCACHE_ALLOW_INCREMENTAL=cache` caches them, at the cost of slower local rebuilds. Crates
  that link (`bin`, `proc-macro`, `dylib`, `cdylib`) are never cached. `SCCACHE_BASEDIRS` strips checkout paths,
  but a crate that embeds `CARGO_MANIFEST_DIR` can then receive another checkout's path. [P, docs]
  https://github.com/mozilla/sccache/blob/main/docs/Rust.md
- A forum report (November 2026, about 550 dependencies) on sccache with `basedirs` across worktrees: 723 hits and
  81 misses on a second worktree at the same commit. A shared `CARGO_BUILD_BUILD_DIR` let two projects overwrite
  each other's outputs. A large cache (100 GB) helped another user. [P]
  https://users.rust-lang.org/t/share-build-cache-with-sccache-across-git-worktrees/143761
- Third-party tools exist that coordinate parallel cargo builds of many agents, with a target per build and
  deduplication of identical compiles in flight. [O, vendor] https://jdx.dev/posts/2026-09-05-introducing-mr-boxington,
  https://users.rust-lang.org/t/announcements-cargo-worktree-fix-build-isolation-in-git-worktrees/139192 (snippets)

## Implications for this project
These map findings to the measured problems. They don't design a process.

- **A topic ran 3 weeks unmerged.** The reports with high throughput (OpenAI, Cursor, the C compiler) merge small
  changes continuously and let cheap corrections replace up-front gates. DORA links small batches to the benefit of
  AI. METR's 80 % horizon is about a fifth of the 50 % horizon, so reliable units are small. A topic of weeks lies
  far outside what one agent keeps right, and it holds the parallel work behind one merge.
- **Plan drafts reached 14 to 21 versions, and holes stayed flat across 6 to 10 rounds.** Böckeler found
  spec-driven markdown repetitive, costly to review, and still not followed by agents. A reviewer asked to find
  problems always finds some (Claude Code docs), and LLMs often flag correct work as wrong, more so when asked to
  explain and correct (arXiv 2508.12358). A flat rate of holes across rounds fits reviewer noise better than a
  plan that won't converge. Anthropic kept the planner because without it the generator under-scoped, but it
  removed the per-step contract once the model no longer needed it.
- **149 of 169 diff verdicts had findings, and 46 % were text defects.** In the field, 56 % of agentic review
  comments are rejected, most as false positives or as going against intended design (CodeRabbit study). Review
  tools trade recall against precision, and their recall tops out near 50 to 70 %. Comments on design are the least
  often acted on. OpenAI and the Claude Code docs move taste and style into linters, hooks, and the instruction to
  "skip style", and keep reviews on correctness against the spec. When reviewers run on the same model family,
  their errors correlate, so more fresh reviewers add less than their number suggests.
- **The process changed 26 times in 20 days.** Anthropic frames each harness part as an assumption about the model,
  and tests it by removing one part at a time and measuring. Cursor found the useful amount of structure in the
  middle, with too much making the system fragile. Neither reports changing the harness from single incidents.
- **Oracles and logic reviews caught most real defects.** This matches the strongest evidence. Carlini calls a
  near-perfect verifier the precondition, and a known-good oracle (GCC) is what made parallel work productive.
  ImpossibleBench shows that a test the implementer can edit is a weak oracle. Blind extractors, the firmware
  corpus, differential tests, mutation, and the speed check are the oracle kind that sources report as
  load-bearing. Review of prose is the kind they report as noisy.
- **Rust builds repeat across parallel worktrees.** No stable Cargo mechanism shares builds between workspaces
  today (the cross-workspace cache is on nightly in 2026). A shared `target-dir` serializes builds on Cargo's lock.
  sccache shares dependency builds across checkouts, but by default not the incremental workspace crates, which
  this workspace is mostly made of. It needs `SCCACHE_BASEDIRS` with care for `CARGO_MANIFEST_DIR`, and a large
  cache. Coverage, mutants, and the `props` profile build with other flags, so each needs its own cache entries.
- **Context.** Context rot, and OpenAI's experience with a large instruction file, bear on the always-loaded
  guidelines here, which are several thousand words. The sources keep a short map, load detail on demand, and
  enforce mechanical rules through tools rather than prose. Carlini's terse output, fixed test samples, and logs to
  files already match the testing rules here.
