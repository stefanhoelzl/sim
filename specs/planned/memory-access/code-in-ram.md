# Feature 5b: code in RAM

Status: built (741e5e2e3), its marks and key reshaped by feature 12 ([bus.md](bus.md)), its marks replaced by feature
14's range per target and its rule of the same bytes dropped ([code-tracking.md](code-tracking.md)); agreed by the
human; the
design read's ten findings folded in, accepted by the lead (2026-12-03). Milestone: [memory-access](README.md).
Concept: [concept.md](concept.md), whose sections "Executable memory", "The helper", and "Code that changes" this note
builds without repeating them. It builds on feature 4's helper ([helper.md](helper.md), built in a8f587371) and runs
feature 5a's firmware
([code-in-ram-firmware.md](code-in-ram-firmware.md), built in e94386c48). The code it cites is f8faf8e14's.

Oracle tests: e94386c48 `bench/firmware/code-in-ram/` `bench/firmware/membench/expected.txt`

Oracle tests: a8f587371 `tests/vectors/thumb/` `crates/sim-isa-armv8m/tests/isa/main.rs`
`crates/sim-model-cortex-m/tests/benchmarks/` `bench/firmware/coremark-port/expected.txt`
`crates/sim-engine/tests/props/main.rs` `crates/sim-model-cortex-m/tests/unit/end_to_end.rs`

## Goal
Code runs from RAM, and a write that changes translated code takes effect at the next instruction, at every slicing.
RAM is executable memory, the framework marks the halfwords it translated, and the translator's fetch reads through
`ExecutableMemory::peek` with no `Code` trait between. Done when:
- the CPU-only machine's RAM has a `peek`, and nothing stops at a fetch from RAM: `StopReason::Unsupported` and
  `FaultKind::NotExecutable` are gone, and so is the `Code` trait;
- `code-ram-loaded` and `code-self-modifying` print their lines of 5a's `expected.txt` on sim, in one run and in runs
  split at every cycle, and the nine ELFs of `membench-code` print their lines;
- the nine ELFs of `membench-code` are in `common.BENCHMARKS`, `./x bench`, the benchmark tests with their stored
  cycles, and `./x bench-reference`;
- `./x bench --write` writes `bench/numbers.toml` anew, the nine ELFs' baselines among its numbers
  ([workloads.md](workloads.md#the-benchmarks)), and no existing benchmark's window rises more than 0.5 % over
  a8f587371's ([Speed](#speed));
- the oracle tests of feature 4 pass with their data and assertions unedited, but for the lines that read memory
  through `Code`, benchmarks/main.rs:25 and :69 (feature 3's oracle) and end_to_end.rs:10, the fetch from RAM that
  runs, end_to_end.rs:215-225, and the clones through one translator, props/main.rs:383 ([Decisions](#decisions));
- `./x gate` passes.

## Public API
None. `ExecutableMemory` stays word for word; `Ram`, which implements it after this feature, is a crate interface
([models.md](models.md#crate-interfaces)).

## Crate interfaces
- `Ram` implements `ExecutableMemory`: `peek` equals a read, as `Flash`'s does.
- `Soc::peek(&self, addr: u32, width: Width) -> Result<u32, Fault>`: the route and the target's `peek`, with no mark;
  for the reset's vector reads and the harnesses. `Soc::fetch(&mut self, addr: u32, width: Width) -> Result<u32,
  Fault>`: the same, and it marks the halfwords it read; for the translator only. Both in place of `impl Code for
  Soc` (memory.rs:799-815). A route miss and a target without `peek` both give `FaultKind::Bus`.
- `Soc::marked(&self, addr: u32) -> bool`: whether the halfword at `addr` is marked; the read-only seam of the marks,
  for the translator's tests, the marks' tests, and the invariant `marks-cover-cache`.
- `Soc::code(&self) -> CodeKey`: the key of the code the `Soc` holds ([How it works](#how-it-works)). `CodeKey` is
  `Copy` and `Eq`, and has no constructor outside `sim::memory`.
- `Translate::translate` and `translate_first` take `soc: &mut Soc` in place of `code: &impl Code` (block.rs:181,
  :189); `Armv8m::reset` takes `&Soc` (reset.rs:29).
- `BlockOut::changed(pc, cycles, word)`: after a store instruction, the test of the context's `changed` byte and its
  cold path, which writes `word`, the next boundary's, to the context beside the pc and exits to `pc` with
  `ExitReason::CodeChanged`; `Layout.changed` and `Layout.word`, the offsets of the byte and the word.
- The engine completes the state on `CodeChanged` with `Translate::stopped` and the word, as on a stop
  (lib.rs:441-446): after a store, every flag is in its word, so no host flag is needed.
- `Effects::writes_memory`, an effect bit beside `memory` (effects.rs:85): the instance writes memory.
- `Armv8m::exception_for` returns an `Exception`, not an `Option`: no fault is left without a guest exception
  (reset.rs:50-68).

## What each item becomes
| Today (f8faf8e14) | Becomes |
|---|---|
| `Code`, memory.rs:127-134; `impl Code for Soc`, :799-815 | `Soc::peek` and `Soc::fetch` |
| `FaultKind::NotExecutable`, memory.rs:100; the module doc's fetch from RAM, :44-46; `AccessKind::Fetch`'s doc, :108 | deleted: a target without `peek` answers `Bus`, IBUSERR on a fetch (concept, "Executable memory"); the doc's fetch from RAM reads; `Fetch` names `Soc::fetch` |
| `exception_for`'s arm `(NotExecutable, _) => None`, reset.rs:66 | deleted; the function returns `Exception` |
| `StopReason::Unsupported`, cortex-m lib.rs:71, :283-284 | deleted: every fault is a guest exception |
| `CPU_ONLY`'s SRAM `peek: None`, testing.rs:55 | `Some(\|m, offset, width\| m.sram.peek(offset, width))` |
| the translator's `fetch`, translate/mod.rs:388-399: `executable`, then `Code::fetch` | `executable`, then `Soc::fetch` |
| `reset`'s `code.fetch`, reset.rs:38-39 | `Soc::peek` |
| the test seam `Recorder`, translate/tests/flag_words.rs:314-324 | `Soc::marked` after the translation |
| `Code` in the benchmarks', the examples', and the tests' memory reads (benchmarks/main.rs:25, :69; examples/shared/halt.rs:3, :14; end_to_end.rs:10; run.rs:222; models.rs:6) | `Soc::peek` |
| the invariant `translator-runs-one-code`, sim-engine lib.rs:626-630 ([helper.md](helper.md#invariants-not-enforced-by-types)) | deleted: its exit, a key of the code, is `CodeKey` |
| `Translator::run` and `run_with` (sim-engine lib.rs:631-639, :365-390) | one key check at the top of `run_with`'s loop, before `block()` and `once`, which the run's entry passes before `resumed` too |
| `ended`'s reasons that go on (lib.rs:609-620) | also `CodeChanged` |
| `Emitter::instruction`, emitter.rs:180-188 | after `advance`, `BlockOut::changed` where the instance's `writes_memory` is set |
| the helper's answer (helper.md, "How it works") | unchanged; the helper sets the context's `changed` byte when the `Soc`'s key changed in its write |
| `Soc`'s `Clone` and `PartialEq`, memory.rs:782-797 | a clone takes a fresh key and no marks; equality ignores the key and the marks |
| `Soc::state_mut`, memory.rs:721 | also takes a fresh key and clears the marks |

## How it works
```text
 translator ──► executable ──► Soc::fetch ──► route ──► peek ──► mark the halfwords
                                                  target's code flag set
 store ──► helper ──► Soc::write ──► each piece: write ──► flag? ──► marked? ──► bytes changed?
                                                                                │ yes
         changed byte ◄── helper ◄── fresh CodeKey, marks and flags cleared ◄───┘
 after the store instruction: changed? ──► exit CodeChanged ──► engine: Translate::stopped, go on
 every return to Rust: core's key == cache's? ──► no: flush, clear changed, the cache takes the key
```
- **The marks** are the framework's, in the `Soc` beside its table of windows: per target with a `peek`, one bit per
  halfword of its window, and one flag, set at the first mark. `Soc::new` allocates them, so that no run allocates:
  for the CPU-only machine 128 KB for the flash's 2 MB and 48 KB for the SRAM's 768 KB. `Soc::fetch` marks each
  halfword it reads; the reset's reads and the harnesses' use `Soc::peek` and mark nothing. A target without code is
  one flag test per written piece; data beside code has no mark.
- **The write's test.** `Soc::write` (helper.md, "Crate interfaces") routes each piece and, for a target whose flag
  is set and whose marks cover a byte of the piece, peeks the piece before the target's write and after it. If the
  bytes differ, the `Soc` takes a fresh `CodeKey` and clears every mark and every flag of every target: the whole
  translation cache goes, so no mark describes it any longer. A write that leaves the bytes, a `Flash` that ignores
  the write among them, changes nothing. The pieces after a change are written as usual; a later piece's fault
  leaves the key fresh.
- **The key.** A `CodeKey` is a number from one counter for the whole process, a `static AtomicU64` in
  `sim::memory`, which model code can't reach; `Soc::new`, a clone, a change of code, and `state_mut` take one. Two
  `Soc`s with one key hold the same code: neither changed its code since one was cloned from the other, or since the
  number was taken. `state_mut` takes one because a harness can write any byte through it, unseen by the marks. The
  engine keeps the key its cache was translated for; its first run takes the core's key without a flush. The key is
  never observed by firmware, so the counter's values don't break determinism.
- **The key check.** At the top of `run_with`'s loop, before `block()` and `once`, the engine compares the core's key
  with the cache's; if they differ, it flushes the whole cache as a full arena does (lib.rs:273-279), clears the
  context's `changed` byte, and takes the core's key. Every return to Rust passes there, and the run's entry passes
  it before `resumed` looks for a cached block. One check serves a new core, a clone, a store that faulted after it
  changed code, and an exit from a span's block run by `once`, and it makes sharing a translator between cores safe.
  A flush inside a chain is handled already: `chain` patches nothing when the flushes changed (lib.rs:556-568).
- **The helper** reads the `Soc`'s key before and after `Soc::write`; if it changed, it sets the context's
  `changed` byte. Its answer to the code stays the value or the fault.
- **The end of the instruction.** In `Emitter::instruction`, after `advance`, an instance whose `writes_memory` is
  set gets `BlockOut::changed` with the word of the next boundary: `cmp byte [r15 + changed], 0; jne` to a cold
  path. The cold path gives back the block's cycles after the instruction and exits to the next pc with
  `ExitReason::CodeChanged` and that word. The engine completes the state with `Translate::stopped`, as a stop at
  that boundary does, and `ended` lets the run go on to the key check. An `STM` or `PUSH` finishes all its stores
  first, as the concept asks, since the test follows its last. A store that faults leaves by its fault exit; the key
  is already fresh, so the next key check flushes.
- **Slicing.** The exit is at the instruction's end, before the boundary where a stop may be diverted, so a run that
  stops at that boundary and one that runs on both start the next instruction from a fresh translation.
- **membench-code**, its eight kernels and its mix, runs on the CPU-only machine as `membench-system` does; their
  code and literal pools sit in the SRAM, so their loads of constants go to RAM and their fetches mark the SRAM. The
  benchmark tests read their lines from `bench/firmware/membench/expected.txt`, with their stored cycles.

## Tests that decide "done"
- Oracle tests: the lines under the status. The test firmware of 5a on the CPU-only machine, in a test beside the
  benchmark tests: its lines of `expected.txt` ([5a's line format](code-in-ram-firmware.md#the-test-firmware)), in
  one run and in runs split at every cycle of its window (5a keeps each window under about 20 000 instructions), the
  core's end state and all of memory equal between the two. The nine ELFs of `membench-code`: their lines and stored
  cycles, as every benchmark.
- Changed expectations of other authors' tests, drafted by the author ([Decisions](#decisions)):
  - a fetch from RAM runs (cortex-m run.rs:222-236, end_to_end.rs:215-225);
  - the cases of `NotExecutable` become `Bus` or go (isa tests/unit/bus.rs:39, :62, kinds.rs:100; sim
    tests/unit/models.rs:528-537, :597-599; cortex-m lib.rs:375-400);
  - the recording seam reads `Soc::marked` (flag_words.rs:314-357);
  - the engine tests that run clones through one translator, whose fresh keys flush it, each run the same core on or
    assert that the resume was taken: stops.rs:51-56, :77-87, :733-760, :893; conditions.rs:91; props/main.rs:383;
    one_code.rs, whose module doc and core of other code follow the key.
- New, the author's first commit:
  - `Ram`'s `peek` at each width, the first and last offset, equal to a read;
  - the marks, through `Soc::marked`: `Soc::fetch` marks the halfwords it read and `Soc::peek` none; a write to an
    unmarked halfword beside a marked one keeps the key; a write of the same bytes keeps it; a byte, a halfword, a
    word, and each piece of an unaligned word over a mark change it; a write to `Flash` over a mark keeps it; a change
    clears every mark and every flag;
  - the key: a clone's and `state_mut`'s are fresh, equality ignores it, the first run takes it without a flush, and
    a second core of other code through one translator runs its own code with no full arena;
  - the next instruction: a guest store into the instruction right after it, with no barrier, runs the new
    instruction, also inside an IT block and as a block's last instruction; an `STM` whose first store changes code
    writes all its registers and its base first; a store into the running block's own earlier code takes effect at
    the next pass; a store that changes code inside a span's block, run by `once`; each in one run and split at every
    cycle;
  - the engine: `CodeChanged` flushes once per change, `stats.flushes` counts it, and a write of the same bytes
    flushes nothing; a split store whose first piece changes code and whose second piece faults gives exactly one
    flush;
  - the test of the effects against the emitters covers `writes_memory`;
  - the allocation tests (sim-engine tests/unit/allocations.rs) cover a run that changes code;
  - `exception_for` of a fetch from a target without `peek`: IBUSERR.
- `unsafe`: the engine's tests under valgrind's memcheck, as feature 4 runs them, for the flush inside a run.

## Speed
From `bench/numbers.toml` at a8f587371: CoreMark's window is 246.6 M host instructions (`generated` 26.0 M plus
`rust` 220.6 M), `membench-system`'s 950.8 M (96.8 M plus 854.0 M). Target: no existing benchmark's window rises
more than 0.5 %; this feature writes `bench/numbers.toml` anew.
- **A write to a target without code**, every benchmark but the nine of `membench-code`: one flag test per piece,
  about 3 host instructions against about 250 per access. CoreMark's 192 298 stores give about 0.58 M: 0.24 % of
  its window.
- **The test after a store instruction**: 2 generated instructions, `cmp` and `jne`; at most one per store, so
  CoreMark at most 0.38 M, 1.5 % of `generated` and 0.15 % of the window. The `estimate` column rises by about
  that share. With the flag test, CoreMark's window rises about 0.4 %; `membench-system`'s, with CoreMark's share of
  stores, 24 % of its 3 244 k accesses, about 2.3 M and 1.6 M: about 0.4 %.
- **A write to RAM that holds code**, `membench-code`: the flag, then the bits of the piece, about 12 host
  instructions per store, about 9 M against `membench-system`'s window: about 1 %. The peeks before and after a
  write run only over a mark, which no store of `membench-code` hits.
- **The fetch's marks**: a bit per halfword translated; the translation's fetch was 3 to 5.5 % of the `rust` column
  before feature 4 ([models.md](models.md#speed)), and the column is about 72 times larger after it, so the marks
  cost under 0.1 % of a window.
- **A change of code** costs a flush, the clearing of 176 KB of marks on the CPU-only machine, and the translation of
  the working set again; 5a's self-modifying firmware makes about a hundred, `membench-code` none.
- **membench-code against membench-system**: the same generated code but for its addresses, the same accesses on
  the same path, plus its marks; its baseline is this feature's numbers, as the milestone says.

## Risks
- The state at the exit after a store, in an IT block and at a block's last instruction, follows the stop's
  completion (lib.rs:441-446) with the word of the next boundary; the new tests pin both cases.
- Frequent writes into code, such as pico's chain slots in a loop, flush the whole cache each time: the cost of a
  learned site in legacy that flushed the cache 13 times in two iterations (`FAILED_APPROACHES.md`, "Learning a
  speculated site flushes the whole code cache"). The concept defers single-block invalidation until a benchmark
  needs it; `membench-code` has no write into code.
- 176 KB of marks per CPU-only `Soc`, allocated zeroed and not copied by a clone; the ISA vectors' harness builds
  small `Soc`s, and each test that clones a core allocates them once more.
- A fresh key per clone flushes a shared translator when it switches between a core and its clone; the engine tests
  that do so are among the drafted edits. No observation changes.
- A model's own change of its bytes without a write (a flash controller) isn't seen (concept, "Code that changes");
  this milestone has none.
- The marks belong to a target's window: one memory mapped at two windows would miss a change of code through the
  other; this milestone has no such machine (backlog soc-boot, `A-code-marks-aliases`).
- The test edits again span the ISA tests, the model tests, and the engine's, about ten files.

## Invariants not enforced by types
- **`marks-cover-cache`** (reshaped by feature 12, [bus.md](bus.md#invariants-not-enforced-by-types): gone, the ISA
  reaches code only through the core's `Fetch`): every halfword of a cached block is marked in the `Soc` whose
  `CodeKey` the cache holds. Why no type: the cache and the marks live in two crates. Its site: `Soc::fetch`'s doc,
  under `# Correctness`. Tests: through `Soc::marked`, a block's every halfword is marked after its translation; the
  write tests above.
- **`translator-runs-one-code`** goes ([What each item becomes](#what-each-item-becomes)).

## Mechanisms added, each with what it replaces
- The marks and the write's test in `Soc::write`: none; today a write into translated code runs stale blocks.
- `CodeKey` and the key check in `run_with`: helper.md's invariant `translator-runs-one-code`, which replaced
  `compiled_for`.
- `Soc::peek`, `Soc::fetch`: the `Code` trait. `Soc::marked`: the recording seam `Recorder`.
- `ExitReason::CodeChanged`, the `changed` byte, `Effects::writes_memory`, and `BlockOut::changed`: none.
- `Ram`'s `ExecutableMemory`: `StopReason::Unsupported` for a fetch from RAM.

## What it deletes
The `Code` trait and its implementation, `FaultKind::NotExecutable`, `StopReason::Unsupported`, `exception_for`'s
`Option`, the recording seam `Recorder`, and the invariant `translator-runs-one-code`.

## Decisions
The human's, 2026-12-02, each as the draft recommended:
1. **The marks live in the `Soc`**, beside its windows, not in the translator (reshaped by feature 12: the marks are
   the core's, which tests them before every write it makes, [bus.md](bus.md#decisions), 2). Why: the concept puts the
   test where a write by the translated code and one by the core in Rust meet, which is `Soc::write`; the translator's
   marks would miss the core's own writes, such as exception stacking later. Replaced by feature 14
   ([code-tracking.md](code-tracking.md#decisions)): no marks; the core keeps one translated range per target.
2. **`CodeKey` replaces the invariant `translator-runs-one-code`**: a key taken fresh by a new `Soc`, a clone, a
   change, and `state_mut`, compared at each run's entry. Why: with code that changes, a core and its clone through
   one translator no longer hold the same code, and the invariant would be false in the tests that share a translator;
   the key costs one comparison per run.
3. **The block ends by a test of the `changed` byte after each store instruction**, 2 generated instructions, not by
   the helper diverting the next boundary. Why: a store that is a block's last instruction has no boundary after it,
   and the chained jump after it would carry on to a stale block; the test's cost is under 1.5 % of `generated`, and
   the fast path can move it.
4. **Other authors' tests**, as in features 3 and 4: the author drafts the edits, uncommitted, the oracle files' lines
   that read memory through `Code` among them; the lead commits them, and the diff read checks that no other
   assertion changed. Why: feature 4's Decision 3 moved the `Code` trait's deletion here so that those files change
   once.

## Changes after the design read
The design read's ten findings, accepted by the lead on 2026-12-03, folded into the sections above:
1. The state at the `CodeChanged` exit: `BlockOut::changed` takes the next boundary's word, and the engine completes
   the state with `Translate::stopped`, as a stop does. The draft had the cold path leave the state as a stop does,
   with no word to complete it from.
2. One key check where every return to Rust passes, at the top of `run_with`'s loop, also serves the run's entry and
   a `CodeChanged` from a span's block run by `once`, which the draft's handling in `exited` missed; a test stores
   into code inside a span's block.
3. The key check's flush clears the `changed` byte; a test: a split store whose first piece changes code and whose
   second faults gives exactly one flush.
4. The engine tests that run clones through one translator are among the drafted edits, each running the same core
   on or asserting that the resume was taken.
5. Speed from `bench/numbers.toml` at a8f587371, the `rust` column about 72 times larger after feature 4, not 11;
   the target of 0.5 % per existing window, and `bench/numbers.toml` written anew in "done when".
6. No counting target through a `Cell`: one read-only seam, `Soc::marked`, serves the translator's test, the marks'
   tests, and `marks-cover-cache`.
7. The test after a store at one site, `Emitter::instruction` after `advance`, keyed on the effect bit
   `writes_memory`, which the test of the effects against the emitters covers.
8. The oracle lines in the format `Oracle tests: <commit> <path>...`; the exception in "done when" names the
   readers through `Code` in feature 3's oracle.
9. Every line reference follows the code at f8faf8e14.
10. The first run takes the key without a flush, a change clears the per-target flags with the marks, and the
    counter is a `static AtomicU64` in `sim::memory`.

The lead's, 2026-12-03: the marks of one memory at two windows go to the backlog (soc-boot, `A-code-marks-aliases`).

## Changes by the author
The author's, accepted by the lead on 2026-12-03:
1. The cache's clear rewrites only the slots it filled, which it lists (sim-engine cache.rs): with a flush at each
   change of the key, rewriting the whole table of the default arena, 32 MiB, took the sim-vectors rules tests, a new
   chip per run, past their time limit.
2. No test stores into code inside a span's block run by `once`: liveness keeps every flag live before an access, so the
   boundaries before and after a store hold every flag and no span holds a store. A test of the translator pins it
   (translate/tests.rs, `no_span_holds_a_store`); a span's `once` would still pass the key check at the top of
   `run_with`'s loop.
3. The cortex-m test of a fetch from the test chip's RAM (run.rs) expects IBUSERR: that chip's RAM has no `peek`. The
   CPU-only machine's SRAM runs code in end_to_end.rs and in the test firmware's runs.
4. `./x bench-reference` lists membench-code; `bench/reference/reference.json` gets its entries from a run on a quiet
   machine, which the loaded machine of this feature wasn't.

## Commits not kept
The commits this note names that neither main nor memory-access holds (741e5e2e3, a8f587371, e94386c48 and f8faf8e14)
were prototypes, spikes, baselines, or states before a rebase; they weren't kept, and the numbers here stand.
