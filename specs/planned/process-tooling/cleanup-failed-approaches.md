# FAILED_APPROACHES.md: classification for feature 5 (Cleanup)

Task 6's input (feature 5, cleanup.md Q3). Analysis of FAILED_APPROACHES.md at re-write `16f23f83c` (668 lines, 52 `## `
sections). "Line" is the line of the section heading or of the bullet. Classes: KEEP, REWORD, MARK-LEGACY, FOLD
(target named), DROP (evidence named). A section row gives the class of the whole section when its bullets agree;
otherwise the bullets get their own rows (marked `·`).

Abbreviations for evidence: PR = specs/process/README.md; AG = AGENTS.md (current, 66 lines); CG =
specs/architecture/coding-guidelines.md; TG = specs/architecture/testing.md; DEC = specs/planned/rebuild/decisions.md.

## Header (lines 1-4)
- Line 2 names "the workspace agent" and `./x failed --tags`. Neither exists: the role is gone (PR "Roles": lead,
  feature lead, ...), and `x` has no `failed` command (its dispatch, x:1181-1230, lists env, hw, tools, cargo, gate,
  test-tools, hook, merge, mutants, corpus, vectors, bench, perf, perf-baseline). `tools/gate/failed.py` was deleted
  in 92e0dfd57. Who reads the file today: the feature lead and spike agent (.claude/agents/feature-lead.md:15,
  spike-agent.md:31), the implementer (implementer.md:73), the reviewer against the design (reviewer.md:55; PR
  "Catching design issues early" 4). So the tags are for a human or agent grep, not a tool.
- Line 4 "(none yet)" is stale: remove.
- Tags outside the vocabulary of line 2 (counted per occurrence as an entry tag):
  - `[perf]` 12 (lines 212, 218, 524, 526, 528, 530, 565, 566, 568, 570, 572, 574)
  - `[tooling]` 8 (188, 191, 204, 222, 223, 224, 226, 533)
  - `[engine]` 4 (207, 212, 218, 537)
  - `[time]` 2 (228, 493)
  - `[harness]` 1 (508), `[tracking]` 1 (502), `[flaky]` 1 (231)
  - The backlog item `A-failed-tags-vocabulary` (ops/backlog/code-quality.md:18) counts `[tooling]` 5, `[engine]` 3,
    `[perf]` 2, `[time]` 1: stale (entries were added after it).
  - Untagged: every entry in the sections at lines 24-38 (tags inline only), 234-456 (from "A stale CPU-clock cache"
    to "A-lockstep-clock", except the 2026-10-20 sections), and the bold bullet at 445.
  - Proposal: a vocabulary that matches the rebuild's areas, for example `[jit]` `[jit-hot-path]` `[core]` `[isa]`
    `[machine]` `[periph]` `[time]` `[tests]` `[coverage]` `[gate]` `[bench]` `[env]` `[tooling]` `[process]`
    `[spec]` `[docs]` `[hw]`, plus a `[legacy]` marker for MARK-LEGACY entries; `[perf]` -> `[bench]`, `[engine]` ->
    `[jit]`, `[harness]` -> `[tests]`, `[tracking]` -> `[periph]` + `[legacy]`, `[flaky]` -> `[tests]` (the flaky
    test itself belongs in the backlog). Header text: who reads it (feature lead, spike agent, reviewer) and "grep
    by tag", no command.
- Structure: 52 sections, most named after a legacy item ID and date. The writing style forbids item IDs and dates
  in architecture/process docs; FAILED_APPROACHES.md is not under Vale today, but a cleaned file with topic headings
  (for example "Coverage (llvm-cov)", "JIT hot path", "Tracking (legacy)") and the ID kept as the evidence pointer
  would make the reviewer's check ("the design repeats no dead end listed there") workable.

## Task A: per section and bullet

| # | Heading (short) | Line | Class | Reason / target |
|---|---|---|---|---|
| 1 | Phase 0 spec pilot (USART) | 6 | (bullets) | |
| · | two extractors caught what verification passed | 7 | KEEP | the evidence behind two blind extractors (facts/process.md:160) |
| · | planners wrote exact timing instants the RM lacks | 9 | KEEP | spec lesson; "extractors" for "planners" (REWORD-small) |
| · | planners split requirements at different granularity | 10 | KEEP | as above |
| · | agent sandbox: no shell-variable paths, no `cd` into other checkouts | 11 | DROP | the worktree-isolation hook it describes is gone (.claude/settings.json has only the stop hooks); absolute paths are the harness's own instruction |
| · | pdftotext via `./x env` on a copy under /cache/scratch; page footers; rotated tables | 12 | REWORD | still in the container, but as `./x env pdftotext ... /sources/...` (fetch-source SKILL.md:8,30); keep the page-footer and rotated-table lesson; absorbs line 182 |
| · | stm32-data usart_v4 not authoritative for U5 | 14 | KEEP | |
| 2 | Phase A agent hygiene | 16 | DROP | now AG rule 7 ("Stop only processes you started, by PID; leave nothing running ...; external-process I/O has timeouts and EOF handling") and the stop hook (PR "Instructions"; .claude/settings.json) |
| 3 | Loader tested only against generated ELF fixtures | 24 | KEEP | general testing lesson (real corpus artifacts); add tag `[tests]` |
| 4 | Branch claimed rebased but wasn't | 29 | REWORD | "spec head" -> the feature branch; the merger rebases (PR "A task" 5) |
| 5 | Disputed pseudocode step (version guard) | 33 | REWORD | lessons (2) and the DDI0553 guard hold; (1) names legacy `crates/sim-cortex-m/spec/ref`; (3) "mount read-only" -> `/sources` as the skills say |
| 6 | Handle-to-module binding without owner binding | 40 | (bullets) | |
| · | `&mut` accessor lets modules be swapped (mem::swap) under baked pointers | 41 | KEEP | the unsafe runtime rule (CG "unsafe"); legacy type names as example |
| · | clean rebase gives a duplicate TOML key | 44 | KEEP | |
| · | cached `view` over a plain register | 46 | MARK-LEGACY | legacy register image / plain registers; general rule kept in facts/lessons.md:102-105 |
| · | second generator next to svd2regs | 48 | REWORD | "Reuse before writing" (CG); drop `register_block!`/svd2regs names or keep as example |
| · | llvm-cov best single instantiation; proptest seeds | 50 | FOLD | -> #52 line 659 (canonical llvm-cov entry); fixed-seed part is superseded by TG (only unit tests count) |
| · | criterion wall clock is noise under load | 54 | FOLD | -> #51 line 628 (wall clock on a loaded host) |
| · | build-time measurement confounded by sccache and edits | 55 | REWORD | still the rule (native-builds.md:65 cites it); sccache isn't used natively (DEC R50), keep "fresh target, no wrapper, frozen copy"; absorbs line 176 |
| · | merging an unsafe crate widens `pub(crate)` | 57 | KEEP | applies to the engine's `runtime` module (CG "unsafe") |
| · | cached value providers must hold until the next change | 60 | MARK-LEGACY | legacy view cache and its debug check (debug checks are gone, CG) |
| · | derive sees only the struct; bridge with `macro_rules!` | 62 | KEEP | proc-macro technique for any `#[model]`-like macro |
| · | don't drop a spec'd feature by rewriting the decided paragraph | 64 | KEEP | |
| · | const fns only in `const` items count as uncovered | 66 | KEEP | coverage tool trap; tag `[coverage]` |
| · | `cargo build -p sim-regs-macro` fails; `?` on impossible paths | 68 | MARK-LEGACY | first half names a legacy crate; the `?` half FOLD -> line 326 |
| · | remove fields the new time base makes constant | 70 | KEEP | REWORD-small: SysTick::synced as example |
| 7 | A-machine-1 attempt 1 | 73 | (bullets) | |
| · | split-run tests: fine slices, full state, absolute ends | 74 | KEEP | |
| · | test named after a behavior that contradicts the design | 77 | KEEP | |
| · | timer catch-up in a JIT slow path: block-layout dependence | 79 | KEEP | "no model work may depend on where blocks end" (facts/lessons.md:151-152) |
| · | llvm-cov per instantiation and per test binary | 81 | FOLD | -> line 659 |
| 8 | A-core-scs-split attempt 1 | 84 | KEEP | DEC R38 Q5 rests on it (the core and its NVIC stay one model) |
| 9 | A-core-scs-split attempt 2 | 91 | (bullets) | |
| · | debug-event checks before HandleExceptionTransitions | 92 | KEEP | core pseudocode lesson; legacy function names as example |
| · | MON_STEP / C_STEP round-trip test | 95 | KEEP | |
| · | region coverage per instantiation; implicit else regions | 96 | FOLD | -> line 659 |
| 10 | A-model-v3 attempt 1 (test weakened) | 98 | (bullets) | |
| · | move each assertion when rewriting tests; coverage misses a lost check | 99 | KEEP | |
| · | generic `Instance<M>` method branch | 102 | FOLD | -> line 659 |
| · | restored inputs need "reacted once per handler" | 104 | MARK-LEGACY | legacy reaction model |
| 11 | A-core-ppb attempt 1 (test dropped) | 107 | (bullets) | |
| · | descriptor-data registers need explicit assertions | 108 | KEEP | |
| · | const-dependent branch in a generic trait default | 111 | FOLD | -> line 659 |
| · | check argument counts (<=5 lint) when deciding a signature | 113 | DROP | the lint itself (CG "Simple over clever": `too_many_arguments` <= 5) says it; no lesson beyond the rule |
| 12 | A-u585-periph-S4 reconciliation | 115 | (bullets) | |
| · | storage, reset values, access rules always `v1: in` (P5); stub test | 116 | MARK-LEGACY | legacy requirement statuses and Default Stubs; AG rule 2 forbids stubs |
| · | per-field access-type diff RM vs SVD | 117 | KEEP | |
| · | U5 SVD is a family superset: check per-device reset values | 119 | KEEP | |
| · | reserved bits in per-port loops; open items; tests independent of stub behavior | 120 | REWORD | drop "stub"; keep masks and the search on a resolved open item |
| 13 | A-u585-periph-S4 tests step (silent narrowing) | 124 | (bullets) | |
| · | test writer diffs every clause of the plan line | 125 | REWORD | the oracle test writer (PR "A task" 1); `DEFERRED.md` is legacy |
| · | don't describe gate mechanisms that don't exist | 127 | KEEP | |
| 14 | merge gate blocked by a full disk | 130 | DROP | each temporary worktree is removed with its `target/` at merge (PR "Parallel work"); "a full disk shows as the failing build's own error" (PR "How it runs: Builds"); the disk check was dropped (DEC R58); orchestrator role gone |
| 15 | A-machine-1a-β attempt 1 (the 2026-10-20 to 10-27 log) | 134 | (bullets) | |
| · | rare-path check in the inlined dispatch: +4.6 %; `#[cold] #[inline(never)]` | 135 | REWORD | general hot-path rule; `Jit::dispatch`/`drive` are legacy names |
| · | commit phase: one snapshot of all pending changes | 136 | KEEP | determinism rule (facts/lessons.md:198-200) |
| · | old merge gate had no perf stage | 137 | DROP | marked "Superseded" in place; PR statement 5 |
| · | `drive` register allocation is chaotic; measure each variant | 138 | REWORD | general measuring lesson; legacy names; criterion part FOLD -> 628 |
| · | policy turns tests plan-only: grep removed test IDs | 139 | REWORD | `DEFERRED.md`, plan tags are legacy; keep "count removed tests by diffing names" |
| · | sibling sub-agents share the scratchpad: item-specific log names | 140 | REWORD | "orchestrator" -> lead / feature lead; still true (PR "Parallel work") |
| · | layout built from other ids than the front end's | 141 | FOLD | -> line 144 |
| · | validate the whole benchmark result | 142 | KEEP | |
| · | bisect run-slice boundaries | 143 | KEEP | |
| · | layout contract test in a crate that sees both sides | 144 | KEEP | absorbs 141; REWORD-small (legacy names as example) |
| · | latency in model clock cycles needs a clock input; protected tests; skeleton coverage | 145 | REWORD | "protected tests", "interface step" are legacy; keep the clock-input and read-side lessons |
| · | noise rule logs what it suppressed; allow-lists from the base ref | 146 | REWORD | first half KEEP; second half reversed by DEC R57 (allow-lists from the working tree, changes flagged; gate-tiers.md:34-37): the reversal itself is the lesson (a base-read list made a first or moved list count as empty) |
| · | signed-off char-level interface vs RM bit timing; flag clears "at next kernel cycle" | 147 | KEEP | spec lesson; still binding (sim-iface carried over, DEC R38 Q10) |
| · | branch `spec/<x>` can't exist next to `spec` | 148 | REWORD | git ref fact; drop the legacy branch names |
| · | `cfg!(debug_assertions)` `||` branches uncovered | 149 | FOLD | -> line 230 (`cfg!` const branch); product code has no `cfg(debug_assertions)` (CG) |
| · | `perf stat` not in `./x env`; hook refuses compound git; Edit over `sed -i` | 150 | REWORD | `perf` now runs via `./x perf` (PR "Commands"); the isolation hook is gone; keep the `sed -i` line-number trap |
| · | profile passed as a parameter; Cranelift verifier off | 151 | MARK-LEGACY | product has no `cfg(debug_assertions)` (CG); Cranelift out (DEC R29) |
| · | quote a decided convention's literal text | 152 | KEEP | "tag" -> the rebuild's deviation form |
| · | check what interface types contain transitively | 153 | KEEP | REWORD-small: paths are legacy specs/planned/interfaces |
| · | `excessive_nesting`: flatten with `flat_map` | 154 | KEEP | lint still on (CG) |
| · | interface-crate decode rules vs the consuming spec's exceptions | 155 | KEEP | |
| · | killed old merge gate left target/perf/base-src | 156 | DROP | marked "Superseded" in place; PR "Speed" measures only the tree under test |
| · | Cranelift `return_call_indirect` panics without frame pointers; IT cap-cut blocks | 157 | MARK-LEGACY | Cranelift (DEC R29) and legacy `Translation::leaves_default` |
| · | box large machines before small-stack threads; measure fuzz reach | 158 | KEEP | |
| · | ISA rule tested only on the toy ISA; fuzz reach assertion | 159 | KEEP | |
| · | sim-periph-stm32 tests protected per file; fixture time forward; RXNE per format | 160 | REWORD | protected-file part gone (PR oracle check); time-forward KEEP; RXNE part FOLD -> 167 |
| · | fixture helper time argument ambiguity; `bool` is not a PortKind | 161 | REWORD | keep the plan-line rule; PortKind legacy |
| · | policy state next to `Shared`; `let-else` for optional pairs | 162 | REWORD | first half MARK-LEGACY (legacy machine); `let-else` coverage trick KEEP |
| · | protected-files list exemption; update a decided section's code block | 163 | REWORD | protected/orchestrator part DROP (gone; PR oracle check); docs half KEEP |
| · | closures in tests never called are uncovered | 164 | KEEP | `[coverage]` |
| · | exemption keyed on reachable commits; unknown refs fail up front | 165 | DROP | orchestrator exemption gone; "an unknown ref fails before anything runs" is PR "How it runs: Base" |
| · | llvm-cov best instantiation; clean between runs; `cargo fmt -p` reformats protected files | 166 | REWORD | coverage part FOLD -> 659; keep "`cargo fmt` rewrites oracle test files, which the oracle check then flags" |
| · | fixture "ready" instants per format; RDR parity bit | 167 | KEEP | absorbs 160's RXNE part |
| · | orchestrator commits decided wording while the implementer edits | 168 | REWORD | "orchestrator" -> feature lead; hand decided text to the implementer |
| · | per-commit add-only checks: baseline at the item's start; validate rules on real histories | 169 | REWORD | add-only check gone (PR oracle check is a net `git diff`); keep "validate a new gate rule against real past histories" |
| · | per-commit add-only rule needs a start-point baseline | 170 | FOLD | -> 169 (and DROP its add-only half, as 169) |
| · | dead-SetReg pass after a slow op; Cranelift pinned reg; folded constants; stop tails | 171 | REWORD | IR pass and run-time-operand lessons KEEP; Cranelift pinned reg MARK-LEGACY; stop tails legacy |
| · | delivery kinds in non-generic code; `dyn FnMut` run; topology apart from `&mut Shared` | 172 | REWORD | general rule kept in facts/lessons.md:173-174; names legacy |
| · | a refusal rule with several triggers: a test per trigger | 173 | KEEP | |
| · | IR-level diff tests not enough for stop/dead-write rules; counter semantics changes | 174 | KEEP | |
| · | shared test interrupt handler shifts timing; program id collisions | 175 | KEEP | "items" -> tasks |
| · | sccache makes clean-build timings meaningless | 176 | FOLD | -> 55 |
| · | reviewer checked out its branch in the main checkout | 177 | REWORD | orchestrator and `update-ref` workaround legacy; keep "every agent works in its own worktree" |
| · | RTOEN flag-gate arming rule | 178 | MARK-LEGACY | legacy event model of the USART |
| · | "same profile name" != "same settings"; perf base cache stale by `git archive` mtimes | 179 | REWORD | the wall-clock A/B still builds a base (gate-tiers.md:90-92 cites 179-180); perf base cache gone |
| · | cargo fingerprints by mtime; `tar --touch`; scratchpad not mounted in `./x env` | 180 | REWORD | as 179; the scratchpad half holds only for `./x env` (external builds) |
| · | last page of a region flagged slow; items lose their start commit when `spec` is rebased | 181 | REWORD | page-edge lesson KEEP (facts/lessons.md:125-129); `spec`-branch half DROP (gone) |
| · | RM text dump path; garbled register-map tables | 182 | FOLD | -> line 12 |
| · | "a real-ISA test per safety rule" per rule; baked constant-address load and whole-cache flush | 183 | KEEP | engine invalidation lesson holds for any page-invalidation design |
| · | `./x env` does not inherit the caller's environment | 184 | KEEP | still true for `./x env`; `[env]` |
| · | S2 checksum not value-sensitive; `unconnected()` list | 185 | REWORD | checksum lesson KEEP; `unconnected()` MARK-LEGACY |
| · | `spec` not based on main; protected stage; reviewer picked its exemption | 186 | DROP | `spec` branch, orchestrator ref, and protected stage are gone (PR: oracle check, `./x merge` under a lock) |
| · | `rmtree(ignore_errors=True)` hides a failed delete | 187 | REWORD | tooling lesson KEEP (tooling guidelines); base-src half obsolete |
| · | L1 vectors only through the IR evaluator; mutation runs rewrite proptest-regressions | 188 | REWORD | flag-lowering test rule KEEP; mutation half superseded: `./x mutants` builds in a copy under `target/mutants/` (TG "Mutation testing") |
| · | per-timer tolerance from one simulator; probe the register first | 189 | KEEP | `[bench]` |
| · | a validation threshold "for later" needs human approval; reviewer logs path | 190 | REWORD | threshold half KEEP (AG rule 9); log-path half obsolete (scratchpad rule is AG rule 6) |
| · | a signature loses a capability: look for dead paths; trybuild regeneration command | 191 | REWORD | names legacy (`settle_inputs`, `BusCx`); trybuild now `TRYBUILD=overwrite ./x cargo test ...` (native, PR "Commands") |
| · | SVD flat per-channel registers; storage-only plan tests; `MemBus` records only served accesses | 192 | REWORD | SVD and behavioral-anchor lessons KEEP; `MemBus` MARK-LEGACY |
| · | plan's exact register value wrong: assert the spec's value | 193 | KEEP | |
| · | lazy `advance(now)` loops over everything due; coverage per binary | 194 | REWORD | advance rule KEEP (facts/lessons.md:30-31); coverage half FOLD -> 659 |
| · | alias windows reuse the MMIO path, no hand-written dispatch table | 195 | KEEP | "Reuse before writing"; absorbs 196 |
| · | alias served via `RegisterMapped::mmio_write` on self | 196 | FOLD | -> 195 (its legacy API is the example) |
| · | GPDMA impl: protected add-only start point; svd2regs `[[fold]]`; `ClockTimer` armed flag | 197 | MARK-LEGACY | add-only half DROP (gone); the other two are legacy tool/API facts |
| · | rebuild a feature line by cherry-pick; protected fixture struct literal | 198 | REWORD | cherry-pick half DROP (`spec` line gone); keep "oracle-test fixtures use `..Default` so a field can be added" |
| · | old merge gate perf stage missed the MMIO path | 199 | DROP | marked "Superseded" in place; PR statement 5 |
| · | a revert does not clear a protected-path violation | 200 | DROP | the oracle check is a net `git diff` from the oracle commit (PR "How it runs: Oracle check"), so the per-commit rule is gone |
| · | FPB breakpoints only at block entries; per-cycle split runs retranslate; `MSR APSR_g` | 201 | MARK-LEGACY | legacy engine behavior; the "keep per-cycle parts short" half KEEP |
| · | S3 timer workloads saturate a 4 MHz core | 202 | KEEP | `[bench]` |
| · | `pgrep -f` wait loop matches its own command line | 204 | KEEP | `[tooling]`; absorbs 533 |
| · | hybrid compiler tests assume a queued job stays uncompiled | 207 | KEEP | retag `[engine]` -> `[jit]`; the rebuild keeps workers for compile-ahead (DEC R25, R40.3) |
| · | Cranelift settings measured and dropped | 212 | MARK-LEGACY | Cranelift out (DEC R29); extend with backend.md:252-255 (`opt_level = speed` code slower too) |
| · | third variant next to a `NonZeroU32` loses the niche | 218 | KEEP | general Rust hot-key lesson; absorbs 332, 335; retag |
| · | copying `target/` between checkouts keeps mtimes | 222 | KEEP | cargo fact; seeding is gone, the trap stays |
| · | a tool that globs its output dir must clear it | 223 | KEEP | `[tooling]` |
| · | cargo CheckDepInfo; build-script state names the target path | 224 | KEEP | also explains the sccache misses (spike-native-cache.md:56-60) |
| · | per-enter store into the frame; Cranelift epilogue | 225 | REWORD | per-enter store lesson KEEP; Cranelift epilogue MARK-LEGACY |
| · | creating `target/` before the first `./x` disables seeding; `/usr/bin/time` measures the podman client | 226 | DROP | no seed (PR "Builds": each worktree its own `target/`); builds are native in a systemd scope, not podman (DEC R49, R50) |
| · | Cranelift x64 register copies per memory access | 227 | MARK-LEGACY | Cranelift (DEC R29) |
| · | epoch-compare cache ~60 Ir; invalidate at the single writer | 228 | KEEP | retag `[time]` (vocabulary) |
| · | S1 75 % translation; N and Z in one slot lose N=Z=1; deferring flag writes | 229 | REWORD | N=Z=1 KEEP (flags.md:209 cites it); deferring half FOLD with Task B "flags" entry; S1 share is a legacy measure |
| · | scanning CLIF values; process-wide adapter address per enter; `cfg!` const branch | 230 | REWORD | CLIF scan MARK-LEGACY; per-enter and `cfg!` lessons KEEP; absorbs 149 |
| · | coverage false positive for `derive(Composite)`; flaky hybrid test | 231 | FOLD | -> line 240 (stale llvm-cov executables); the flaky test is a backlog item |
| · | generic `Rules::op` dispatch vs typed check; stale `llvm-cov-target` | 232 | REWORD | typed-check lesson KEEP; stale-target half FOLD -> 240 |
| 16 | A stale CPU-clock cache hangs the machine | 234 | KEEP | run manual mutation checks under a timeout (TG's run has its own: 3x baseline) |
| 17 | Coverage traps and exact-sizing | 239 | KEEP | canonical "stale llvm-cov executables" entry (absorbs 231, 232); paths now `target/native/...` (REWORD-small) |
| 18 | Coverage that only proptests reach flips | 247 | DROP | TG "L0, unit" and "Decisions": only unit tests count for coverage; "code reached only by a property test counts as uncovered" |
| 19 | Gate-profile Ir deltas of ~1 % from inlining shifts | 252 | REWORD | canonical "a row moved in untouched code" entry, absorbs 365 and 398; `./x profile` no longer exists (x:1181-1230), use `./x perf` / callgrind |
| 20 | Cycle budget in a host register across chained blocks | 257 | MARK-LEGACY | a Cranelift result: the pinned spike measured the budget in `r15` with the own backend at s1 +0.1 %, "the +10 % lesson does not recur" (spikes/pinned.md:189-202; DEC R28) |
| 21 | Closed by the joint JIT design (2026-10-29) | 263 | MARK-LEGACY | closing reasons are Cranelift's; spikes/pinned.md:205-213 finds "6 argument registers" and "stores at exits" no longer hold; the lazy-flags item has new data in spikes/flags.md |
| 22 | Equivalence rigs with an infinite deadline | 272 | KEEP | |
| 23 | Orchestrator commits that mix ops/ and protected spec files | 276 | DROP | journal and orchestrator gone; "a corrected test is a commit of its own" (PR "A task" 1); `ops/` itself goes in feature 5 (milestone-process-tooling.md:29) |
| 24 | A clock net-change rule applied to the machine lines only | 281 | REWORD | "a rule with two users changes in both" is general; legacy names |
| 25 | Moving an effect from "at commit" to "at the quiet point" | 288 | REWORD | "a deferred effect survives every early exit" is general (facts/lessons.md:43-47); legacy names |
| 26 | A-tailless-stop attempt 1: spills in cold blocks | 295 | MARK-LEGACY | Cranelift's per-value compile cost; the own backend compiles a block 18x cheaper (spikes/backend.md:300); "measure spill stores in an ablation" stays as a general line |
| 27 | A-profiling-mode 1b attempt 1 (spec mismatch) | 302 | REWORD | check "X has none" against existing deps; goldens match the design example; legacy names |
| 28 | A-machdesc-5 attempt 1 (deviation recorded, not escalated) | 308 | DROP | PR "Catching design issues early" 7 (a hole found later goes to the design and the human) and AG rule 4; the API in question is legacy |
| 29 | Lessons 2026-10-30 | 315 | (bullets) | |
| · | slow-path trampolines in the host convention: callee-saved saves; no preserve_most | 316 | MARK-LEGACY | Cranelift (E2b in spikes/e2-slowpath.md:149-153 confirms); own backend saves only live caller-saved registers |
| · | gdbstub's Target owns the system; `managed` is 0BSD | 320 | MARK-LEGACY | DEC:185-188: first reason is legacy's design, second a license decision; revisit at the debugger feature |
| · | a count outside the core must survive every reinit | 322 | KEEP | |
| · | textually clean rebase breaks new code | 324 | KEEP | PR accepts it as a limit (clean rebase merges without a gate) |
| · | coverage: per instantiation; every `?` error path; const-only helper | 326 | FOLD | -> 659 (keep the fake-target technique as a line there) |
| · | per-site BTreeMap scan at Resume sites; resume test per dispatch | 328 | MARK-LEGACY | legacy tail-less stop |
| 30 | A-tailless-stop attempt 2 and e1 check | 331 | (bullets) | |
| · | `Step` niche in `Exit`: store-forwarding stall | 332 | FOLD | -> 218 (layout of hot enums) |
| · | e1 `Step::Resume`; `#[repr(u8)]` on `Step` | 335 | FOLD | -> 218 |
| · | perturbations that compile to identical code test nothing | 340 | KEEP | |
| · | S4.compile stayed at -4.83 %; not spilling the stopping op's result | 342 | MARK-LEGACY | Cranelift compile; legacy rule numbers |
| · | fixed 512 KiB spill area zeroed per runtime | 345 | KEEP | size buffers to need; callgrind counts `rep stosb` per byte |
| · | code-size compare at block identity 0 | 348 | KEEP | test-design trap |
| · | gate reuse key must hold every input | 351 | MARK-LEGACY | no result cache in the rebuild's gate (DEC R58: "not needed"); holds if one returns |
| · | never remove an implementer's worktree while queued for `./x merge` | 355 | DROP | merge queue gone; the merger removes temporary worktrees at merge (PR "Parallel work"; merger agent) |
| · | llvm-cov best instantiation; `./x cov-uncovered` hid it | 358 | FOLD | -> 659 |
| · | path-based stage skip list must grep for repo-file reads | 362 | REWORD | the gate tiers skip by path (PR "Tiers": tool tests "when a tool input changed"); the example (`test_failed.py`) is gone |
| · | callgrind delta in an untouched function: per-function self Ir | 365 | FOLD | -> 252 |
| · | one config file read from different refs | 367 | DROP | the gate reads all its data from the working tree (DEC R57; PR "How it runs: Workspaces") |
| · | growing `Op` or `Step` shows in the memory ratchet | 371 | FOLD | -> 377 |
| · | bare `(Instant, u64)` agenda key with a sentinel regresses | 374 | KEEP | Rust layout lesson for the rebuild's agenda (tournament tree); "Do not retry" |
| · | merging parallel arrays of different widths pads | 377 | REWORD | `size_of` lesson KEEP; the memory ratchet on `code_bytes` is legacy |
| · | `-C metadata` hash: a Cargo.toml change renames instrumented artifacts | 380 | KEEP | coverage tool trap |
| 31 | A-core-scs-followups 1: S_RETIRE_ST position too coarse | 384 | REWORD | position must not depend on run splits; count eagerly; close on error path: general; legacy names |
| 32 | A-gate-small-debt 2: net-diff filter on the protected history | 392 | DROP | protected history and sweeps gone; the oracle check is itself a net diff (PR "Oracle check"); relaxing a check is a process change for the human (PR "Changing the process") |
| 33 | A-lazy-timers L1 rebase round 4: a second caller changes inlining | 398 | FOLD | -> 252 |
| 34 | A-core-scs-followups 2: an exit kind is not an architectural fact | 404 | KEEP | "the engine reports candidates, the core decides" (facts/lessons.md:149-150) |
| 35 | A-machine-small-debt: implementer commit carried ops/ edits | 411 | REWORD | ops/ half gone (orchestrator; ops/ removed in feature 5); keep "never `git add -A` over files the task doesn't own"; `RegDesc.plain` half KEEP as "derive summaries" |
| 36 | A-machine-1b S6b: lazy Step converted at read time | 418 | KEEP | rule in facts/lessons.md:17-19; legacy names as example |
| 37 | A-machine-2 S2 part 2: lazy freshness flag | 425 | KEEP | |
| 38 | A-core-scs-followups step 3: L1 exclusive vectors | 431 | KEEP | |
| 39 | A-region-flags: flags as SSA inside loop regions | 437 | REWORD | Cranelift regions; the ceiling-first lesson holds; add spikes/flags.md (ceiling -8.7 %, sound hints reach 0-40 %); report path in ops/journal.jsonl is gone |
| · | **A-ws-accept-checks attempt 1** (bold bullet without its own heading) | 445 | REWORD | general: a rule signed as text -> the spec lists every clause; needs its own heading and tag `[tooling]`/`[spec]`; FIXUPs/escalation terms legacy |
| 40 | A-lockstep-clock: a dispatch-counted lockstep clock | 452 | MARK-LEGACY | legacy lockstep worker; the rebuild's first tier is a threshold interpreter (DEC R38 Q7; spikes/startup.md) |
| 41 | A-reactive-state phase 1: per-cell tracking | 458 | (bullets) | |
| · | per-cell tracking 3-35x slower | 459 | REWORD | general "measure a tracking mechanism on the hot rows before planning it" (facts/lessons.md:71-75) + MARK-LEGACY numbers |
| · | bit masks; access-path structure was the limit | 464 | REWORD | general "count operations per access first"; numbers legacy |
| · | watch filter at the take | 471 | MARK-LEGACY | legacy recorder; its rule ("decide 'does anyone care' at the write with one load") is general |
| · | inlining `take_in` into `LocalKey::with` | 478 | MARK-LEGACY | legacy recorder |
| · | drain ANDing every memo's mask | 482 | MARK-LEGACY | |
| · | deferring memo marking behind a pending mask | 484 | MARK-LEGACY | |
| · | llvm-cov best instantiation, closure-generic branch | 486 | FOLD | -> 659 |
| · | core's accesses before the instant's hardware actions; run up to `end` executes at `end` | 488 | MARK-LEGACY | legacy run loop; the rebuild's order is DEC R40.2 |
| 42 | A-reactive-state time spike: clock mux over unanchored forms | 492 | REWORD | rule holds (facts/lessons.md:20-24): a mux selects only anchored clocks; `#[continuous]`, `DP2-*` legacy |
| 43 | phase 2 part 5: route walk reading a model cell without its table | 501 | MARK-LEGACY | legacy recorder (`track::record_for`); tag `[tracking]` out of vocabulary |
| 44 | phase 2: trybuild compile tests in parallel nextest processes | 507 | KEEP | still trybuild + nextest; retag `[harness]` -> `[tests]` |
| 45 | phase 2 part 7c: an instant's open loses entries due before | 514 | REWORD | rule holds (facts/lessons.md:26-28): catch-up processes every change from its due instant; legacy names |
| 46 | phase 2 speed work: measured and reverted | 523 | (bullets) | |
| · | memo red streaks, served set, `#[continuous]` inline, run hook, `mark_word`, `edge_after` | 524-532 | MARK-LEGACY | legacy memo and recorder tuning; retag `[perf]` -> `[bench]` |
| · | `pgrep -f` wait loops (eight agents) | 533 | FOLD | -> 204 |
| 47 | phase 1b re-spike: register views | 536 | MARK-LEGACY | legacy register views; retag `[engine]` |
| 48 | phase 1b spikes: register image | 543 | MARK-LEGACY | legacy register image; general rule "the fast path is a few instructions; every indirection shows as 10-20 %" is in facts/lessons.md:110-124 |
| 49 | phase 1b parts: speed, measured and reverted | 564 | (bullets) | |
| · | `Grants::pending`, `register_walk`, route copy, `try_view`, formula case, closure seam | 565-574 | MARK-LEGACY | legacy routed path; retag `[perf]` |
| · | an allocation test on a tight loop needs ~5 ms warm-up | 575 | KEEP | the allocation-counter tests stay (CG "Runtime hygiene") |
| 50 | phase 3 spike and plan: measured and dropped | 577 | (bullets) | |
| · | batching instants into one run-loop exit | 578 | MARK-LEGACY | |
| · | field cells as 32-bit cells per word | 580 | MARK-LEGACY | absorbs 600 |
| · | slot-level cycle check rejects the UART loopback | 583 | KEEP | any static cycle check over event nets must accept a loopback |
| · | dropping a lane-celled block bit by bit | 584 | MARK-LEGACY | |
| · | polled lines read by a scan at each `on_event` | 586 | MARK-LEGACY | general "loop over what changed" (facts/lessons.md:191-193) |
| · | sampling an input the spec already synchronizes | 588 | REWORD | rule "the framework adds no synchronizers" (facts/lessons.md:182-184); absorbs 595; "protected" -> oracle tests |
| · | NVIC lines as framework-sampled inputs | 590 | MARK-LEGACY | |
| · | waking a noted input's model per change | 592 | MARK-LEGACY | |
| · | sampling the requester's acknowledge in the framework | 595 | FOLD | -> 588 |
| 51 | phase 3 parts: dead ends | 599 | (bullets) | |
| · | field cells, part 3.3 | 600 | FOLD | -> 580 |
| · | `dyn` host family for part build | 603 | MARK-LEGACY | |
| · | a trigger memo that reads no cells re-commits exponentially | 606 | KEEP | "changed" decided by value (facts/lessons.md:36-38) |
| · | register write whose field methods see the pre-write register | 608 | MARK-LEGACY | |
| · | `#[path]` on a child of an inline module | 612 | KEEP | Rust fact |
| · | whole-bus tap as the Harness access log | 614 | REWORD | the rebuild keeps a `Harness` (TG "L3"); "test the batched path" holds; legacy names |
| · | hand-written `ModelDef` leaves no-op regions | 616 | MARK-LEGACY | |
| · | llvm-cov best instantiation hides a branch on a type parameter | 618 | FOLD | -> 659 |
| · | stripping request types doesn't cut the Default Stubs' build cost | 621 | MARK-LEGACY | cost per generated `#[model]` module is a data point for the rebuild's macro |
| · | end work through a `#[model]` stream wired to its own input | 624 | MARK-LEGACY | |
| · | per-slice `Machine::snapshot` comparisons ~10 ms in debug | 626 | KEEP | differential snapshot tests go to the props class (TG) |
| · | wall-clock A/B on a host where other agents run callgrind | 628 | KEEP | canonical wall-clock-noise entry; absorbs 54; add spikes/backend.md:379-385 (SMT contention made a 7 % gap) |
| · | lone pins as consumers of their drive | 630 | MARK-LEGACY | |
| 52 | hardware-capture-fw | 636 | KEEP | all seven bullets hold for `hardware/fw/` (nextest profile, test_hw liveness, cortex-m-rt features, probe-rs halt, LED codes, llvm-cov closure generics, fake tools without children); 659 becomes the canonical llvm-cov entry |

### Proposed canonical entries after FOLD
- llvm-cov counts the best single instantiation per function and per test binary: line 659 absorbs 50, 81, 96,
  102, 111, 166 (coverage part), 194 (coverage part), 326 (with `?` error paths and the fake-target technique), 358,
  486, 618, plus Task B "coverage per crate copy".
- stale llvm-cov executables and artifacts: section 239 absorbs 231, 232 (second half); 380 stays separate (cause:
  Cargo.toml metadata hash) or joins it.
- a perf row moved in code the change didn't touch: section 252 absorbs 365, 398.
- hot enum and key layout (`size_of`, niches): 218 absorbs 332, 335; 371 -> 377.
- wall clock on a loaded host: 628 absorbs 54.
- build-time measurement: 55 absorbs 176.
- RM text and register-map tables: 12 absorbs 182.
- `pgrep -f` self-match: 204 absorbs 533.
- framework synchronizers: 588 absorbs 595.
- field cells: 580 absorbs 600.

## Task B: dead ends not in FAILED_APPROACHES.md yet

Each: proposed heading, tags, lesson, source. "Amends" means the content extends an existing entry instead of a new
one. Entries marked (optional) restate a rule the process or principles already carry; they add the evidence.

### From the spikes (specs/planned/rebuild/spikes/)
1. **A cap at the handlers' last write masks is unsound** `[periph]` `[machine]`. Capping a served value by the
   last write masks of the handlers misses a handler whose writes depend on its data (the core spike's cap case 21
   fails under it). Cap by static may-write sets derived from each handler's body. Source: spikes/core.md:17-18,
   :65-66; decisions.md:306, :341-342 (R40 item 11).
2. **Interest keyed on "line disabled" loses pulses** `[periph]` `[core]`. Skipping an output whose only consumer
   is a disabled interrupt line drops a pulse that rises and falls while disabled; a disabled Arm interrupt still
   pends on it. Interest may be off only while the interrupt is pending and inactive, or the producer answers
   "rose since t". Source: spikes/core.md:279-283; decisions.md:366-368, :383-384; spikes/mmio.md:70-71, :183-187.
3. **Interest decided by a scan per deadline; producers that schedule only while the line is low**
   `[machine]` `[bench]`. A scan of every device per deadline cost +2.9 k Ir per interrupt, more than the events it
   saved; conditioning a producer's next change on its current level cost a run exit per clear. Decide by one load
   and test of the enable, from an agenda. Source: spikes/mmio.md:178-185.
4. **Learning a speculated site flushes the whole code cache** `[jit]`. Each S-6 learned site in flash flushed the
   whole cache (13 flushes in two iterations), which looked like a steady-state recompile (F 206 k vs 21 k).
   Invalidate only the learning site's unit, or learn a unit's sites in one batch; measure past the learning
   phase. Source: spikes/core.md:285-289; decisions.md:363-365; spikes/mmio.md:219-220.
5. **A guard learned only at misses never learns words that don't expire** `[jit]`. S-6 learned at misses only,
   which never happen for a word that doesn't expire; carry sites from the interpreter. Source: spikes/mmio.md:221-222.
6. **Cranelift 0.136: a `preserve_all` function loses its return value** `[jit]` `[legacy]`. Its epilogue restores
   the saved return register (x86-64 and aarch64), silently, no verifier error; a `preserve_all` call with a result
   works. Not reported upstream. Source: spikes/e2-slowpath.md:177-181, :196; decisions.md:92, :95.
7. **Cranelift as the JIT backend** `[jit]`. Compile cost 1.07 M Ir per block (regalloc2 alone 482 k) against 59 k
   for a 2.5 k-line own backend, whose code was also 2.5-6 % faster on compute rows; Cranelift is out (R29).
   Source: spikes/backend.md:239, :300-302; decisions.md:100-107, :181-184. Amends 212: `opt_level = speed` also
   makes code slower (+2.4 to +8.7 % on three of four rows) at +37 % compile (spikes/backend.md:252-255).
8. **Copy-and-patch from Rust stencils** `[jit]` `[bench]`. Code 26-60 % slower than the own backend on compute
   rows, compile no cheaper (55.6 k vs 56.8 k per block), 64 k stencils, 4 min extra build per profile; flags
   can't cross stencils, holes don't fold into immediates. Trap: LLVM assumes a static's address is nonzero, so a
   hole of 0 folds wrongly. Source: spikes/stencil.md:9-12, :39-45, :189-201, :240; decisions.md:176-182.
9. **Fewer instructions without fewer cycles: a memory-form budget compare** `[jit-hot-path]`. `cmp qword
   [rdi+B], imm; jl` doesn't macro-fuse on Zen 4, so native's Ir gain didn't reach the cycles; removing
   `setcc`/`movzx` pairs cut 3.5 % of instructions but raised cycles 5 % in one run (unsettled). Check cycles on a
   quiet host before keeping an Ir-only win. Source: spikes/backend.md:386-402; decisions.md:113-115.
10. **Fuzzers at their default case count, and image oracles, miss backend bugs** `[tests]` `[jit]`. The 400-case
    default missed a signed-halfword bug that 30 000 cases found; the 44-image oracle missed a flag-sink bug that
    only the 30 000-case fuzzers found. Run backend fuzzers at 30 000 cases for a lowering change. Source:
    spikes/backend.md:86-90, :304; spikes/flags.md:228-237.
11. **Pinned guest registers beyond one or two on x86-64** `[jit-hot-path]`. A pin pays only when the value is
    computed into it (otherwise +1.4 to +2.8 %); with 5 callee-saved registers the gain is flat from N = 1 and
    falls from N = 3; r0-r3 pins win on matmult (-9.3 %) but lose on crc32 (+1.1 %, +5.6 % with the budget pinned).
    Source: spikes/pinned.md:16-23, :207-217, :260-262. Amends 257 and 263 (their closing reasons don't hold for an
    own backend: spikes/pinned.md:189-213).
12. **Packed NZCV and a QEMU-style lazy operand record on x86-64** `[jit-hot-path]`. Packed saves 0-1 instructions
    per full write and loses 4-5 per NZ or NZC write (crc32 about +9 %); the operand record stores as many words as
    today and can't hold a partial update. Packed is an arm64 question. Source: spikes/flags.md:28-31, :195-211;
    decisions.md:256-258.
13. **Cross-unit dead-flag hints and sinking flag stores into slow paths** `[jit]`. The ceiling of dead live-out
    flag stores is -8.7 % on CoreMark, but a sound hint reaches 0-40 % of them (exits before the overwrite need
    the flags); sinking in-unit stores into cold slow paths gains -0.2 to -1.1 %. Conditions from operands
    (-2.1 to -6.1 %) are where the gain is. Source: spikes/flags.md:13-26, :263-268. Amends 437.
14. **Dropping the interpreter tier** `[jit]`. Native compile at the first execution costs +58 to +64 % at start-up;
    compiling on a worker while the execution thread waits equals a main-thread compile at the second execution
    (no gain without compile-ahead); without the interpreter the loop-region former is gone (+15 to +41 % steady)
    or needs counters in compiled code (+4 to +7 %). Source: spikes/startup.md:13-27; decisions.md:569-576.
15. **Forcing served words into the run deadline ("idea 2")** `[jit-hot-path]` `[periph]`. Saves 4 Ir per read but
    costs a run exit per acting write that marks the word (net 1.4 Ir per poll), and gives wrong results for a word
    with a state-dependent read effect (COUNTFLAG, WRAP). Source: spikes/mmio.md:130-141; decisions.md:239-240.
16. **Memoization where each read follows a watched write** `[periph]` `[bench]`. Served values lose at one read
    per change: GPIO follow 762 against 534 Ir per access; break-even about 1.4 reads per change. Source:
    spikes/mmio.md:150-155, :163-166.
17. **A watched mark that scans the device's words** `[periph]` `[bench]`. 221 Ir per mark against 25 for a direct
    per-word expiry; precompute the field-to-words list (static dependents). Source: spikes/mmio.md:157-162;
    decisions.md:237-238.
18. **Unregistering an expired served copy at its first notification** `[periph]` `[bench]`. Cost +200 on the width
    row; never unregistering costs a notification per FIFO pop; mark at the first, unregister at the second.
    Source: spikes/core.md:270-273.
19. **A view and a delivery per pin** `[periph]` `[bench]`. About 125 Ir per changed pin (E with 16 pins 542);
    pins as register fields delivered from the write mask cost about 85, 50 of it the host attachment. Source:
    spikes/core.md:247-249, :274-277 (follow-up item 2).
20. **A FIFO's arrivals taken in by each of effect, view, and pop** `[periph]` `[bench]`. Three take-ins per pop
    (D 467 Ir); once per operation, with the next arrival kept as an instant, gave 341. Source: spikes/core.md:23,
    :160, :230-232.
21. **Model-wide expiry of a DMA's words** `[periph]`. A `CTRL` write expired every channel's served words (+450
    to +810 Ir per write); per-channel next changes expire only its own. The write cost then grows with the active
    channels (refresh and dry run loop over them). Source: spikes/dma.md:21-23, :120-137, :190.
22. **One mechanism for DMA page visibility** `[periph]` `[jit]`. Page flags win where the CPU rarely touches the
    transfer's pages (H periph 2.0 k vs 6.5 k per beat), the agenda per step where it touches them often (a CIRC
    ring on the stack page 286 k vs 566 k); break-even about 14 CPU accesses per step interval. Host page
    protection is out (R4). Source: spikes/dma.md:12-16, :61, :186-189.
23. **An unbounded dry run of a transfer schedule** `[periph]`. An infinite linked list or a CIRC ring cost a
    4 096-step dry run per prediction; bound it by closed forms. Source: spikes/dma.md:168-173.
24. **A transfer step made visible at its own instant** `[machine]`. A deadline at the step's instant s made the
    run loop spin (a hang); an access at s runs before the steps of s, so a step is visible from s + 1. Source:
    spikes/dma.md:158-159.
25. **An eager FIFO model (an event per arrival) with its interrupt off** `[periph]` `[bench]`. Lazy, H ring
    dropped from 9.9 k to 3.7 k and the kernel guard from 356 k to 94 k. Source: spikes/dma.md:174-175.
26. **In-run exception stops: an ungated hook and a partial compiled entry** `[core]` `[bench]`. The hook's call,
    not gated before building the bus context, cost +0.43 k per interrupt with the switch off; WFI alone loses
    0.1 k; a compiled entry covering only the no-fault path is a second mechanism. Source: spikes/irq.md:24-28,
    :36-38, :280-281.

### From decisions.md, facts/, process-tooling/, and the backlog
27. **Static whole-image translation** `[jit]`. Dropped (human): an image holds data, code runs from RAM and gets
    overwritten; compile ahead goes through the normal units only. Source: decisions.md:583-585.
28. **Splitting one single-core machine across threads** `[machine]` (optional, thin evidence). Doesn't pay;
    offload translation and host I/O instead. Source: decisions.md:600-601; R15 at :55-57.
29. **Poll fast-forward and loop-pattern detection** `[jit]`. A heuristic (R9); cross-instruction optimizations only
    for patterns proven common, exact on a miss, with their own oracle (R18). Source: decisions.md:45-46, :67-71.
30. **`SCCACHE_BASEDIRS` for Rust (sccache 0.18)** `[env]`. It does nothing for Rust: the Rust hash key includes
    the cwd, `CARGO_*` variables, and `OUT_DIR` as they are; base dirs apply to C and C++ only. Source:
    spike-native-cache.md:47-53; decisions.md:487.
31. **A shared compiler cache across worktrees** `[env]` `[bench]`. One shared sccache: 69 % hits, ~3 % saved;
    a fixed path per build (mount namespace): 100 % hits, 10 % (dev) and 15 % (gate) saved, because 216 test, bin,
    bench, and proc-macro units link and are never cached; Unicorn's cmake runs without a launcher and never passes
    through sccache. Plain native cargo without sccache (R50). Source: spike-native-cache.md:21-46, :62-65,
    :100-106; decisions.md:485-492.
32. **An sccache server started by plain cargo** `[env]` `[tooling]`. It starts in the agent's own cgroup (no cap,
    no nice) and lives until its idle timeout; a socket under `target/` fails on a fresh tree. Source:
    spike-native-cache.md:74-82; decisions.md:479-481.
33. **Python's tarfile `data` filter on the QEMU source** `[tooling]`. It rejects an absolute symlink in the QEMU
    archive; unpack with the `tar` filter. Source: decisions.md:636-637.
34. **Coverage regions count per crate copy** `[coverage]`. The unit-test lib copy and the integration-test lib
    copy are scored apart; a tool that merges the copies reports no uncovered line while the coverage check fails.
    Source: ops/backlog/code-quality.md:37 (`A-docs-sync-failed-approaches`). Proposed: a line in the canonical
    llvm-cov entry (659).
35. **A general incremental-computation library (salsa) on the access path** `[periph]` `[bench]`. salsa 0.28.5
    cost 10-25x the hand-written mechanism, holds locks on the hot path, keeps state outside the model, has no
    expiry. Source: facts/lessons.md:99-101.
36. **Declared write sets, and declared read sets per view** `[periph]`. Writers are hubs (one USART CR1 write
    changes 20 of 34 cells), so writer-side declared sets fail; static declared read sets (S-3b) cost a narrowed
    context per view in the model API and were replaced by reads recorded while a view runs (R35). Source:
    facts/lessons.md:83-85; decisions.md:259-267.
37. **A read cache before the time model** `[periph]`. Memoization without expiry doesn't pay for the hot reads,
    which depend on time: the register image before the time layer was P1 +13.7 %, P4 +8.1 %, no row faster; every
    memo went "direct". Source: facts/lessons.md:86-88, :115-117.
38. **Heuristics that switch memoization on and off** `[periph]`. Credits, red streaks, and direct-memo causes
    were added to win back speed lost by a finer mechanism and removed later; a symptom of tracking at the wrong
    granularity. Source: facts/lessons.md:89-93, :260-263.
39. **A dependency tree with cutoff inside a model** `[periph]` `[bench]`. The cheapest cutoff skipped nothing in
    any row's steady state and cost 12-13 Ir per action; flat marks are enough. Source: facts/lessons.md:97-98.
40. **Engine page sizes other than 4 KiB** `[jit-hot-path]`. 1 KiB pages cost s3_dma +28.9 %; 8 and 16 KiB pages
    s5_huffbench +15.9 % (a stack frame in the last page before unmapped memory pays the edge check). Source:
    facts/lessons.md:125-129. Amends 181.
41. **A disabled cache that still answers "hit"** `[periph]` `[bench]`. A disabled ICACHE answering "hit" cost
    s1_coremark +16.4 %: what takes no part must cost nothing, even per block. Source: facts/lessons.md:130-131.
42. **A u128 division per clock conversion** `[time]` `[bench]`. 6 per slot, `__udivti3` 90 Ir, about 80 Ir per
    interrupt; convert once per change of the clock. Source: facts/lessons.md:62-64.
43. **A per-access occupancy check for a rare condition** `[jit-hot-path]`. 24 Ir per action store (p4 +1.85 %);
    rare conditions go into the route's answer, at zero cost on the hit. Source: facts/lessons.md:162-164.
44. **Logging every slow access for replay** `[machine]` `[bench]`. 3.7 to 7.3 % on the MMIO rows. Source:
    facts/lessons.md:165.
45. **A posted store that copies the state** `[machine]` `[bench]`. 6.5 k Ir in one form, 59 k in a later one
    (`memcpy` and a full walk at landing); posts must stay off the paths no workload takes. Source:
    facts/lessons.md:166-168.
46. **A DMA's next slot as a planned event** `[periph]` `[bench]`. GPDMA planned its next slot before the requester
    lowered its request: a third instant per request (s3_timdma +15 to +36 %); derive the slot from the request
    lines. Source: facts/lessons.md:185-187.
47. **A separate progress call per exception sequence** `[core]` `[bench]`. p3 +8.7 %, s3_timer +11 %; running the
    sequence in the call that forms it cost -0.7 %. Source: facts/lessons.md:188-190.
48. **A per-operation loop over a model's width** `[periph]` `[bench]`. GPDMA has 1 526 cells; output arrays
    visited whole made s3_timdma +122 %; loop over what changed. Source: facts/lessons.md:191-193.
49. **Pulled reactions (debts)** `[machine]`. Eager reactions with the deadline lowered in place recovered 82 % of
    the pulled design's gain (s3_timer -14.7 %), so pulled reactions aren't needed. Source: facts/lessons.md:229-230.
50. **A speed budget per task below the layout noise** `[process]` `[bench]`. +0.1 % and +0.3 % per part sat below
    the ~1 % inlining noise and produced speed rounds on rows the part didn't target; the rule is 2 % (R14). Source:
    facts/lessons.md:290-291, :170-172; facts/process.md:192.
51. **Public API fixed word for word before its mechanism was measured** `[process]` (optional: principles and
    PR "Catching design issues early" 2 carry it). The time spike found 7 human questions in an API fixed before
    any measurement. Source: facts/lessons.md:293-295.
52. **Paper review rounds to settle a mechanism** `[process]` (optional: PR "Reviews end by rule" carries it).
    Plans reached 14-21 drafts and plan holes stayed flat over 6-10 rounds; a spike in place of a third round found
    12 real bugs. Source: facts/process.md:144-151, :212-214; decisions.md:346-347.
53. **A handler context whose only service is a `now()` token** `[periph]`. `Ctx`/`Now` (R37) had no service left
    once the instant lived in the operation record; handlers are plain `&mut self` (R39). Source:
    decisions.md:273-276, :319-320.
54. **Timeline forms for discrete state** `[periph]` `[time]`. `Step`, `Flag`, `Latch`, `Delayed`, and a
    register-composition builder went (R43): discrete changes are fields with triggers; only a running count and
    what derives from it is a timeline. Source: decisions.md:399-405.
55. **An open set of served-value forms** `[periph]`. R22 (forms addable anywhere) was superseded by R40.1: forms
    are closed in the framework; a behavior they can't compose becomes a new framework form with its brute-force
    oracle. Source: decisions.md:324-325, :606-607.

Skipped because an existing entry already says it: E2b's hot-path tax and "no preserve_most" (316, 318); a value
used in a cold block costs compile time (295); N and Z in one word lose N = Z = 1 (229); wall clock on a loaded host
(628, 54: backend.md's SMT-contention gap goes in as an amendment); Cranelift `opt_level` (212, amended by 7).
Skipped because AG rule 7 now carries it: the implementer's `pkill -f '^sleep 30$'` and `git rerere clear`
(decisions.md:632).

## Counts
Task A rows (sections classed whole, plus the bullets of split sections; the two range rows 524-532 and 565-574
count once each): KEEP 74, REWORD 56, MARK-LEGACY 43, FOLD 25, DROP 17 (215 rows). Task B: 55 entries (3 marked
optional), plus amendments to 181, 212, 257, 263, 437, and 628.
