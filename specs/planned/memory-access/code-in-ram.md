# Feature 5b: code in RAM

Status: draft for the design read. Milestone: [memory-access](README.md). Concept: [concept.md](concept.md), whose
sections "Executable memory", "The helper", and "Code that changes" this note builds without repeating them. It
builds on feature 4's helper ([helper.md](helper.md), agreed, being built) and runs feature 5a's firmware
([code-in-ram-firmware.md](code-in-ram-firmware.md)). The code it cites is 903cd57fc's; where feature 4 changes an
item, the note names helper.md's section.

Oracle tests: feature 5a's commit, once built: `bench/firmware/code-in-ram/` and `bench/firmware/membench/expected.txt`;
and helper.md's line at feature 4's commit. The lead writes both commits here when the two features land.

## Goal
Code runs from RAM, and a write that changes translated code takes effect at the next instruction, at every slicing.
RAM is executable memory, the framework marks the halfwords it translated, and the translator's fetch reads through
`ExecutableMemory::peek` with no `Code` trait between. Done when:
- the CPU-only machine's RAM has a `peek`, and nothing stops at a fetch from RAM: `StopReason::Unsupported` and
  `FaultKind::NotExecutable` are gone, and so is the `Code` trait;
- `code-ram-loaded` and `code-self-modifying` print their lines of 5a's `expected.txt` on sim, in one run and in runs
  split at every cycle, and `membench-code` prints its lines;
- `membench-code` is in `common.BENCHMARKS`, `./x bench`, `bench/numbers.toml` (its baseline,
  [workloads.md](workloads.md#the-benchmarks)), the benchmark tests with its stored cycles, and
  `./x bench-reference`;
- the oracle tests of feature 4 pass with their data and assertions unedited, but for the lines that read memory
  through `Code` ([Question 4](#questions-for-the-human));
- `./x gate` passes.

## Public API
None. `ExecutableMemory` stays word for word; `Ram`, which now implements it, is a crate interface
([models.md](models.md#crate-interfaces)).

## Crate interfaces
- `Ram` implements `ExecutableMemory`: `peek` equals a read, as `Flash`'s does.
- `Soc::peek(&self, addr: u32, width: Width) -> Result<u32, Fault>`: the route and the target's `peek`, with no mark;
  for the reset's vector reads and the harnesses. `Soc::fetch(&mut self, addr: u32, width: Width) -> Result<u32,
  Fault>`: the same, and it marks the halfwords it read; for the translator only. Both in place of `impl Code for
  Soc` (memory.rs:844-859). A route miss and a target without `peek` both give `FaultKind::Bus`.
- `Soc::code(&self) -> CodeKey`: the key of the code the `Soc` holds ([How it works](#how-it-works)). `CodeKey` is
  `Copy` and `Eq`, and has no constructor outside `sim::memory`.
- `Translate::translate` and `translate_first` take `soc: &mut Soc` in place of `code: &impl Code` (block.rs:177,
  :187); `Armv8m::reset` takes `&Soc` (reset.rs:29).
- `BlockOut::changed(pc, cycles)`: after a store instruction, the test of the context's `changed` byte and its cold
  path, the exit to `pc` with `ExitReason::CodeChanged`; `Layout.changed`, the byte's offset.
- `Armv8m::exception_for` returns an `Exception`, not an `Option`: no fault is left without a guest exception
  (reset.rs:58-70).

## What each item becomes
| Today (903cd57fc) | Becomes |
|---|---|
| `Code`, memory.rs:129-136; `impl Code for Soc`, :844-859 | `Soc::peek` and `Soc::fetch` |
| `FaultKind::NotExecutable`, memory.rs:104 | deleted: a target without `peek` answers `Bus`, IBUSERR on a fetch (concept, "Executable memory") |
| `exception_for`'s arm `(NotExecutable, _) => None`, reset.rs:68 | deleted; the function returns `Exception` |
| `StopReason::Unsupported`, cortex-m lib.rs:71, :287 | deleted: every fault is a guest exception |
| `CPU_ONLY`'s SRAM `peek: None`, testing.rs:61 | `Some(\|m, offset, width\| m.sram.peek(offset, width))` |
| the translator's `fetch`, translate/mod.rs:385-395, after feature 4 `execute_never` then `Code::fetch` | `execute_never`, then `Soc::fetch` |
| `reset`'s `code.fetch`, reset.rs:38-39 | `Soc::peek` |
| the test seam `Recorder`, translate/tests/flag_words.rs:319 | a recording target's `peek`, counting through a `Cell` |
| `Code` in the benchmarks' and examples' memory reads (benchmarks/main.rs:25, examples/shared/halt.rs:3, end_to_end.rs:10, run.rs:6) | `Soc::peek` |
| the invariant `translator-runs-one-code` ([helper.md](helper.md#invariants-not-enforced-by-types)) | deleted: its exit, a key of the code, is `CodeKey` |
| `Translator::run` (sim-engine lib.rs:666-675) | first a flush if the core's `CodeKey` isn't the cache's |
| the helper's answer (helper.md, "How it works") | unchanged; the helper sets the context's `changed` byte when the `Soc`'s key changed in its write |
| `Soc`'s `Clone` and `PartialEq`, memory.rs:825-842 | a clone takes a fresh key and no marks; equality ignores the key and the marks |
| `Soc::state_mut`, memory.rs:723 | also takes a fresh key and clears the marks |

## How it works
```text
 translator ──► execute_never ──► Soc::fetch ──► route ──► peek ──► mark the halfwords
                                                    target's code flag set
 store ──► helper ──► Soc::write ──► each piece: target's write ──► flag? ──► marks covered? ──► bytes changed?
                                                                                                  │ yes
                         changed byte ◄── helper ◄── fresh CodeKey, all marks cleared ◄───────────┘
 after the store instruction: changed? ──► exit CodeChanged ──► engine: flush, the cache takes the key, go on
```
- **The marks** are the framework's, in the `Soc` beside its table of windows: per target with a `peek`, one bit per
  halfword of its window, and one flag, set at the first mark. `Soc::new` allocates them, so that no run allocates:
  for the CPU-only machine 128 KB for the flash's 2 MB and 48 KB for the SRAM's 768 KB. `Soc::fetch` marks each
  halfword it reads; the reset's reads and the harnesses' use `Soc::peek` and mark nothing. A target without code is
  one flag test per written piece; data beside code has no mark.
- **The write's test.** `Soc::write` (helper.md, "Crate interfaces") routes each piece and, for a target whose flag
  is set and whose marks cover a byte of the piece, peeks the piece before the target's write and after it. If the
  bytes differ, the `Soc` takes a fresh `CodeKey` and clears every mark of every target: the whole translation cache
  goes, so no mark describes it any longer. A write that leaves the bytes, a `Flash` that ignores the write among
  them, changes nothing. The pieces after a change are written as usual; a later piece's fault leaves the key fresh.
- **The key.** A `CodeKey` is a number from one counter for the whole process, taken by `Soc::new`, by a clone, by a
  change of code, and by `state_mut`. Two `Soc`s with one key hold the same code: neither changed its code since
  one was cloned from the other, or since the number was taken. `state_mut` takes one because a harness can write
  any byte through it, unseen by the marks. The engine keeps the key its cache was translated for: `Translator::run`
  flushes when the core's key differs, before it looks for a block, which makes sharing a translator between cores
  safe and replaces feature 4's invariant. The key is never observed by firmware, so the counter's values don't
  break determinism.
- **The helper** reads the `Soc`'s key before and after `Soc::write`; if it changed, it sets the context's
  `changed` byte. Its answer to the code stays the value or the fault.
- **The end of the instruction.** After each store instruction, its register writes included, the ISA's emitter
  writes `BlockOut::changed`: `cmp byte [r15 + changed], 0; jne` to a cold path. The cold path leaves the state as a
  stop at the next instruction's boundary does (sim-engine lib.rs:482-487), gives back the block's cycles after the
  instruction, and exits to the next pc with `ExitReason::CodeChanged`. An `STM` or `PUSH` finishes all its stores
  first, as the concept asks, since the test follows its last. A store that faults leaves by its fault exit; the key
  is already fresh, so the next run flushes.
- **The engine** on `CodeChanged`: clears `changed`, flushes the whole cache as a full arena does (lib.rs:302-308),
  takes the core's key, and goes on with the block of the state while there is time, as after `Lookup`. A flush
  inside a chain is handled already: `chain` patches nothing when the flushes changed (lib.rs:597-606).
- **Slicing.** The exit is at the instruction's end, before the boundary where a stop may be diverted, so a run that
  stops at that boundary and one that runs on both start the next instruction from a fresh translation.
- **membench-code** runs on the CPU-only machine as `membench-system` does; its code and literal pools sit in the
  SRAM, so its loads of constants go to RAM and its fetches mark the SRAM. The benchmark test reads its lines from
  `bench/firmware/membench/expected.txt`, with its stored cycles.

## Tests that decide "done"
- Oracle tests: the line under the status. The test firmware of 5a on the CPU-only machine, in a new test beside the
  benchmark tests: its lines of `expected.txt`, in one run and in runs split at every cycle of its window (5a keeps
  each window under about 20 000 instructions), the core's end state and all of memory equal between the two.
  `membench-code`: its lines and stored cycles, as every benchmark.
- Changed expectations of other authors' tests, drafted by the author ([Question 4](#questions-for-the-human)): a
  fetch from RAM runs (cortex-m run.rs:227-240, end_to_end.rs:224-232); the cases of `NotExecutable` become `Bus` or
  go (isa tests/unit/bus.rs:39, :48, kinds.rs:100, :175; sim tests/unit/models.rs:524-525; cortex-m lib.rs:381-403);
  the recording seam reads through a recording target (flag_words.rs:319-337).
- New, the author's first commit:
  - `Ram`'s `peek` at each width, the first and last offset, equal to a read;
  - the marks: `Soc::fetch` marks the halfwords it read and `Soc::peek` none; a write to an unmarked halfword beside
    a marked one keeps the key; a write of the same bytes keeps it; a byte, a halfword, a word, and each piece of an
    unaligned word over a mark change it; a write to `Flash` over a mark keeps it; a change clears every mark;
  - the key: a clone's and `state_mut`'s are fresh, equality ignores it, and a second core of other code through one
    translator runs its own code with no full arena;
  - the next instruction: a guest store into the instruction right after it, with no barrier, runs the new
    instruction, also inside an IT block and as a block's last instruction; an `STM` whose first store changes code
    writes all its registers and its base first; a store into the running block's own earlier code takes effect at
    the next pass; each in one run and split at every cycle;
  - the engine: `CodeChanged` flushes once per change, `stats.flushes` counts it, and a write of the same bytes
    flushes nothing;
  - the allocation tests (sim-engine tests/unit/allocations.rs) cover a run that changes code;
  - `exception_for` of a fetch from a target without `peek`: IBUSERR.
- `unsafe`: the engine's tests under valgrind's memcheck, as feature 4 runs them, for the flush inside a run.

## Speed
Estimated from feature 4's measurements ([helper.md](helper.md#speed)); the numbers wait for feature 4's code.
- **A write to a target without code**, every benchmark but `membench-code`: one flag test per piece, about 3 host
  instructions against about 250 per access, 1.2 % of a store's cost. CoreMark's 192 298 stores give about 0.58 M
  of its window's 238 M host instructions (`generated` 27.8 M plus `rust` 210.5 M): 0.24 %.
- **The test after a store instruction**: 2 generated instructions, `cmp` and `jne`; at most one per store, so
  CoreMark at most 0.38 M, 1.4 % of `generated` and 0.16 % of the window. The `estimate` column rises by about
  that share.
- **A write to RAM that holds code**, `membench-code`: the flag, then the bits of the piece, about 12 host
  instructions per store. With CoreMark's share of stores, 24 % of `membench-system`'s 3 244 k accesses, about 9 M of
  `membench-system`'s 919 M: about 1 %. The peeks before and after a write run only over a mark, which no store of
  `membench-code` hits.
- **The fetch's marks**: a bit per halfword translated; the translation's fetch was 3 to 5.5 % of the `rust` column
  before feature 4 ([models.md](models.md#speed)), and the column is about 11 times larger after it.
- **A change of code** costs a flush, the clearing of 176 KB of marks on the CPU-only machine, and the translation of
  the working set again; 5a's self-modifying firmware makes about a hundred, `membench-code` none.
- **membench-code against membench-system**: the same generated code but for its addresses, the same accesses on
  the same path, plus its marks; its baseline is this feature's numbers, as the milestone says.
- What waits for feature 4's code: every measured number above, from `./x bench` under callgrind on the tip, and the
  allocation and valgrind runs.

## Risks
- The state at the exit after a store, in an IT block and at a block's last instruction, follows the stop's
  machinery (lib.rs:482-487); the new tests pin both cases.
- Frequent writes into code, such as pico's chain slots in a loop, flush the whole cache each time: the cost of a
  learned site in legacy that flushed the cache 13 times in two iterations (`FAILED_APPROACHES.md`, "Learning a
  speculated site flushes the whole code cache"). The concept defers single-block invalidation until a benchmark
  needs it; `membench-code` has no write into code.
- 176 KB of marks per CPU-only `Soc`, allocated zeroed and not copied by a clone; the ISA vectors' harness builds
  small `Soc`s, and each test that clones a core allocates them once more.
- A fresh key per clone flushes a shared translator when it switches between a core and its clone: tests that count
  flushes see more; no observation changes.
- A model's own change of its bytes without a write (a flash controller) isn't seen (concept, "Code that changes");
  this milestone has none.
- The test edits again span the ISA tests, the model tests, and the engine's, about eight files.

## Invariants not enforced by types
- **`marks-cover-cache`** (new): every halfword of a cached block is marked in the `Soc` whose `CodeKey` the cache
  holds. Why no type: the cache and the marks live in two crates. Its site: `Soc::fetch`'s doc, under `# Correctness`.
  Tests: a block's every halfword is marked after its translation; the write tests above.
- **`translator-runs-one-code`** goes ([What each item becomes](#what-each-item-becomes)).

## Mechanisms added, each with what it replaces
- The marks and the write's test in `Soc::write`: none; today a write into translated code runs stale blocks.
- `CodeKey` and the flush at `Translator::run`: helper.md's invariant `translator-runs-one-code`, which replaced
  `compiled_for`.
- `Soc::peek`, `Soc::fetch`: the `Code` trait.
- `ExitReason::CodeChanged`, the `changed` byte, and `BlockOut::changed`: none.
- `Ram`'s `ExecutableMemory`: `StopReason::Unsupported` for a fetch from RAM.

## What it deletes
The `Code` trait and its implementation, `FaultKind::NotExecutable`, `StopReason::Unsupported`, `exception_for`'s
`Option`, the recording seam `Recorder`, and the invariant `translator-runs-one-code`.

## Questions for the human
1. **Where the marks live.** In the `Soc`, beside its windows, or in the translator, reached by the helper through the
   context. Recommended: the `Soc`. Why: the concept puts the test where a write by the translated code and one by
   the core in Rust meet, which is `Soc::write`; the translator's marks would miss the core's own writes, such as
   exception stacking later.
2. **The key of the code.** A `CodeKey` taken fresh by a new `Soc`, a clone, a change, and `state_mut`, compared at
   each run's entry; or helper.md's invariant `translator-runs-one-code` kept. Recommended: the key. Why: with code
   that changes, a core and its clone through one translator no longer hold the same code, and the invariant would be
   false in the tests that share a translator; the key costs one comparison per run.
3. **How the block ends.** A test of the `changed` byte after each store instruction, 2 generated instructions; or the
   helper diverting the next boundary of the running block to an exit, as a stop does, with nothing on the hot path.
   Recommended: the test. Why: a store that is a block's last instruction has no boundary after it, and the chained
   jump after it would carry on to a stale block; the test's cost is under 1.5 % of `generated`, and the fast path
   can move it.
4. **Other authors' tests.** As in features 3 and 4: the author drafts the edits, uncommitted, the oracle files'
   lines that read memory through `Code` among them; the lead commits them, and the diff read checks that no other
   assertion changed. Recommended: yes. Why: feature 4's Decision 3 moved the `Code` trait's deletion here so that
   those files change once.
