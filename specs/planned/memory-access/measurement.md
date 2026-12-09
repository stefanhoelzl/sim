# Feature 7: the measurement of the path

Status: agreed by the human (2026-12-03); the design read folded in (2026-12-03); built
(drafted while 6b was built, principle 8).
Milestone: [memory-access](README.md). Concept: [concept.md](concept.md#the-fast-path); the report's contents:
[workloads.md](workloads.md#the-report). The code it cites is 21a8d89a9's. Feature 6b
([bench-peripherals.md](bench-peripherals.md)) adds what the runs need beyond it: the bench machine, its runner
`bench-machine-profile`, and `membench-registers` in `./x bench` and `./x bench-reference`; this feature's runs start
after 6b lands on the milestone branch.

Oracle tests: none; a study. The benchmarks' checksums and stored cycles hold on every build it measures.

## Goal
A report, `measurement-report.md` in this directory, from which the human decides the fast path (features 8 and on):
where the host instructions of every access go, which accesses a fast path could serve, and what bounds it, on every
benchmark, beside today's translator and the competitors. The product gains no code; the counting code runs on a
study branch that isn't merged (concept, "Decisions"; backlog `B-profiling-mode` is the lasting form). Done when the
report holds, for each of the 55 benchmarks (CoreMark, the 19 Embench kernels, and the 35 membench ELFs):
- the accesses, and the host instructions per access split into its parts ([The split](#the-split));
- per access site its targets and switches, per target and register its accesses, and the writes into translated
  code ([The counts](#the-counts));
- the window against today's translator's ([Today's translator](#todays-translator)), and the cost outside the
  accesses with the bound it sets;
- `./x bench-reference`'s wall-time ratios and peak memory, from runs on a quiet machine ([Wall time](#wall-time));
- the fast path's candidate ideas, ranked, each with its bound
  ([What the report hands over](#what-the-report-hands-over));
- the report's checks pass ([Tests that decide "done"](#tests-that-decide-done)), and `./x gate` passes on the tip.

## Public API
None. Crate interfaces: none merged.

## How it works
```text
 product at the tip ──► ./x bench (callgrind) ──────────────► numbers.toml, the window
       │
       └──► + line tables ──► callgrind ──► inline chains ──► split.py ──► the parts per access
 study branch ──► site word + probe in helper ──► runner ──► counts.tsv ──► sites.py ──► sites, targets
 865aa8648: ./x bench, its block maps ──────────────────────► today's translator, its inline path
 ./x bench-reference --all, quiet ──► reference.json ──► quiet.py ──► ratios, memory
                                       all of it ──► rank.py ──► the ideas, ranked
```
Three sources, each reproducible from a commit and a command: the product at the milestone tip, unchanged, for every
cost; the study branch, for every count that needs an access's address; `./x bench-reference`, for wall time. The
scripts (`split.py`, `sites.py`, `quiet.py`, `rank.py`) are committed in `measurement/` beside the report and run with
`uv run --no-project python -I`; their inputs and outputs stay in `target/scratch/f7/`.

The steps, in order:
1. **The spike:** the split ([The split](#the-split)) on CoreMark and on `membench-registers`' `status` kernel alone.
   It passes when each has under 5 % of its access cost unattributed; until it passes, no full run starts.
2. The split and the counts on every benchmark, and today's translator's numbers.
3. The wall-time rerun, once the machine is quiet ([Decisions](#decisions)).
4. The ranking and the report.

### The split
The product's own counts, with no change of code: the speed check's runner (`profile`, and 6b's
`bench-machine-profile`) built with `CARGO_PROFILE_RELEASE_DEBUG=line-tables-only` in a target directory of its own,
under counts.py's callgrind command (counts.py:301-302), which dumps per instruction. The accesses are the executions
of `call rax`, exactly.

**Generated code.** The block map gives the blocks' bytes (counts.py:80-93). A call site runs from the instruction's
first flag store to the `jc` (exec/block.rs:745-773), with the code test after a store instruction; its instructions
fall into the parts by the table below, matched by mnemonic and operand. The flag stores are the state stores of
`before_access` (translate/memory.rs:63-68), told by the map's `field` offsets. The `lea rsp` of the saves moves by
8 (block.rs:754, :765), the stage's by `STAGE`, 64 (translate/memory.rs:17, :122, :152).

**Rust.** Callgrind gives each instruction only its innermost line, so inlined `std` and `core` code lands outside
every part's range. `split.py` maps each executed address through its inline chain (`addr2line -i`, or
`llvm-symbolizer --inlining`, on the line-table build) to the innermost frame inside a part's range, and counts only
the instructions under `helper`'s call tree. An instruction whose chain reaches no part's range is **unattributed**.
The helper's prologue (its pushes at entry) and epilogue (its pops before `ret`) are told apart by mnemonic.

| Part | Generated code (exec/block.rs, translate/memory.rs) | Rust (native.rs, memory_map.rs, memory.rs) |
|---|---|---|
| the register saves | pushes and pops of `layout.saved`, `lea rsp` by 8 (block.rs:748-769) | `helper`'s prologue and epilogue |
| the call | the store's operand moves (memory.rs:103-112), `mov ecx, edx` (block.rs:738), `mov esi`, `mov edx`, `mov rdi`, `mov rax`, `call rax`, `bt`, `jc` (block.rs:757-771), the load's `movsx` (memory.rs:74-77) | `helper` (native.rs:377-393), `access` (:307-319), `result` (:359-368), `reach`'s branch on the direction (:348-349) |
| the flag stores | `before_access`'s state stores (memory.rs:63-68) | none |
| the instant | none | `instant` (native.rs:323-333) |
| the alignment | none | `Armv8m::align` (translate/mod.rs:561-563) to `align` (memory_map.rs:26-33); `Pieces::split`, `until`, and `pieces` (memory.rs:611-660); the loops over the pieces in `Soc::read` and `::write` (memory.rs:891-937) |
| the lookup | none | `Soc::route` (memory.rs:956-964); `Described`'s `SocState::read` and `write` (memory.rs:531-542), the function pointer's call |
| the target's function | none | the model's `read` or `write`, under that call |
| the code test | `cmp`, `jne` after a store instruction (block.rs:779-784) | `reach`'s key compare (native.rs:351-355), the marks' test (memory.rs:926), `write_marked` (memory.rs:940-954) |
| the stage | an LDM's `lea rsp` by `STAGE`, the words' addresses, and their stores to the stage (memory.rs:120-139) | none |

The parts are the seven of [workloads.md](workloads.md#the-report), the code test, which feature 5b added, and the
stage, which today's translator has too (translate/memory.rs:222, :252 at 865aa8648). The report gives the table
again at the study branch's cut, the commit whose lines `split.py` reads.

### The counts
The study branch, `memory-access-f7-study`, from the milestone tip after 6b: each call site stores its guest pc to
a context word before the call. The probe records each call in `helper` (native.rs:377-393), which sees the context;
`Soc::read` and `::write` don't, so `helper` puts the site in a thread-local, from which the probe records each piece
where `Soc` routes it. Calls and pieces are counted apart, since a refused access has no piece:
- per site: its accesses, its targets, and its switches (an access to another target than the site's last);
- per target and offset: reads and writes, which for the bench window are the registers; unaligned accesses and
  their pieces; refused accesses;
- writes into translated code: those to a target whose code flag is set, those over a mark, and those that changed
  code (memory.rs:926-954); per page of 1 KB and 4 KB, the writes to a page holding a mark, for the page table's
  bound.

The probe writes `counts.tsv` at the window's end into the runner's working directory, beside `out.bin`:
`target/scratch/f7/counts/<benchmark>/`. Nothing on the branch changes what the firmware observes. Its costs are
never read; only the product's are. The branch is kept, unmerged and unpushed, and the report names its tip
([Decisions](#decisions), 4). The profile runner fails on any flush (examples/profile.rs:148-153), so no benchmark
changes code inside its window. 5a's `code-self-modifying` does: the study branch counts it with the `profile`
runner's flush check removed, since the counts don't read the block map; its `counts.tsv` is
`target/scratch/f7/counts/code-self-modifying/counts.tsv` (not kept).

### Today's translator
`./x bench 865aa8648` compares the tip with the numbers of today's translator, the 20 benchmarks and the two data
mixes with their kernels; the tools there equal today's (`bench/numbers.toml`, `[tools]`). `membench-code`'s
baseline is 741e5e2e3's file and `membench-registers`' 6b's commit, as the [milestone](README.md#goal) sets them.
**The cost outside the accesses** is the window less the accesses' parts, in instructions, failed forwardings, and
the estimate, counts.py's weights (counts.py:21, 0.259 cycles per generated instruction and 11 per failed
forwarding). It bounds every fast path: with accesses free, the window is that cost, and where its rise over the
baseline exceeds 2 % ([Decisions](#decisions), 6), no fast path of accesses reaches the target on that benchmark.

### Wall time
`./x bench-reference --all` on a quiet machine, every simulator and benchmark: sim's entries are stale since feature 4
(its runner's hash keys them, reference.py:41-45), and `membench-code` and `membench-registers` have no entry, the
first waiting for a quiet machine (5b's "Changes by the author", 4). The held competitors' runs aren't quiet
either: over their 456 runs, the recorded busy time on other CPUs has a median of 134 % of one CPU and a 90th
percentile of 286 %, the load average a median of 3.6 ([Decisions](#decisions), 1). The ratios of 865aa8648's file,
today's translator against the same competitors, stay beside the new ones. Peak memory is the table's column, VmHWM,
read today at the start trigger (core.py:139), before the window's translations and marks are touched
([Decisions](#decisions), 2).

### Probes
A probe, an ELF that isolates one mechanism, runs only on the study branch, where the split leaves a cost unexplained:
a benchmark whose unattributed share exceeds 5 % of its access cost, or two benchmarks whose cost per access differs
by over 20 % at a like mix of widths, targets, and pieces. Each probe's source and result go in the report; the
probe stays on the branch.

### What the report hands over
The concept's ideas ([concept.md](concept.md#the-fast-path)), and those the counts suggest, each with the accesses it
serves, the host instructions it removes, and its bound:
- **Grants checked per site:** a site serves its access inline while it hits the range its last target granted; a
  switch, an unaligned access, or a write to a target with code takes the path. Cost per served access: today's
  inline path, counted from 865aa8648's block maps (`target/bench/counts/<benchmark>/map` and `callgrind.out` of
  `./x bench` in a worktree at 865aa8648): `before_access`'s stores, `check_alignment`'s test, the region's base load,
  `lea`, `cmp`, `ja`, and the access (translate/memory.rs:95-200 at 865aa8648). A per-site grant also needs its range
  at run time, from a slot or from patched code; the report adds one load of the slot per served access, an estimate.
- **A page table:** every access to a granted page inline, whatever the site's history; bounded by the pages that
  hold marks (writes) and by the bench window (side effects). Cost per served access: the grant's, plus the entry's
  load and test, an estimate; a spike in the page table's feature, among features 8 and on, measures it.
- **Register descriptions:** the bench registers whose class (bench-board.md's Behavior column) is storage served
  inline, the others on the path; RAM and flash as storage, which makes it a page table's superset.
- **An event per access** (concept.md:211), deferred or immediate, as the step before register descriptions: the
  accesses it serves and the cost it removes from the path.
- **SAFIREFUZZ's** handling of memory and peripheral accesses (concept.md:213-214, `usenix-sec23-seidel-safirefuzz`
  in sources/manifest.toml:659), read from the paper, as an idea of its own.

Each idea's estimate is the cost outside the accesses, plus the served accesses at its cost, plus the rest at the
path's measured cost per target: the common parts per access, plus the split's target-function cost of the target's
model divided by the study's accesses to that target. Each idea and the bound give the window's instructions, the
failed forwardings, and the estimate side by side. The ranking is by the windows over all benchmarks, with the count of
benchmarks inside 2 % of their baseline by [Decisions](#decisions), 6, and each idea's open questions from the
concept. The report recommends no design (concept, "Decisions"); the human decides.

## Tests that decide "done"
The report's checks, each with its command in the report:
- **The same code.** The line-table build's window equals `bench/numbers.toml`'s `generated` plus `rust` for every
  benchmark, exactly; otherwise the report gives the difference as the split's error.
- **The split adds up.** Per benchmark, the parts and the unattributed sum to the call sites' generated instructions
  plus the helper's inclusive cost; the unattributed share is under 5 % of the access cost, or a probe explains it.
- **The counts are the product's.** The study branch's calls per benchmark equal the executions of `call rax` in
  the product's run; its benchmark tests pass with their stored cycles; two runs give byte-identical `counts.tsv`.
- **The bench registers.** The study's accesses to the bench window of each `membench-registers` kernel equal the
  accesses per call that 6a's report measured on QEMU
  ([its sizes](bench-peripherals-competitors-report.md#the-sizes-and-the-mix)) times the gate build's calls, the
  main's accesses apart.
- **Quiet runs.** `quiet.py` finds the runs of `bench/reference/reference.json` that the ratios use inside the
  agreed bounds ([Decisions](#decisions), 1) and no benchmark with a "?" (its own two sets of runs apart by over
  `AA_LIMIT`, reference.py:120-133); `./x bench-reference` on the live machine afterwards prints "0 of N entries
  run", so no entry is stale; `reference.json` is committed with the report.

## Risks
- Line tables may change the code LLVM emits; the first check catches it, and the report's numbers then carry the
  difference.
- LLVM merges instructions of inlined functions and gives some line 0; the spike and the unattributed share bound it,
  and a part whose instructions mix with another's is reported as their sum.
- Instructions aren't cycles: a `call`, a `ret`, and an indirect call cost more cycles than their count says. The
  estimate weighs only the failed forwardings beside the instructions; wall time is the only cycle view
  (`FAILED_APPROACHES.md`, "Wall clock on a loaded host"); per-part cycles from `./x perf` would need the quiet
  machine too, and the report takes none.
- The call site's shape is matched by pattern; the check against the executions of `call rax` catches a missed site,
  not a misread flag store. The emitter's order (translate/memory.rs:63-68, exec/block.rs:745-773) is the assumption.
- `./x bench 865aa8648` refuses the whole comparison if a common benchmark's ELF changed since (bench.py:77-85). 5a's
  report found the ELFs unchanged at bdc28e221; only 6b's remain unchecked against 865aa8648. Fallback:
  `rank.py` reads both files per benchmark.
- A quiet machine: `./x bench-reference --all` makes 990 runs, 55 benchmarks on five simulators (sim's 6 runs and
  each competitor's 3), with no other worktree's build, gate, or agent running; the runs wait for a time the human
  sets. The laptop's CPU sat at 90 to 100 °C and 2.9 to 4.8 GHz over the held runs; the A/A check (`AA_LIMIT`,
  reference.py:31) is the guard.
- The study branch's line numbers follow 21a8d89a9; 6b moves `testing.rs` and the runners, so the branch is cut after
  6b, and the report cites that tip.

## Mechanisms added, each with what it replaces
- The report and its four scripts: none. The study branch and its probe: none merged; backlog `B-profiling-mode` is
  the lasting form.
- The peak memory read at the stop `2` ([Decisions](#decisions), 2) replaces its read at `1`.

## What it deletes
Nothing.

## Decisions
The human's, 2026-12-03: the draft's recommendations 1 to 5 below, as written, with 1's bounds replaced by a later
decision of the same day; and when the full rerun starts: the lead watches the machine and starts it once the CPUs
have been less than 20 % busy for more than 30 minutes without a break (the 1-minute load average below 0.2 times
the CPU count, 3.2 on this 16-thread machine, sampled each minute), with nothing of the repository's running. Only
the first pass started after that logged wait; the later passes started on the human's word that the machine was
idle, and the human accepted the reference file on that basis (2026-12-03), since every run the ratios use passes
`quiet.py`'s bounds.
1. **What "quiet" is, and its check.** Recommended: the lead starts the run with nothing else of the repository's
   running, on mains power, with the machine key of the held entries (core.py:191-206); `quiet.py` then reads the
   figures `core.measure` records per run (core.py:103-167) and passes a run with the other CPUs at most 25 % of the
   whole machine busy (25 % times the CPU count in `core.measure`'s percent of one CPU: 400 % on this 16-thread
   machine), the pinned cores' SMT siblings at most 10 % of one CPU, and no "?"; the bounds apply to the runs the
   ratios use (each competitor's best run, sim's best of the runs 1, 3, and 5), not to every run; a benchmark with a
   failing run is run again with `--all --benchmark`. Why: the tool records these figures but refuses nothing
   (reference.py:12), and the held competitors' medians, 134 % and 13 %, show what a busy machine gives; the bounds
   are a report's, not a gate check. The human's bounds of 2026-12-03 replace the draft's 25 % of one CPU and 5 %,
   which sat below this machine's idle floor (71 % of one CPU on CPUs 0 to 11 with nothing running).
2. **Peak memory at the window's end.** Recommended: `core.measure` reads VmHWM at stop `2` in place of `1`, committed
   in this feature before the rerun: the read (core.py:139), the messages of `peak_memory` (core.py:49, :52), the
   docstring of `measure` (core.py:104-107), bench-tools.md:48-49, and a tool test that the peak is read at `2`
   (test_wall_time.py:57-59 checks only over 1 MB). Why: at `1` sim's 3.3 to 4.3 MB miss the translations and the
   marks touched in the window; core.py's hash keys every entry, which `--all` reruns anyway.
3. **The split from the product, not from a branch.** Recommended: line tables on the unchanged product, as in [The
   split](#the-split). Why: `#[inline(never)]` per part, the alternative, adds the calls it would measure, and
   [FAILED_APPROACHES.md](../../../FAILED_APPROACHES.md) ("A row moved in code the change didn't touch") shows how
   inlining shifts a count.
4. **How the study branch stays reproducible.** Recommended: the branch `memory-access-f7-study` kept unpushed and
   unmerged until the fast path's features are built, its tip in the report; no patch committed, as workloads.md has
   it. Why: the counts then rerun from a commit, and the lasting form is `B-profiling-mode`.
5. **The ranking's form.** Recommended: the ideas ranked by the windows' sum against the baselines', with each
   benchmark's estimate and its bound, and no recommended design. Why: the concept leaves the choice to the human,
   and the 2 % target is per benchmark.
6. **What the 2 % target measures.** The human (2026-12-03): the larger of the estimate's and the instructions'
   rise, as `tools/gate/speed.py:40-50` judges.

## Changes after the design read
The lead's, 2026-12-03, from this feature's design read; each rewrites the section it names:
- The split maps each address through its inline chain and counts only `helper`'s call tree; a spike on CoreMark and
  one `membench-registers` kernel is the first step ([How it works](#how-it-works)).
- One table places every part at its lines, the generated call site from the first flag store to the `jc`, the
  stage a part of its own ([The split](#the-split)).
- The grants' served cost is counted from 865aa8648's block maps, a per-site slot's load an estimate; the page
  table's cost is an estimate a later spike measures; an event per access and SAFIREFUZZ join the ideas; the rest
  is priced per target ([What the report hands over](#what-the-report-hands-over)).
- The bound and the ranking give the estimate and the failed forwardings beside the instructions; what the 2 % target
  measures waits for the human ([Decisions](#decisions), 6).
- The probe sits in `helper` and records calls apart from pieces; `code-self-modifying` has its runner and its
  `counts.tsv` ([The counts](#the-counts)).
- Decision 2 names its files and its tool test; the staleness check is `./x bench-reference`'s count; the held
  figures are the competitors' 456 runs; only 6b's ELFs stay unchecked against 865aa8648.

## Commits not kept
The commits this note names that neither main nor memory-access holds (21a8d89a9, 865aa8648, 741e5e2e3 and bdc28e221)
were prototypes, spikes, baselines, or states before a rebase; they weren't kept, and the numbers here stand.
